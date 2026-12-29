#![cfg(feature = "experimental-h3")]

use anyhow::{bail, ensure, Context, Result};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use maverick_core::SecretString;
use rcgen::{BasicConstraints, CertificateParams, DnType, IsCa, KeyPair, KeyUsagePurpose};
use sha2::{Digest, Sha256};
use std::fs::OpenOptions;
use std::io::{BufRead, BufReader, Write};
use std::net::{IpAddr, SocketAddr};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use tempfile::TempDir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;
use tokio::time::timeout;

const SERVER_READY: &str = "Maverick H3 server listening";
const DUAL_SERVER_READY: &str = "Maverick H2/H3 server listening";
const H2_SERVER_READY: &str = "Maverick server listening";
const SOCKS_READY: &str = "Maverick SOCKS5 client listening";
const HTTP_READY: &str = "Maverick HTTP CONNECT client listening";
const METRICS_READY: &str = "Maverick local metrics listening";
// The current validation budget covers all stages of one run together.
const VALIDATION_LIMIT: Duration = Duration::from_secs(3_600);

#[path = "support/bulk.rs"]
mod bulk;
#[path = "support/client_report.rs"]
mod client_report;
#[path = "support/consumer.rs"]
mod consumer;
#[path = "support/delayed_path.rs"]
mod delayed_path;
#[path = "support/h3_generated_config.rs"]
mod generated_config;
#[path = "support/host_context.rs"]
mod host_context;
#[path = "support/mixed_load.rs"]
mod mixed_load;
#[path = "support/pooled.rs"]
mod pooled;
#[path = "../../maverick-tests/tests/support/port_guard.rs"]
mod port_guard;
#[path = "support/h3_resilience.rs"]
mod resilience;
#[path = "support/h3_shaping.rs"]
mod shaping;
#[path = "support/h3_soak.rs"]
mod soak;
#[path = "support/trust.rs"]
mod trust;

// Forward full discovery probes unchanged. The default datagram send
// buffer on macOS can reject a probe the two product sockets can send.
const PROBE_BUFFER: usize = 16_320 + 1;

fn prepare_quic_relay(socket: &tokio::net::UdpSocket) -> Result<()> {
    let options = socket2::SockRef::from(socket);
    if options.send_buffer_size()? < 128 * 1024 {
        options.set_send_buffer_size(128 * 1024)?;
    }
    Ok(())
}

fn tested_cli() -> std::ffi::OsString {
    std::env::var_os("MAVERICK_CANDIDATE_CLI")
        .unwrap_or_else(|| env!("CARGO_BIN_EXE_maverick").into())
}

// Only retain known diagnostic fields, even when the test fails.
fn tcp_step(fields: &str) -> Option<String> {
    let (listener, fields) = fields.split_once(" request=")?;
    let (number, fields) = fields.split_once(" step=")?;
    let (step, elapsed) = fields.split_once(" elapsed_us=")?;
    let request = number.parse::<u64>().ok()?;
    let elapsed = elapsed.trim_end_matches("\x1b[0m").parse::<u64>().ok()?;
    if request == 0 || !matches!(listener, "socks5" | "http_connect") {
        return None;
    }
    match step {
        "h3_pool" | "h3_connect" | "h3_reuse" | "h3_authentication" | "h3_replacement"
        | "h3_cooldown" | "h2_fallback" | "h2_checkout" | "h2_authentication"
        | "target_admission" | "local_success" | "local_refusal" | "local_write_error" | "h2"
        | "h3" | "config" | "local_capacity" | "closed" | "network" | "tls" | "handshake"
        | "proxy_timeout" | "handshake_timeout" | "target_timeout" | "remote_capacity"
        | "target_connect" | "protocol" | "unsupported" | "other" => {
            Some(format!("step {listener}/{request} {step} {elapsed}"))
        }
        _ => None,
    }
}

type Readiness = Result<(&'static str, SocketAddr), &'static str>;

const EARLY_LINE_LIMIT: usize = 4 * 1024 * 1024;

// The private CLI emits one complete final array per observed process.
// Neither malformed payloads nor arbitrary strings may reach test output.
struct EarlyOutput {
    role: u64,
    enabled: bool,
    rows: Option<Vec<serde_json::Value>>,
    invalid: bool,
}

impl EarlyOutput {
    fn for_command(program: &Command, command: &str) -> Option<Self> {
        let (_, flag) = program
            .get_envs()
            .find(|(key, _)| *key == "MAVERICK_EARLY_CAPTURE")?;
        let enabled = match flag {
            None => false,
            Some(value) if value == "1" => true,
            _ => return None,
        };
        let role = match command {
            "client" => 1,
            "server" => 2,
            _ => return None,
        };
        Some(Self {
            role,
            enabled,
            rows: None,
            invalid: false,
        })
    }

    fn valid_row(&self, row: &serde_json::Value) -> bool {
        use serde_json::Value;
        let Some(parts) = row.as_array() else {
            return false;
        };
        let [kind, role, key, tail @ ..] = parts.as_slice() else {
            return false;
        };
        if role.as_u64() != Some(self.role) || !matches!(key.as_u64(), Some(1..)) {
            return false;
        }
        let numbers = |values: &[Value]| values.iter().all(Value::is_u64);
        let frames = |v: &Value, width: usize| {
            v.as_array().is_some_and(|rows| {
                rows.len() <= 8
                    && rows.iter().all(|f| {
                        f.as_array().is_some_and(|a| {
                            a.len() == width
                                && numbers(a)
                                && a[0].as_u64().is_some_and(|n| n <= u64::from(u8::MAX))
                        })
                    })
            })
        };
        let samples = |v: &Value, width: usize, limit: usize, ok: fn(&[Value]) -> bool| {
            v.as_array().is_some_and(|items| {
                items.len() <= limit
                    && items.iter().all(|r| {
                        r.as_array()
                            .is_some_and(|a| a.len() == width && numbers(a) && ok(a))
                    })
            })
        };
        match (kind.as_str(), tail) {
            (Some("p"), [spans, dropped]) => {
                dropped.is_u64()
                    && samples(spans, 3, 512, |a| {
                        matches!(a[0].as_u64(), Some(0 | 1)) && a[1].as_u64() < a[2].as_u64()
                    })
            }
            (Some("u"), [reads, sizes, skipped]) => {
                self.role == 1
                    && key.as_u64() == Some(1)
                    && skipped.is_u64()
                    && samples(reads, 2, 16_032, |a| {
                        matches!(a[0].as_u64(), Some(0..=16_031))
                    })
                    && samples(sizes, 4, 65, |a| matches!(a[0].as_u64(), Some(0..=64)))
            }
            (Some("e"), [name, time]) => {
                time.is_u64()
                    && matches!(
                        (self.role, name.as_str()),
                        (
                            1,
                            Some(
                                "c_open"
                                    | "c_pool"
                                    | "c_gate"
                                    | "c_reuse"
                                    | "c_reused"
                                    | "c_connect"
                                    | "c_auth"
                                    | "c_authenticated"
                                    | "c_replacement"
                                    | "c_target"
                                    | "c_admitted"
                                    | "c_socks_write"
                                    | "c_socks_ok"
                                    | "c_fin"
                                    | "c_shutdown"
                                    | "c_shutdown_done"
                                    | "c_eof"
                                    | "c_produced"
                                    | "c_queued"
                            )
                        ) | (
                            2,
                            Some(
                                "s_auth_start"
                                    | "s_auth_end"
                                    | "s_hello_queued"
                                    | "s_open_received"
                                    | "s_target_start"
                                    | "s_target_open"
                                    | "s_target_error"
                                    | "s_approved"
                                    | "s_up_fin"
                                    | "s_shutdown_start"
                                    | "s_shutdown_end"
                                    | "s_shutdown_error"
                                    | "s_eof"
                                    | "s_produced"
                                    | "s_queued"
                            )
                        )
                    )
            }
            (Some("q"), [side, ids @ .., outgoing, incoming, reset]) => {
                side.as_bool() == Some(self.role == 2)
                    && ids.len() == 5
                    && numbers(ids)
                    && frames(outgoing, 18)
                    && frames(incoming, 3)
                    && reset.is_boolean()
            }
            (Some("t"), [times]) => times.as_array().is_some_and(|a| {
                a.len() == 6
                    && a.iter().all(|t| matches!(t.as_u64(), Some(1..)))
                    && a.iter().map(Value::as_u64).is_sorted()
            }),
            _ => false,
        }
    }

    fn capture(&mut self, line: &str) -> bool {
        if !line.contains("early_trace") {
            return false;
        }
        if self.invalid || !self.enabled || self.rows.is_some() || line.len() > EARLY_LINE_LIMIT {
            self.invalid = true;
            return true;
        }
        self.rows = line
            .strip_suffix('\n')
            .and_then(|s| s.strip_prefix("early_trace "))
            .and_then(|s| serde_json::from_str::<Vec<serde_json::Value>>(s).ok())
            .filter(|rows| {
                (1..=8192).contains(&rows.len()) && rows.iter().all(|v| self.valid_row(v))
            });
        self.invalid = self.rows.is_none();
        true
    }

    fn finish(self) -> Result<Vec<serde_json::Value>> {
        ensure!(
            !self.invalid && self.enabled == self.rows.is_some(),
            "invalid or missing early trace"
        );
        Ok(self.rows.unwrap_or_default())
    }
}

#[test]
fn early_reader_requires_an_explicit_arm_and_one_complete_role() {
    let mut program = Command::new("fixture");
    let flag = "MAVERICK_EARLY_CAPTURE";
    assert!(EarlyOutput::for_command(&program, "client").is_none());
    program.env(flag, "0");
    assert!(EarlyOutput::for_command(&program, "client").is_none());
    program.env_remove(flag);
    let control = || EarlyOutput::for_command(&program, "client").unwrap();
    assert!(control().finish().unwrap().is_empty());
    let mut unexpected = control();
    let row = "early_trace [[\"e\",1,11,\"c_gate\",3]]\n";
    assert!(unexpected.capture(row));
    assert!(unexpected.finish().is_err());

    program.env(flag, "1");
    let observe = |command| EarlyOutput::for_command(&program, command).unwrap();
    let mut client = observe("client");
    assert!(!client.capture("ordinary readiness\n"));
    let rows = serde_json::json!([
        ["e", 1, 11, "c_gate", 3],
        [
            "q",
            1,
            11,
            false,
            0,
            1,
            0,
            1,
            9,
            [[4, 21, 3, 4, 5, 3, 4, 1, 0, 0, 1, 1, 0, 0, 0, 0, 4, 4]],
            [[5, 0, 6]],
            false
        ],
        ["t", 1, 1, [1, 2, 2, 4, 4, 5]]
    ]);
    assert!(client.capture(&format!("early_trace {rows}\n")));
    assert_eq!(client.finish().unwrap(), *rows.as_array().unwrap());
    let mut server = observe("server");
    assert!(server.capture("early_trace [[\"e\",2,11,\"s_approved\",3]]\n"));
    assert_eq!(server.finish().unwrap().len(), 1);
    assert!(observe("client").finish().is_err());
    let mut repeated = observe("client");
    assert!(repeated.capture(row) && repeated.capture(row));
    assert!(repeated.finish().is_err());

    for valid in [
        "early_trace [[\"p\",1,1,[[0,200,5800],[1,5800,12500]],0]]\n",
        "early_trace [[\"u\",1,1,[[16031,887]],[[16,131072,212992,885]],0]]\n",
    ] {
        let mut output = observe("client");
        assert!(output.capture(valid));
        assert_eq!(output.finish().unwrap().len(), 1);
    }
    for malformed in [
        "early_trace [[\"p\",1,1,[[2,3,4]],0]]\n",
        "early_trace [[\"p\",1,1,[[0,4,4]],0]]\n",
        "early_trace [[\"u\",1,1,[[16032,1]],[],0]]\n",
        "early_trace [[\"u\",1,1,[],[[500,0,0,1]],0]]\n",
        "early_trace []\n",
        "prefix early_trace []\n",
        "early_trace [[\"e\",1,11,\"c_gate\",3]]",
        "early_trace [[\"e\",1,11,\"c_gate\",3]\n",
        "early_trace [[\"e\",2,11,\"s_approved\",3]]\n",
        "early_trace [[\"e\",1,11,\"s_approved\",3]]\n",
        "early_trace [[\"e\",1,11,\"c_unknown\",3]]\n",
        "early_trace [[\"e\",1,11,\"c_gate\",3,\"extra\"]]\n",
        "early_trace [[\"q\",1,11,true,0,1,0,1,9,[],[],false]]\n",
        "early_trace [[\"q\",1,11,false,0,1,0,1,9,[[1,2,3]],[],false]]\n",
        "early_trace [[\"q\",1,11,false,0,1,0,1,9,[],[[1,2,\"extra\"]],false]]\n",
        "early_trace [[\"t\",1,1,[1,2,3,4,5]]]\n",
        "early_trace [[\"t\",1,1,[1,2,3,4,5,-1]]]\n",
        "early_trace [[\"t\",1,1,[1,2,4,3,5,6]]]\n",
        "early_trace [[\"e\",1,11,\"c_gate\",3],{\"extra\":1}]\n",
    ] {
        let mut output = observe("client");
        assert!(output.capture(malformed));
        assert!(output.invalid && output.rows.is_none());
        assert!(output.capture(row));
        assert!(output.finish().is_err());
    }
    let mut overflow = observe("client");
    let too_many = vec![r#"["e",1,11,"c_gate",3]"#; 8193].join(",");
    assert!(overflow.capture(&format!("early_trace [{too_many}]\n")));
    assert!(overflow.finish().is_err());
}

struct Cli {
    child: Child,
    readiness: mpsc::Receiver<Readiness>,
    reader: Option<JoinHandle<Option<u64>>>,
    early: Option<tokio::sync::oneshot::Receiver<EarlyOutput>>,
}

impl Cli {
    fn start(directory: &Path, command: &str, config: &str) -> Result<Self> {
        Self::spawn(directory, command, config, &[], None)
    }

    fn spawn(
        directory: &Path,
        command: &str,
        config: &str,
        flags: &[&str],
        events: Option<mpsc::UnboundedSender<String>>,
    ) -> Result<Self> {
        Self::spawn_binary(&tested_cli(), directory, command, config, flags, events)
    }

    fn spawn_binary(
        executable: &std::ffi::OsStr,
        directory: &Path,
        command: &str,
        config: &str,
        flags: &[&str],
        events: Option<mpsc::UnboundedSender<String>>,
    ) -> Result<Self> {
        Self::spawn_command(
            Command::new(executable),
            directory,
            command,
            config,
            flags,
            events,
        )
    }

    fn spawn_command(
        mut program: Command,
        directory: &Path,
        command: &str,
        config: &str,
        flags: &[&str],
        events: Option<mpsc::UnboundedSender<String>>,
    ) -> Result<Self> {
        let (early, mut capture) = if let Some(output) = EarlyOutput::for_command(&program, command)
        {
            let (tx, rx) = tokio::sync::oneshot::channel();
            (Some(rx), Some((tx, output)))
        } else {
            (None, None)
        };
        // A rotation server can fail between releasing its reservation
        // and binding. Read its error on the same pipe, keeping only a
        // fixed category if the process exits before the first marker.
        let observe_start = command == "server" && flags.contains(&"--report") && events.is_none();
        let (stdout, writer) = std::io::pipe()?;
        let errors = if observe_start {
            Stdio::from(writer.try_clone()?)
        } else {
            Stdio::null()
        };
        let child = program
            .args([command, "-c", config])
            .args(flags)
            .current_dir(directory)
            .env("RUST_LOG", "info,maverick_client=debug")
            .stdin(Stdio::null())
            .stdout(writer)
            .stderr(errors)
            .spawn()
            .context("start ordinary Maverick CLI")?;
        drop(program);
        let (send, readiness) = mpsc::channel(3);
        let mut process = Self {
            child,
            readiness,
            reader: None,
            early,
        };
        let pid = process.child.id();
        let observe_selection = flags.contains(&"--diagnose-tcp");
        process.reader = Some(std::thread::spawn(move || {
            // Keep only known events, a numeric pool counter and readiness
            // addresses, without credentials, paths or peer details.
            let mut reused = None;
            let mut announced = false;
            let mut problem = None;
            let mut input = BufReader::new(stdout);
            loop {
                let mut line = String::new();
                let read = if capture.is_some() {
                    std::io::Read::take(&mut input, EARLY_LINE_LIMIT as u64 + 1)
                        .read_line(&mut line)
                } else {
                    input.read_line(&mut line)
                };
                let Ok(len) = read else { return reused };
                if len == 0 {
                    break;
                }
                if let Some((_, output)) = &mut capture {
                    if len > EARLY_LINE_LIMIT || !line.ends_with('\n') {
                        return reused;
                    }
                    if output.capture(&line) {
                        continue;
                    }
                }
                if line.ends_with('\n') {
                    line.pop();
                    if line.ends_with('\r') {
                        line.pop();
                    }
                }
                if observe_start && !announced {
                    if line.starts_with("Error: Address already in use (os error ") {
                        problem = Some("CLI reported address in use before readiness");
                    } else if line.starts_with("Error: ") {
                        problem = Some("CLI reported an error before readiness");
                    } else if line.contains("panicked at ") {
                        problem = Some("CLI panicked before readiness");
                    }
                }
                if let Some((_, summary)) = line.split_once("Maverick H2 pool shutdown summary: ") {
                    reused = summary
                        .split_whitespace()
                        .find_map(|field| field.strip_prefix("streams_reused=")?.parse().ok());
                }
                if let (Some(events), Some((_, event))) =
                    (&events, line.split_once("SOCKS UDP session="))
                {
                    let _ = events.send(event.to_owned());
                }
                if let (Some(events), Some((_, event))) =
                    (&events, line.split_once("TLS handshake leg="))
                {
                    let _ = events.send(event.to_owned());
                }
                if let (true, Some(events)) = (observe_selection, &events) {
                    if let Some((_, fields)) = line.split_once("TCP listener=") {
                        let event = tcp_step(fields).unwrap_or_else(|| "invalid step".into());
                        let _ = events.send(event);
                    }
                    if line.contains("automatic selection chose H3 for new TCP connection") {
                        let _ = events.send("h3".to_owned());
                    } else if line.contains("automatic selection chose H2 for new TCP connection") {
                        let _ = events.send("h2".to_owned());
                    }
                }
                if line.contains("SOCKS connection ended") {
                    for reason in [
                        "H3 connection timed out",
                        "H3 authentication timed out",
                        "H3 relay idle timeout",
                        "H3 request transport closed",
                        "H3 response ended without TCP FIN",
                        "H3 response completion timed out",
                        "server reset H3 TCP flow",
                        "local relay write timed out",
                        "missing H3 ServerHello",
                        "server rejected H3 handshake",
                        "server closed before flow opened",
                        "remote target connection failed",
                        "unexpected end of file",
                        "broken pipe",
                    ] {
                        if line.contains(reason) {
                            eprintln!("fixture client {pid}: {reason}");
                        }
                    }
                }
                for marker in [
                    SERVER_READY,
                    H2_SERVER_READY,
                    DUAL_SERVER_READY,
                    SOCKS_READY,
                    HTTP_READY,
                    METRICS_READY,
                ] {
                    if !line.contains(marker) {
                        continue;
                    }
                    if let Some(start) = line.find("127.0.0.1:") {
                        let address: String = line[start..]
                            .chars()
                            .take_while(|c| c.is_ascii_digit() || matches!(c, '.' | ':'))
                            .collect();
                        if let Ok(address) = address.parse() {
                            announced = true;
                            if send.blocking_send(Ok((marker, address))).is_err() {
                                return reused;
                            }
                        }
                    }
                }
            }
            if let Some(reason) = problem.filter(|_| !announced) {
                let _ = send.blocking_send(Err(reason));
            }
            // Only EOF publishes. Any read error or premature return drops the sender.
            if let Some((send, output)) = capture {
                let _ = send.send(output);
            }
            reused
        }));
        Ok(process)
    }

    fn signal(&self, signal: &str) -> Result<()> {
        Self::signal_pid(self.child.id(), signal)
    }

    // Starting a utility for each stop and resume can consume the
    // recovery time of a short pressure window on a busy build host.
    #[cfg(unix)]
    fn signal_pid(id: u32, signal: &str) -> Result<()> {
        use rustix::process::{kill_process, Pid, Signal};
        let signal = match signal {
            "-STOP" => Signal::STOP,
            "-CONT" => Signal::CONT,
            "-INT" => Signal::INT,
            "-TERM" => Signal::TERM,
            _ => bail!("unknown test signal"),
        };
        let pid = Pid::from_raw(id.try_into()?).context("missing CLI process ID")?;
        kill_process(pid, signal).context("signal owned CLI process")
    }

    #[cfg(not(unix))]
    fn signal_pid(id: u32, signal: &str) -> Result<()> {
        let sent = Command::new("kill")
            .args([signal, &id.to_string()])
            .status()?;
        ensure!(sent.success(), "failed to signal owned CLI process");
        Ok(())
    }

    async fn stop(&mut self, signal: &str) -> Result<()> {
        self.signal(signal)?;
        timeout(Duration::from_secs(5), async {
            loop {
                if let Some(status) = self.child.try_wait()? {
                    ensure!(
                        status.success(),
                        "CLI terminated without completing shutdown"
                    );
                    return Ok(());
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .context("CLI did not stop")?
    }

    fn take_early(&mut self) -> Result<Vec<serde_json::Value>> {
        ensure!(
            self.child
                .try_wait()?
                .is_some_and(|status| status.success()),
            "early capture before clean process exit"
        );
        let mut early = self.early.take().context("early capture not configured")?;
        let _ = self
            .reader
            .take()
            .context("missing early reader")?
            .join()
            .map_err(|_| anyhow::anyhow!("early reader failed"))?;
        early
            .try_recv()
            .context("incomplete early output")?
            .finish()
    }

    async fn ready(&mut self, marker: &str) -> Result<SocketAddr> {
        let (actual, address) = timeout(Duration::from_secs(8), self.readiness.recv())
            .await
            .context("CLI startup timed out")?
            .context("CLI exited before announcing readiness")?
            .map_err(anyhow::Error::msg)?;
        ensure!(actual == marker, "unexpected CLI readiness message");
        ensure!(address.port() != 0, "CLI did not report its assigned port");
        Ok(address)
    }
}

impl Drop for Cli {
    fn drop(&mut self) {
        let start = Instant::now();
        let _ = self.child.kill();
        let signalled = Instant::now();
        let _ = self.child.wait();
        let reaped = Instant::now();
        if let Some(reader) = self.reader.take() {
            let _ = reader.join();
        }
        if start.elapsed() >= Duration::from_secs(1) {
            eprintln!(
                "slow fixture cleanup signal_ms={} wait_ms={} reader_ms={}",
                signalled.duration_since(start).as_millis(),
                reaped.duration_since(signalled).as_millis(),
                reaped.elapsed().as_millis()
            );
        }
    }
}

fn private_file(directory: &Path, name: &str, contents: impl AsRef<[u8]>) -> Result<()> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options
        .open(directory.join(name))?
        .write_all(contents.as_ref())?;
    Ok(())
}

struct Fixture {
    directory: TempDir,
    secret: SecretString,
    pin: String,
    h3: bool,
    connections: usize,
}

#[derive(Clone, Copy, Debug)]
enum Fault {
    None,
    Secret,
    Ca,
    Hostname,
    Pin,
    Path,
}

impl Fixture {
    fn new() -> Result<Self> {
        Self::for_transport(true, 2)
    }

    fn for_transport(h3: bool, connections: usize) -> Result<Self> {
        Self::with_certificate(h3, connections, &rcgen::PKCS_ECDSA_P256_SHA256)
    }

    fn with_certificate(
        h3: bool,
        connections: usize,
        algorithm: &'static rcgen::SignatureAlgorithm,
    ) -> Result<Self> {
        Self::with_lifetime(h3, connections, algorithm, false)
    }

    fn with_lifetime(
        h3: bool,
        connections: usize,
        algorithm: &'static rcgen::SignatureAlgorithm,
        expired: bool,
    ) -> Result<Self> {
        let directory = TempDir::new()?;
        let mut ca = CertificateParams::new(Vec::<String>::new())?;
        ca.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
        ca.key_usages = vec![KeyUsagePurpose::KeyCertSign, KeyUsagePurpose::CrlSign];
        ca.distinguished_name
            .push(DnType::CommonName, "Maverick local test CA");
        let ca_key = KeyPair::generate_for(algorithm)?;
        let issuer = rcgen::Issuer::from_params(&ca, &ca_key);
        let ca = ca.self_signed(&ca_key)?;
        let key = KeyPair::generate_for(algorithm)?;
        let mut leaf = CertificateParams::new(vec!["localhost".into()])?;
        if expired {
            leaf.not_after = rcgen::date_time_ymd(2001, 1, 1);
        }
        let cert = leaf.signed_by(&key, &issuer)?;
        let wrong_ca = rcgen::generate_simple_self_signed(vec!["localhost".into()])?;
        private_file(directory.path(), "ca.pem", ca.pem())?;
        private_file(directory.path(), "wrong-ca.pem", wrong_ca.cert.pem())?;
        private_file(directory.path(), "cert.pem", cert.pem())?;
        private_file(directory.path(), "key.pem", key.serialize_pem())?;
        Ok(Self {
            directory,
            secret: SecretString::generate(),
            h3,
            connections,
            pin: format!(
                "sha256/{}",
                URL_SAFE_NO_PAD.encode(Sha256::digest(cert.der()))
            ),
        })
    }

    fn server_config(&self, v2: bool) -> Result<()> {
        let input = format!(
            "version: 1\nlisten: '127.0.0.1:0'\ntls:\n  cert_path: cert.pem\n  key_path: key.pem\nmaverick:\n  tunnel_path: /local-h3\nusers:\n  - id: local-test-user\n    secret: '{}'\nfallback:\n  type: static\n  static_dir: public\nauth:\n  channel_binding:\n    enabled: true\n    require: true\n  v2:\n    enabled: {v2}\n    require: {v2}\n    accepted_epochs: [202607]\nadvanced:\n  quiche_h3: {h3}\n  max_concurrent_connections: {connections}\n  max_concurrent_connections_per_source: {connections}\n  pre_auth_max_concurrent: {connections}\n  handshake_timeout_ms: 5000\n  idle_timeout_secs: 10\n  egress:\n    allow_loopback: true\n",
            self.secret.expose_secret(),
            h3 = self.h3,
            connections = self.connections,
        );
        private_file(self.directory.path(), "server.yaml", input)
    }

    fn server_config_with_metrics(&self, v2: bool) -> Result<()> {
        self.server_config(v2)?;
        OpenOptions::new()
            .append(true)
            .open(self.directory.path().join("server.yaml"))?
            .write_all(b"metrics:\n  enabled: true\n  listen: '127.0.0.1:0'\n")?;
        Ok(())
    }

    fn client_config(&self, name: &str, server: SocketAddr, v2: bool, fault: Fault) -> Result<()> {
        let secret = if matches!(fault, Fault::Secret) {
            SecretString::generate()
        } else {
            self.secret.clone()
        };
        let ca = if matches!(fault, Fault::Ca) {
            "wrong-ca.pem"
        } else {
            "ca.pem"
        };
        let hostname = if matches!(fault, Fault::Hostname) {
            "wrong.localhost"
        } else {
            "localhost"
        };
        let pin = if matches!(fault, Fault::Pin) {
            format!("sha256/{}", URL_SAFE_NO_PAD.encode([0u8; 32]))
        } else {
            self.pin.clone()
        };
        let path = if matches!(fault, Fault::Path) {
            "/wrong-local-h3"
        } else {
            "/local-h3"
        };
        let input = format!(
            "version: 1\nlocal:\n  socks5:\n    listen: '127.0.0.1:0'\n  http_connect:\n    enabled: true\n    listen: '127.0.0.1:0'\nserver:\n  address: '{server}'\n  server_name: {hostname}\n  tunnel_path: {path}\n  credential_id: local-test-user\n  secret: '{}'\n  ca_cert: {ca}\n  cert_pin: '{pin}'\nauth:\n  channel_binding:\n    enabled: true\n    require: true\n  v2:\n    enabled: {v2}\n  rotation:\n    active_epoch: '202607'\nadvanced:\n  quiche_h3: {h3}\n  connect_timeout_ms: 5000\n  idle_timeout_secs: 10\n  stealth:\n    tls_fingerprint: browser_mimic\n",
            secret.expose_secret(),
            h3 = self.h3,
        );
        private_file(self.directory.path(), name, input)
    }
}

// A TCP listener does not reserve its UDP port. An automatic client
// probing an H2-only fixture must not reach a different test's H3 server.
async fn start_test_server(
    dir: &Path,
    ready: &'static str,
    silent_udp: bool,
) -> Result<(Cli, SocketAddr, Option<tokio::net::UdpSocket>)> {
    let ((server, address), guard) = port_guard::with_port_guard(
        async || {
            let mut server = Cli::start(dir, "server", "server.yaml")?;
            let addr = server.ready(ready).await?;
            Ok(((server, addr), addr))
        },
        async |address| {
            if silent_udp {
                tokio::net::UdpSocket::bind(address).await.map(Some)
            } else {
                Ok(None)
            }
        },
        async |(mut server, _)| server.stop("-TERM").await,
    )
    .await?;
    Ok((server, address, guard))
}

async fn reserve_test_pair() -> Result<(TcpListener, tokio::net::UdpSocket)> {
    port_guard::with_port_guard(
        async || {
            let tcp = TcpListener::bind("127.0.0.1:0").await?;
            let addr = tcp.local_addr()?;
            Ok((tcp, addr))
        },
        tokio::net::UdpSocket::bind,
        async |tcp| {
            drop(tcp);
            Ok(())
        },
    )
    .await
}

async fn socks_connect(proxy: SocketAddr, target: SocketAddr) -> Result<(TcpStream, u8)> {
    socks_connect_observed(proxy, target, None).await
}

async fn socks_connect_observed(
    proxy: SocketAddr,
    target: SocketAddr,
    mut stages: Option<&mut [Instant; 5]>,
) -> Result<(TcpStream, u8)> {
    let mut stream = TcpStream::connect(proxy).await?;
    if let Some(times) = &mut stages {
        times[1] = Instant::now();
    }
    stream.write_all(&[5, 1, 0]).await?;
    let mut greeting = [0; 2];
    stream.read_exact(&mut greeting).await?;
    ensure!(greeting == [5, 0], "SOCKS greeting failed");
    if let Some(times) = &mut stages {
        times[2] = Instant::now();
    }
    let IpAddr::V4(ip) = target.ip() else {
        bail!("expected a loopback IPv4 target")
    };
    let mut request = vec![5, 1, 0, 1];
    request.extend_from_slice(&ip.octets());
    request.extend_from_slice(&target.port().to_be_bytes());
    stream.write_all(&request).await?;
    if let Some(times) = stages {
        times[3] = Instant::now();
    }
    let mut reply = [0; 10];
    stream.read_exact(&mut reply).await?;
    ensure!(reply[0] == 5 && reply[3] == 1, "invalid SOCKS reply");
    Ok((stream, reply[1]))
}

async fn http_response(proxy: SocketAddr, target: SocketAddr) -> Result<(TcpStream, Vec<u8>)> {
    let mut stream = TcpStream::connect(proxy).await?;
    stream
        .write_all(format!("CONNECT {target} HTTP/1.1\r\nHost: {target}\r\n\r\n").as_bytes())
        .await?;
    let mut response = Vec::new();
    while !response.ends_with(b"\r\n\r\n") {
        ensure!(response.len() < 1024, "oversized HTTP CONNECT response");
        response.push(stream.read_u8().await?);
    }
    Ok((stream, response))
}

async fn http_connect(proxy: SocketAddr, target: SocketAddr) -> Result<TcpStream> {
    let (stream, response) = http_response(proxy, target).await?;
    let status = std::str::from_utf8(&response)
        .ok()
        .and_then(|response| response.split_whitespace().nth(1))
        .and_then(|status| status.parse::<u16>().ok());
    ensure!(
        response.starts_with(b"HTTP/1.1 200 "),
        "HTTP CONNECT rejected: status {status:?}"
    );
    Ok(stream)
}

async fn exchange(proxy: SocketAddr, target: SocketAddr, http: bool, payload: &[u8]) -> Result<()> {
    let stream = if http {
        http_connect(proxy, target).await?
    } else {
        let (stream, status) = socks_connect(proxy, target).await?;
        ensure!(status == 0, "SOCKS CONNECT rejected: status {status}");
        stream
    };
    exchange_payload(stream, payload).await
}

async fn exchange_payload(mut stream: TcpStream, payload: &[u8]) -> Result<()> {
    stream.write_all(payload).await?;
    stream.shutdown().await?;
    let mut received = Vec::new();
    stream.take(1024).read_to_end(&mut received).await?;
    ensure!(
        received == payload,
        "configured H3 flow changed payload bytes"
    );
    Ok(())
}

async fn echo(mut stream: TcpStream) -> Result<()> {
    let mut data = Vec::new();
    (&mut stream).take(1024).read_to_end(&mut data).await?;
    stream.write_all(&data).await?;
    stream.shutdown().await?;
    Ok(())
}

async fn checked_stage(result: Result<()>, metrics: SocketAddr, stage: &str) -> Result<()> {
    let Err(error) = result else {
        return Ok(());
    };
    let Ok(state) = soak::metrics(metrics).await else {
        return Err(error.context(format!("{stage}; server counters unavailable")));
    };
    // Only fixed numeric fields leave the fixture, never raw logs or credentials.
    let counters = [
        "active_connections",
        "active_flows",
        "active_pre_auth",
        "connection_limit_rejections",
        "source_connection_limit_rejections",
        "pre_auth_admission_rejections",
        "unauthenticated_rejections",
        "auth_rate_limit_rejections",
        "flow_limit_rejections",
        "target_connect_failures",
        "target_connect_timeouts",
    ]
    .map(|key| (key, state[key].as_u64()));
    Err(error.context(format!("{stage}; server counters: {counters:?}")))
}

async fn successful_flows(socks: SocketAddr, http: SocketAddr, metrics: SocketAddr) -> Result<()> {
    pooled_flows(socks, http, metrics).await?;
    soak::wait_for_drained(metrics, true).await
}

async fn pooled_flows(socks: SocketAddr, http: SocketAddr, metrics: SocketAddr) -> Result<()> {
    // Each request releases flow and pre-auth capacity. While the client
    // is alive its one default QUIC connection may stay ready for reuse.
    for (proxy, is_http) in [(socks, false), (http, true)] {
        let target = TcpListener::bind("127.0.0.1:0").await?;
        let address = target.local_addr()?;
        let result = async {
            tokio::try_join!(
                async { echo(target.accept().await?.0).await },
                exchange(proxy, address, is_http, b"sequential configured H3 flow")
            )?;
            soak::wait_for_idle(metrics, Some(0))
                .await
                .context("server admission cleanup")
        }
        .await;
        checked_stage(
            result,
            metrics,
            if is_http {
                "sequential HTTP CONNECT"
            } else {
                "sequential SOCKS CONNECT"
            },
        )
        .await?;
    }
    let target = TcpListener::bind("127.0.0.1:0").await?;
    let address = target.local_addr()?;
    let origin = async {
        let first = target.accept().await?.0;
        let second = target.accept().await?.0;
        tokio::try_join!(echo(first), echo(second))?;
        Ok::<_, anyhow::Error>(())
    };
    let result = async {
        tokio::try_join!(
            origin,
            exchange(socks, address, false, b"concurrent SOCKS flow"),
            exchange(http, address, true, b"concurrent HTTP CONNECT flow")
        )?;
        soak::wait_for_idle(metrics, Some(0))
            .await
            .context("server admission cleanup")
    }
    .await;
    checked_stage(result, metrics, "concurrent SOCKS/HTTP CONNECT pair").await
}

async fn rejected_before_target(socks: SocketAddr) -> Result<()> {
    let target = TcpListener::bind("127.0.0.1:0").await?;
    let rejected = async {
        let attempt = timeout(
            Duration::from_secs(6),
            socks_connect(socks, target.local_addr()?),
        )
        .await
        .context("invalid connection did not finish")?;
        if let Ok((_, status)) = attempt {
            ensure!(status != 0, "invalid credentials or TLS identity accepted");
        }
        Ok::<_, anyhow::Error>(())
    };
    tokio::select! {
        result = rejected => result?,
        accepted = target.accept() => {
            let _ = accepted?;
            bail!("rejected H3 connection reached the target");
        }
    }
    ensure!(
        timeout(Duration::from_millis(100), target.accept())
            .await
            .is_err(),
        "rejected H3 connection opened a delayed target connection"
    );
    Ok(())
}

#[path = "support/credential_rollover.rs"]
mod credential_rollover;
#[path = "support/credential_session.rs"]
mod credential_session;
#[path = "support/native_udp.rs"]
mod native_udp;
#[path = "support/selection.rs"]
mod selection;
#[path = "support/server_stop.rs"]
mod server_stop;

// Keep the last step outside the timed future so cancellation cannot erase it.
// The three fields are fixed labels, never command arguments or child output.
type PreflightStep = (&'static str, &'static str, &'static str);

async fn run_preflight(
    limit: Duration,
    run: impl AsyncFnOnce(&mut PreflightStep) -> Result<()>,
) -> Result<()> {
    let mut active = ("preflight", "setup", "fixture");
    let result = timeout(limit, run(&mut active)).await;
    let (role, phase, step) = active;
    result
        .with_context(|| format!("{role} {phase} {step} timed out"))?
        .with_context(|| format!("{role} {phase} {step} failed"))
}

async fn preflight_output(command: &mut tokio::process::Command) -> Result<std::process::Output> {
    let child = command
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .map_err(|err| anyhow::anyhow!("CLI spawn failed: {:?}", err.kind()))?;
    child
        .wait_with_output()
        .await
        .map_err(|err| anyhow::anyhow!("CLI output failed: {:?}", err.kind()))
}

#[cfg(unix)]
async fn packaged_command(dir: &Path, args: &[&str]) -> Result<std::process::Output> {
    preflight_output(
        tokio::process::Command::new(tested_cli())
            .current_dir(dir)
            .args(args)
            .env("LC_ALL", "C"),
    )
    .await
}

fn expect_preflight_success(output: &std::process::Output) -> Result<()> {
    ensure!(
        output.status.success(),
        "unexpected CLI exit: {}",
        output.status
    );
    Ok(())
}

#[cfg(unix)]
fn expect_local_rejection(
    output: &std::process::Output,
    role: &'static str,
    case: &'static str,
    step: &'static str,
    message: &'static str,
) -> Result<()> {
    use std::os::unix::process::ExitStatusExt;

    // A busy first listener can prevent startup from reaching the second.
    // Only the CLI's ordinary error exit counts, even if a killed process
    // printed the expected text before it died.
    let stderr = String::from_utf8_lossy(&output.stderr);
    let matched = stderr.contains(message);
    ensure!(
        output.status.code() == Some(1) && matched,
        "{role} {case} {step} rejection mismatch: code={:?} signal={:?} \
         expected_message={matched} socks_bind={} address_in_use={}",
        output.status.code(),
        output.status.signal(),
        stderr.contains("bind local.socks5.listen"),
        stderr.contains("Address already in use"),
    );
    Ok(())
}

#[cfg(unix)]
async fn correct_local_settings(
    active: &mut PreflightStep,
    dir: &Path,
    role: &'static str,
    file: &str,
    address: SocketAddr,
    bind_error: &'static str,
) -> Result<()> {
    use std::{fs, os::unix::fs::PermissionsExt};

    *active = (role, "setup", "read config");
    let path = dir.join(file);
    let original = fs::read_to_string(&path)?;
    let fixed = format!("listen: '{address}'");
    let conflicting = original.replace("listen: '127.0.0.1:0'", &fixed);
    let check = ["check-config", "--kind", role, "--check-local", "-c", file];
    let start = [role, "-c", file];
    for (case, yaml, mode, check_error, start_error) in [
        ("overlap", &conflicting, 0o600, "overlap on TCP", bind_error),
        (
            "permissions",
            &original,
            0o640,
            "chmod 600",
            "refusing to start",
        ),
    ] {
        *active = (role, case, "prepare");
        fs::write(&path, yaml)?;
        fs::set_permissions(&path, fs::Permissions::from_mode(mode))?;
        for (step, args, message) in [
            ("check", check.as_slice(), check_error),
            ("start", start.as_slice(), start_error),
        ] {
            *active = (role, case, step);
            let out = packaged_command(dir, args).await?;
            expect_local_rejection(&out, role, case, step, message)?;
        }
    }
    *active = (role, "corrected", "permissions");
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600))?;
    *active = (role, "corrected", "check");
    expect_preflight_success(&packaged_command(dir, &check).await?)
}

#[cfg(unix)]
fn pin_live_listener_for_restart(path: &Path, address: SocketAddr) -> Result<()> {
    // The first healthy process binds port zero. Save its live endpoint for
    // the second start so another test cannot claim a guessed port during preflight.
    let yaml = std::fs::read_to_string(path)?;
    let fixed = yaml.replacen("listen: '127.0.0.1:0'", &format!("listen: '{address}'"), 1);
    ensure!(
        fixed != yaml,
        "missing ephemeral primary listener in fixture"
    );
    std::fs::write(path, fixed)?;
    Ok(())
}

#[cfg(unix)]
#[tokio::test]
async fn preflight_distinguishes_a_busy_first_listener() -> Result<()> {
    let fixture = Fixture::for_transport(false, 2)?;
    let dir = fixture.directory.path();
    let held = TcpListener::bind("127.0.0.1:0").await?;
    let address = held.local_addr()?;
    fixture.client_config("client.yaml", address, false, Fault::None)?;
    pin_live_listener_for_restart(&dir.join("client.yaml"), address)?;
    let out = timeout(
        Duration::from_secs(10),
        packaged_command(dir, &["client", "-c", "client.yaml"]),
    )
    .await
    .context("occupied SOCKS listener check timed out")??;
    let error = expect_local_rejection(
        &out,
        "client",
        "overlap",
        "start",
        "bind local.http_connect.listen",
    )
    .unwrap_err();
    assert_eq!(
        error.to_string(),
        "client overlap start rejection mismatch: code=Some(1) signal=None \
         expected_message=false socks_bind=true address_in_use=true"
    );
    Ok(())
}

#[cfg(unix)]
#[test]
fn preflight_does_not_echo_unexpected_output() {
    use std::os::unix::process::ExitStatusExt;

    let mut out = std::process::Output {
        status: std::process::ExitStatus::from_raw(0),
        stdout: b"private output".to_vec(),
        stderr: b"private input: chmod 600".to_vec(),
    };
    let check = |out: &std::process::Output| {
        expect_local_rejection(out, "server", "permissions", "check", "chmod 600")
    };
    assert_eq!(
        check(&out).unwrap_err().to_string(),
        "server permissions check rejection mismatch: code=Some(0) signal=None \
         expected_message=true socks_bind=false address_in_use=false"
    );
    out.status = std::process::ExitStatus::from_raw(1 << 8);
    assert!(check(&out).is_ok());
    assert!(expect_preflight_success(&out).is_err());
    for code in [2, 101] {
        out.status = std::process::ExitStatus::from_raw(code << 8);
        assert!(check(&out).is_err());
    }
    out.status = std::process::ExitStatus::from_raw(9);
    assert_eq!(
        check(&out).unwrap_err().to_string(),
        "server permissions check rejection mismatch: code=None signal=Some(9) \
         expected_message=true socks_bind=false address_in_use=false"
    );
    out.stderr = b"unexpected failure\xff".to_vec();
    assert_eq!(
        check(&out).unwrap_err().to_string(),
        "server permissions check rejection mismatch: code=None signal=Some(9) \
         expected_message=false socks_bind=false address_in_use=false"
    );
}

#[tokio::test]
async fn preflight_keeps_the_interrupted_step() -> Result<()> {
    let fixture = tempfile::tempdir()?;
    let error = run_preflight(Duration::from_secs(10), async |active| {
        *active = ("client", "overlap", "check");
        let mut missing = tokio::process::Command::new(fixture.path().join("missing"));
        preflight_output(&mut missing).await?;
        Ok(())
    })
    .await
    .unwrap_err();
    assert_eq!(
        format!("{error:#}"),
        "client overlap check failed: CLI spawn failed: NotFound"
    );
    let error = run_preflight(Duration::ZERO, async |active| {
        *active = ("server", "initial", "stop");
        std::future::pending().await
    })
    .await
    .unwrap_err();
    assert_eq!(error.to_string(), "server initial stop timed out");
    Ok(())
}

#[cfg(unix)]
#[tokio::test]
async fn local_client_preflight_and_restart() -> Result<()> {
    run_preflight(Duration::from_secs(30), async |active| {
        *active = ("client", "setup", "fixture");
        let fixture = Fixture::for_transport(false, 2)?;
        let dir = fixture.directory.path();
        let address = TcpListener::bind("127.0.0.1:0").await?.local_addr()?;
        fixture.client_config("client.yaml", address, false, Fault::None)?;
        correct_local_settings(
            active,
            dir,
            "client",
            "client.yaml",
            address,
            "bind local.http_connect.listen",
        )
        .await?;
        *active = ("client", "initial", "start");
        let mut client = Cli::start(dir, "client", "client.yaml")?;
        *active = ("client", "initial", "SOCKS ready");
        let address = client.ready(SOCKS_READY).await?;
        *active = ("client", "initial", "pin listener");
        pin_live_listener_for_restart(&dir.join("client.yaml"), address)?;
        for restart in [false, true] {
            let phase = if restart { "restart" } else { "initial" };
            if restart {
                *active = ("client", phase, "start");
                client = Cli::start(dir, "client", "client.yaml")?;
                *active = ("client", phase, "SOCKS ready");
                ensure!(client.ready(SOCKS_READY).await? == address);
            }
            *active = ("client", phase, "HTTP ready");
            client.ready(HTTP_READY).await?;
            // A working listener may already own the port when preparing a restart.
            let check = [
                "check-config",
                "--kind",
                "client",
                "--check-local",
                "-c",
                "client.yaml",
            ];
            *active = ("client", phase, "check while running");
            expect_preflight_success(&packaged_command(dir, &check).await?)?;
            *active = ("client", phase, "SOCKS handshake");
            let mut stream = TcpStream::connect(address).await?;
            stream.write_all(&[5, 1, 0]).await?;
            let mut method = [0; 2];
            stream.read_exact(&mut method).await?;
            ensure!(method == [5, 0]);
            drop(stream);
            *active = ("client", phase, "stop");
            client.stop("-INT").await?;
        }
        Ok(())
    })
    .await
}

#[cfg(unix)]
#[tokio::test]
async fn local_server_preflight_and_restart() -> Result<()> {
    run_preflight(Duration::from_secs(30), async |active| {
        *active = ("server", "setup", "fixture");
        let fixture = Fixture::for_transport(false, 2)?;
        let dir = fixture.directory.path();
        fixture.server_config_with_metrics(false)?;
        let address = TcpListener::bind("127.0.0.1:0").await?.local_addr()?;
        correct_local_settings(
            active,
            dir,
            "server",
            "server.yaml",
            address,
            "Address already in use",
        )
        .await?;
        *active = ("server", "initial", "start");
        let mut server = Cli::start(dir, "server", "server.yaml")?;
        *active = ("server", "initial", "H2 ready");
        let address = server.ready(H2_SERVER_READY).await?;
        *active = ("server", "initial", "pin listener");
        pin_live_listener_for_restart(&dir.join("server.yaml"), address)?;
        for restart in [false, true] {
            let phase = if restart { "restart" } else { "initial" };
            if restart {
                *active = ("server", phase, "start");
                server = Cli::start(dir, "server", "server.yaml")?;
                *active = ("server", phase, "H2 ready");
                ensure!(server.ready(H2_SERVER_READY).await? == address);
            }
            *active = ("server", phase, "metrics ready");
            let metrics = server.ready(METRICS_READY).await?;
            *active = ("server", phase, "metrics read");
            let report = soak::metrics(metrics).await?;
            ensure!(report["active_connections"].as_u64() == Some(0));
            let check = [
                "check-config",
                "--kind",
                "server",
                "--check-local",
                "--check-tls",
                "-c",
                "server.yaml",
            ];
            *active = ("server", phase, "check while running");
            expect_preflight_success(&packaged_command(dir, &check).await?)?;
            *active = ("server", phase, "stop");
            server.stop("-TERM").await?;
        }
        Ok(())
    })
    .await
}

#[path = "support/udp_diagnostics.rs"]
mod udp_diagnostics;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn server_handle_shutdown_releases_h3_flow_and_allows_restart() -> Result<()> {
    timeout(Duration::from_secs(30), async {
        let fixture = Fixture::for_transport(true, 1)?;
        fixture.server_config(true)?;
        let mut server_config = maverick_core::ServerConfig::from_yaml_str(
            &std::fs::read_to_string(fixture.directory.path().join("server.yaml"))?,
        )?;
        server_config.tls.cert_path = fixture.directory.path().join("cert.pem");
        server_config.tls.key_path = fixture.directory.path().join("key.pem");
        server_config.advanced.idle_timeout_secs = 60;
        let server = maverick_server::start_server(server_config.clone()).await?;
        let address = server.local_addr;
        server_config.listen = address;

        fixture.client_config("client.yaml", address, true, Fault::None)?;
        let mut client_config = maverick_core::ClientConfig::from_yaml_str(
            &std::fs::read_to_string(fixture.directory.path().join("client.yaml"))?,
        )?;
        client_config.server.ca_cert = Some(fixture.directory.path().join("ca.pem"));
        client_config.advanced.idle_timeout_secs = 60;
        client_config.advanced.max_concurrent_flows = 1;
        let client = maverick_client::start_client(client_config).await?;
        let target = TcpListener::bind("127.0.0.1:0").await?;
        let (mut local, status) = socks_connect(client.local_addr, target.local_addr()?).await?;
        ensure!(status == 0, "initial H3 TCP connection was rejected");
        let (mut peer, _) = target.accept().await?;

        // Confirm both relay directions, then leave them open and silent.
        let mut byte = [0];
        local.write_all(b"u").await?;
        peer.read_exact(&mut byte).await?;
        ensure!(&byte == b"u", "initial upload changed bytes");
        peer.write_all(b"d").await?;
        local.read_exact(&mut byte).await?;
        ensure!(&byte == b"d", "initial download changed bytes");

        server.shutdown().await?;
        // Keep the endpoint silent rather than leaving a closed UDP port that
        // could notify the client through an ICMP error instead of QUIC close.
        let guard = std::net::UdpSocket::bind(address)?;
        ensure!(
            timeout(Duration::from_secs(5), peer.read(&mut byte))
                .await
                .context("server shutdown retained the target connection")??
                == 0,
            "server shutdown delivered unexpected target bytes"
        );
        ensure!(
            timeout(Duration::from_secs(5), local.read(&mut byte))
                .await
                .context("server shutdown left the H3 client waiting for idle expiry")??
                == 0,
            "server shutdown delivered unexpected local bytes"
        );

        drop(guard);
        let restarted = maverick_server::start_server(server_config).await?;
        ensure!(
            restarted.local_addr == address,
            "restarted H3 server did not reuse its endpoint"
        );
        // Keep the old local socket alive so dropping it cannot release the
        // client's single flow slot on behalf of the server shutdown.
        tokio::try_join!(
            async { echo(target.accept().await?.0).await },
            exchange(
                client.local_addr,
                target.local_addr()?,
                false,
                b"TCP after normal H3 server shutdown"
            )
        )?;
        drop(local);
        drop(peer);
        client.shutdown().await?;
        restarted.shutdown().await?;
        Ok::<_, anyhow::Error>(())
    })
    .await
    .context("H3 server API shutdown and restart test timed out")?
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn configured_cli_processes_forward_tcp_and_reject_invalid_authentication_and_tls(
) -> Result<()> {
    timeout(Duration::from_secs(90), async {
        for v2 in [false, true] {
            let fixture = Fixture::new()?;
            fixture.server_config_with_metrics(v2)?;
            let mut server = Cli::start(fixture.directory.path(), "server", "server.yaml")?;
            let server_address = server.ready(SERVER_READY).await?;
            let metrics = server.ready(METRICS_READY).await?;
            let noise = tokio::net::UdpSocket::bind("127.0.0.1:0").await?;
            noise.send_to(&[0], server_address).await?;
            drop(noise);
            fixture.client_config("client.yaml", server_address, v2, Fault::None)?;
            {
                let mut client = Cli::start(fixture.directory.path(), "client", "client.yaml")?;
                let socks = client.ready(SOCKS_READY).await?;
                let http = client.ready(HTTP_READY).await?;
                successful_flows(socks, http, metrics)
                    .await
                    .with_context(|| {
                        format!("auth v{} configured TCP forwarding", if v2 { 2 } else { 1 })
                    })?;
            }
            for (index, fault) in [
                Fault::Secret,
                Fault::Ca,
                Fault::Hostname,
                Fault::Pin,
                Fault::Path,
            ]
            .into_iter()
            .enumerate()
            {
                let name = format!("rejected-{index}.yaml");
                fixture.client_config(&name, server_address, v2, fault)?;
                let mut client = Cli::start(fixture.directory.path(), "client", &name)?;
                let socks = client.ready(SOCKS_READY).await?;
                client.ready(HTTP_READY).await?;
                let result = async {
                    rejected_before_target(socks).await?;
                    // Keep this client alive while the rejected session releases
                    // admission; killing it is a separate lifecycle test.
                    soak::wait_for_drained(metrics, true)
                        .await
                        .context("server admission cleanup after rejection")
                }
                .await;
                checked_stage(
                    result,
                    metrics,
                    &format!("auth v{} rejection: {fault:?}", if v2 { 2 } else { 1 }),
                )
                .await?;
            }
            // Rejections must release the two available connection/handshake
            // slots, so a valid pair of concurrent flows still works.
            let mut recovered = Cli::start(fixture.directory.path(), "client", "client.yaml")?;
            let socks = recovered.ready(SOCKS_READY).await?;
            let http = recovered.ready(HTTP_READY).await?;
            successful_flows(socks, http, metrics)
                .await
                .with_context(|| {
                    format!(
                        "auth v{} valid flows after rejected peers",
                        if v2 { 2 } else { 1 }
                    )
                })?;
        }
        Ok::<_, anyhow::Error>(())
    })
    .await
    .context("configured H3 CLI process test timed out")?
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn configured_h3_forwards_with_the_maximum_supported_frame_size() -> Result<()> {
    timeout(Duration::from_secs(30), async {
        let fixture = Fixture::new()?;
        fixture.server_config_with_metrics(true)?;
        let path = fixture.directory.path().join("server.yaml");
        let config = std::fs::read_to_string(&path)?.replacen(
            "advanced:\n",
            "advanced:\n  max_frame_size: 1048576\n",
            1,
        );
        ensure!(
            maverick_core::ServerConfig::from_yaml_str(&config)?
                .advanced
                .max_frame_size
                == 1_048_576,
            "fixture did not select the maximum supported frame size"
        );
        std::fs::write(&path, config)?;
        let mut server = Cli::start(fixture.directory.path(), "server", "server.yaml")?;
        let address = server.ready(SERVER_READY).await?;
        let metrics = server.ready(METRICS_READY).await?;
        fixture.client_config("client.yaml", address, true, Fault::None)?;
        let mut client = Cli::start(fixture.directory.path(), "client", "client.yaml")?;
        let socks = client.ready(SOCKS_READY).await?;
        let http = client.ready(HTTP_READY).await?;
        successful_flows(socks, http, metrics).await
    })
    .await
    .context("H3 maximum-frame configuration test timed out")?
}

// Both carriers use the same CLI binary, equivalent TLS/auth v2 settings and
// payload checks. H2 retains its normal pool and H3 its one-connection-per-flow
// behavior: this compares the currently shipped paths, not protocol limits.
async fn start_pair(fixture: &Fixture) -> Result<(Cli, Cli, SocketAddr)> {
    fixture.server_config(true)?;
    let mut server = Cli::start(fixture.directory.path(), "server", "server.yaml")?;
    let address = server
        .ready(if fixture.h3 {
            SERVER_READY
        } else {
            H2_SERVER_READY
        })
        .await?;
    fixture.client_config("client.yaml", address, true, Fault::None)?;
    let mut client = Cli::start(fixture.directory.path(), "client", "client.yaml")?;
    let socks = client.ready(SOCKS_READY).await?;
    client.ready(HTTP_READY).await?;
    Ok((server, client, socks))
}

async fn send_payload(mut send: tokio::net::tcp::OwnedWriteHalf, bytes: usize) -> Result<()> {
    let block = [0x5a; 16 * 1024];
    let mut remaining = bytes;
    while remaining > 0 {
        let len = remaining.min(block.len());
        send.write_all(&block[..len]).await?;
        remaining -= len;
    }
    send.shutdown().await?;
    Ok(())
}

async fn receive_payload(mut recv: tokio::net::tcp::OwnedReadHalf, bytes: usize) -> Result<()> {
    let mut block = [0; 16 * 1024];
    let mut received = 0;
    loop {
        let len = recv.read(&mut block).await?;
        if len == 0 {
            break;
        }
        ensure!(
            block[..len].iter().all(|b| *b == 0x5a),
            "payload corruption"
        );
        received += len;
        ensure!(received <= bytes, "unexpected extra payload");
    }
    ensure!(received == bytes, "payload truncated: {received}/{bytes}");
    Ok(())
}

async fn transfer(stream: TcpStream, send: usize, receive: usize) -> Result<()> {
    let (recv, writer) = stream.into_split();
    tokio::try_join!(send_payload(writer, send), receive_payload(recv, receive))?;
    Ok(())
}

async fn measured_flow(
    proxy: SocketAddr,
    target: &TcpListener,
    upload: usize,
    download: usize,
) -> Result<(f64, f64)> {
    timeout(Duration::from_secs(30), async {
        let address = target.local_addr()?;
        let started = Instant::now();
        let origin = async {
            let mut stream = target.accept().await?.0;
            ensure!(stream.read_u8().await? == 1, "missing transfer start");
            transfer(stream, download, upload)
                .await
                .context("target transfer")
        };
        let request = async {
            let (mut stream, status) = socks_connect(proxy, address).await?;
            ensure!(
                status == 0,
                "measured SOCKS connection rejected: status {status}, elapsed {:.3}s",
                started.elapsed().as_secs_f64()
            );
            let connect_ms = started.elapsed().as_secs_f64() * 1000.0;
            let data_started = Instant::now();
            // Do not let the target pre-buffer downloads during SOCKS setup.
            stream.write_all(&[1]).await?;
            transfer(stream, upload, download)
                .await
                .context("proxy transfer")?;
            Ok::<_, anyhow::Error>((connect_ms, data_started))
        };
        // An upload can finish writing into local buffers before the origin
        // receives its last byte. Include verification at both ends.
        let (_, (connect_ms, data_started)) = tokio::try_join!(origin, request)?;
        Ok((connect_ms, data_started.elapsed().as_secs_f64()))
    })
    .await
    .context("measured flow timed out")?
}

async fn flow_batch(
    proxy: SocketAddr,
    target: &Arc<TcpListener>,
    count: usize,
    bytes: usize,
) -> Result<()> {
    let mut tasks = tokio::task::JoinSet::new();
    for _ in 0..count {
        let target = Arc::clone(target);
        tasks.spawn(async move { measured_flow(proxy, &target, bytes, bytes).await });
    }
    while let Some(result) = tasks.join_next().await {
        result??;
    }
    Ok(())
}

async fn interrupt_flows(proxy: SocketAddr, count: usize) -> Result<()> {
    for _ in 0..count {
        let target = TcpListener::bind("127.0.0.1:0").await?;
        let (mut stream, status) = socks_connect(proxy, target.local_addr()?).await?;
        ensure!(status == 0, "interruption setup rejected");
        let (mut peer, _) = target.accept().await?;
        stream.write_all(b"partial upload").await?;
        let mut bytes = [0; 14];
        peer.read_exact(&mut bytes).await?;
        // Target disappears while the local client still holds the flow.
        drop(peer);
        let mut rest = Vec::new();
        let _ = timeout(Duration::from_secs(3), stream.read_to_end(&mut rest))
            .await
            .context("interrupted flow did not finish")?;
    }
    Ok(())
}

async fn upload_after_target_fin(proxy: SocketAddr) -> Result<()> {
    let target = TcpListener::bind("127.0.0.1:0").await?;
    let (mut stream, status) = socks_connect(proxy, target.local_addr()?).await?;
    ensure!(status == 0, "half-close setup rejected");
    let (mut peer, _) = target.accept().await?;
    peer.shutdown().await?;
    let mut byte = [0];
    ensure!(
        stream.read(&mut byte).await? == 0,
        "target FIN not forwarded"
    );
    // Wait for the target FIN before starting the upload: this deterministically
    // reproduces the former H2 truncation instead of relying on scheduling.
    tokio::try_join!(
        transfer(stream, 512 * 1024, 0),
        transfer(peer, 0, 512 * 1024)
    )?;
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn configured_carriers_survive_repeated_concurrent_and_interrupted_flows() -> Result<()> {
    timeout(Duration::from_secs(90), async {
        for h3 in [false, true] {
            let fixture = Fixture::for_transport(h3, 16)?;
            let (_server, _client, proxy) = start_pair(&fixture).await?;
            let target = Arc::new(TcpListener::bind("127.0.0.1:0").await?);
            upload_after_target_fin(proxy).await?;
            // Target FIN before upload completion must not truncate the upload.
            for (upload, download) in [
                (4 * 1024 * 1024, 0),
                (0, 4 * 1024 * 1024),
                (4 * 1024 * 1024, 4 * 1024 * 1024),
            ] {
                measured_flow(proxy, &target, upload, download).await?;
            }
            for _ in 0..8 {
                flow_batch(proxy, &target, 8, 64 * 1024).await?;
            }
            interrupt_flows(proxy, 8).await?;
            flow_batch(proxy, &target, 8, 256 * 1024).await?;
        }
        Ok::<_, anyhow::Error>(())
    })
    .await
    .context("carrier stability test timed out")?
}

fn percentile(samples: &[f64], percent: usize) -> f64 {
    let mut ordered = samples.to_vec();
    ordered.sort_by(f64::total_cmp);
    ordered[(ordered.len() * percent).div_ceil(100).saturating_sub(1)]
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "manual release-mode loopback comparison; timings are not CI thresholds"]
async fn compare_h2_h3_loopback() -> Result<()> {
    ensure!(!cfg!(debug_assertions), "run comparison with --release");
    timeout(Duration::from_secs(300), async {
        for h3 in [false, true] {
            let carrier = if h3 { "h3" } else { "h2" };
            let host = tokio::task::spawn_blocking(host_context::sample).await??;
            println!("comparison_host {}", serde_json::json!({"carrier":carrier, "phase":"before", "host":host}));
            println!("comparison starting carrier={carrier}");
            let fixture = Fixture::for_transport(h3, 32)?;
            let (_server, _client, proxy) = start_pair(&fixture).await?;
            let target = Arc::new(TcpListener::bind("127.0.0.1:0").await?);
            let (cold, _) = measured_flow(proxy, &target, 1024, 1024).await?;
            let mut connects = Vec::new();
            for _ in 0..100 {
                connects.push(measured_flow(proxy, &target, 1024, 1024).await?.0);
            }
            println!("comparison carrier={carrier} cold_connect_ms={cold:.3} connect_p50_ms={:.3} connect_p95_ms={:.3}", percentile(&connects, 50), percentile(&connects, 95));
            for (direction, upload, download) in [
                ("upload", 8 * 1024 * 1024, 0),
                ("download", 0, 8 * 1024 * 1024),
                ("duplex", 8 * 1024 * 1024, 8 * 1024 * 1024),
            ] {
                let mut speeds = Vec::new();
                for _ in 0..3 {
                    let (_, seconds) = measured_flow(proxy, &target, upload, download).await?;
                    speeds.push((upload + download) as f64 / (1024.0 * 1024.0) / seconds);
                }
                println!("comparison carrier={carrier} direction={direction} median_mib_s={:.3}", percentile(&speeds, 50));
            }
            let started = Instant::now();
            let mut completed = 0;
            while started.elapsed() < Duration::from_secs(30) {
                flow_batch(proxy, &target, 8, 64 * 1024).await.with_context(|| format!("{carrier} sustained after {completed} successful flows"))?;
                completed += 8;
                // Bound offered load below the existing replay-cache budget.
                // Reuse one target listener instead of exhausting ephemeral ports.
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
            interrupt_flows(proxy, 8).await?;
            flow_batch(proxy, &target, 8, 256 * 1024).await?;
            println!("comparison carrier={carrier} sustained_seconds={:.3} concurrency=8 batch_pause_ms=100 completed={completed} interrupted=8 recovery=passed", started.elapsed().as_secs_f64());
            let host = tokio::task::spawn_blocking(host_context::sample).await??;
            println!("comparison_host {}", serde_json::json!({"carrier":carrier, "phase":"after", "host":host}));
        }
        Ok::<_, anyhow::Error>(())
    }).await.context("local comparison timed out")?
}

#[path = "support/pq_tls.rs"]
mod pq_tls;

fn check_staged_profile(output: &std::process::Output) -> Result<()> {
    expect_preflight_success(output)?;
    let report: serde_json::Value = serde_json::from_slice(&output.stdout)
        .map_err(|err| anyhow::anyhow!("invalid staging report: {:?}", err.classify()))?;
    ensure!(report["ok"] == true, "missing staging success");
    ensure!(
        report["remote"] == "unverified",
        "missing unverified remote"
    );
    Ok(())
}

#[cfg(unix)]
#[test]
fn preflight_requires_a_complete_staging_report_and_normal_exit() -> Result<()> {
    use std::os::unix::process::ExitStatusExt;

    let mut out = std::process::Output {
        status: std::process::ExitStatus::from_raw(0),
        stdout: br#"{"ok":true,"remote":"unverified"}"#.to_vec(),
        stderr: b"private diagnostic".to_vec(),
    };
    check_staged_profile(&out)?;
    out.status = std::process::ExitStatus::from_raw(9);
    assert!(check_staged_profile(&out).is_err());
    out.status = std::process::ExitStatus::from_raw(0);
    for (data, reason) in [
        (
            r#"{"ok":true,"remote":"private"#,
            "invalid staging report: Eof",
        ),
        (r#"{"ok":true}"#, "missing unverified remote"),
        (r#"{"remote":"unverified"}"#, "missing staging success"),
    ] {
        out.stdout = data.as_bytes().to_vec();
        assert_eq!(check_staged_profile(&out).unwrap_err().to_string(), reason);
    }
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn staged_client_preflight_and_restart() -> Result<()> {
    run_preflight(Duration::from_secs(40), async |active| {
        for h3 in [false, true] {
            let route = if h3 { "H3" } else { "H2" };
            *active = (route, "server", "fixture");
            let f = Fixture::for_transport(h3, 10)?;
            f.server_config(true)?;
            let dir = f.directory.path();
            *active = (route, "server", "start");
            let mut server = Cli::start(dir, "server", "server.yaml")?;
            *active = (route, "server", "ready");
            let addr = server
                .ready(if h3 { SERVER_READY } else { H2_SERVER_READY })
                .await?;
            // Both credentials are well formed. Only the first is authorized.
            for (name, fault) in [("first", Fault::None), ("replacement", Fault::Secret)] {
                *active = (route, name, "prepare");
                let file = format!("{name}.yaml");
                f.client_config(&file, addr, true, fault)?;
                *active = (route, name, "stage");
                let staged = preflight_output(
                    tokio::process::Command::new(tested_cli())
                        .current_dir(dir)
                        .args(["doctor", "--json", "-c", &file, "--stage", name]),
                )
                .await?;
                check_staged_profile(&staged)?;
            }
            *active = (route, "target", "bind");
            let target = TcpListener::bind("127.0.0.1:0").await?;
            for (name, phase, accepted) in [
                ("first", "initial", true),
                ("replacement", "replacement", false),
                ("first", "restored", true),
            ] {
                *active = (route, phase, "client start");
                let mut client = Cli::start(&dir.join(name), "client", "client.yaml")?;
                *active = (route, phase, "SOCKS ready");
                let socks = client.ready(SOCKS_READY).await?;
                *active = (route, phase, "admission");
                let (stream, status) = socks_connect(socks, target.local_addr()?).await?;
                ensure!(
                    (status == 0) == accepted,
                    "unexpected outcome after profile selection"
                );
                if accepted {
                    *active = (route, phase, "target accept");
                    let peer = target.accept().await?.0;
                    *active = (route, phase, "exchange");
                    tokio::try_join!(echo(peer), exchange_payload(stream, b"restored"))?;
                }
                *active = (route, phase, "client stop");
                client.stop("-TERM").await?;
            }
            *active = (route, "server", "stop");
            server.stop("-TERM").await?;
        }
        Ok(())
    })
    .await
}
