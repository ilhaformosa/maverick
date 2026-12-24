use super::{support::socks_connect, Relay};
use anyhow::{ensure, Context, Result};
use maverick_core::ClientConfig;
use rustix::process::{kill_process, Pid, Signal};
use std::fs;
use std::net::SocketAddr;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream, UdpSocket};
use tokio::process::{Child, Command};
use tokio::task::JoinHandle;
use tokio::time::{timeout, Duration};

const LOOPBACK: &str = "127.0.0.1:0";

async fn cli(binary: &Path, dir: &Path, args: &[&str]) -> Result<Vec<u8>> {
    let out = Command::new(binary)
        .args(args)
        .current_dir(dir)
        .kill_on_drop(true)
        .output()
        .await?;
    ensure!(
        out.status.success(),
        "packaged CLI command {} failed ({})",
        args[0],
        out.status
    );
    Ok(out.stdout)
}

#[derive(Default)]
struct Observations {
    tcp: Vec<&'static str>,
    pool: Vec<u64>,
}

struct Running {
    child: Child,
    observations: JoinHandle<Result<Observations>>,
    address: SocketAddr,
}

// Drain stderr concurrently so even a noisy child cannot block readiness.
// Only a fixed label leaves this function. Never print child diagnostics.
async fn startup_reason(mut stream: impl tokio::io::AsyncRead + Unpin) -> &'static str {
    let mut prefix = Vec::new();
    if (&mut stream)
        .take(4096)
        .read_to_end(&mut prefix)
        .await
        .is_err()
    {
        return "unavailable";
    }
    let message = String::from_utf8_lossy(&prefix);
    let reason = if message.contains("Address already in use") {
        if message.contains("bind dual TCP listener") {
            "dual TCP address in use"
        } else if message.contains("bind dual UDP listener") {
            "dual UDP address in use"
        } else {
            "address in use"
        }
    } else if message.contains("Permission denied") {
        "permission denied"
    } else if message.contains("No such file or directory") {
        "missing file"
    } else {
        "unclassified"
    };
    if prefix.len() == 4096 {
        let _ = tokio::io::copy(&mut stream, &mut tokio::io::sink()).await;
    }
    reason
}

#[tokio::test]
async fn package_startup_reports_only_fixed_reasons_and_drains_the_stream() {
    for (message, expected) in [
        ("Address already in use (os error 98)", "address in use"),
        (
            "bind dual TCP listener\nAddress already in use (os error 98)",
            "dual TCP address in use",
        ),
        (
            "bind dual UDP listener\nAddress already in use (os error 48)",
            "dual UDP address in use",
        ),
        ("Address already in use (os error 48)", "address in use"),
        ("Permission denied", "permission denied"),
        ("No such file or directory", "missing file"),
        ("unexpected input", "unclassified"),
    ] {
        let data = format!(
            "Error: {message}\n{}Address already in use",
            "unprinted".repeat(1024)
        );
        let mut bytes = data.as_bytes();
        assert_eq!(startup_reason(&mut bytes).await, expected);
        assert!(bytes.is_empty());
    }
}

impl Running {
    async fn start(directory: &Path, role: &str, marker: &str) -> Result<Self> {
        let mut child = Command::new(directory.join("maverick"))
            .current_dir(directory)
            .args([role, "-c", "config.yaml"])
            .env("RUST_LOG", "info,maverick_client::connection_manager=debug")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()?;
        let errors = tokio::spawn(startup_reason(
            child.stderr.take().context("missing CLI stderr")?,
        ));
        let mut lines = BufReader::new(child.stdout.take().context("missing CLI stdout")?).lines();
        let address = loop {
            let Some(line) = lines.next_line().await? else {
                let status = child.wait().await?;
                let reason = errors.await.unwrap_or("unavailable");
                anyhow::bail!("packaged {role} exited before readiness ({status}, {reason})");
            };
            if line.contains(marker) {
                let (_, port) = line
                    .split_once("127.0.0.1:")
                    .context("non-loopback readiness")?;
                let port = port
                    .chars()
                    .take_while(char::is_ascii_digit)
                    .collect::<String>()
                    .parse::<u16>()?;
                ensure!(port != 0);
                break SocketAddr::from(([127, 0, 0, 1], port));
            }
        };
        let observations = tokio::spawn(async move {
            let mut obs = Observations::default();
            while let Some(line) = lines.next_line().await? {
                for carrier in ["H2", "H3"] {
                    if line.contains(&format!(
                        "automatic selection chose {carrier} for new TCP connection"
                    )) {
                        obs.tcp.push(carrier);
                    }
                }
                if line.contains("Maverick H2 pool shutdown summary:") {
                    let (_, count) = line
                        .split_once("connections_created=")
                        .context("missing pool count")?;
                    obs.pool.push(
                        count
                            .chars()
                            .take_while(char::is_ascii_digit)
                            .collect::<String>()
                            .parse()?,
                    );
                }
            }
            errors.await?;
            Ok(obs)
        });
        Ok(Self {
            child,
            address,
            observations,
        })
    }

    async fn stop(mut self, signal: Signal) -> Result<Observations> {
        let pid = Pid::from_raw(self.child.id().context("CLI exited early")? as i32)
            .context("invalid PID")?;
        kill_process(pid, signal)?;
        ensure!(self.child.wait().await?.success(), "CLI shutdown failed");
        self.observations.await?
    }
}

async fn transfer(socks: SocketAddr) -> Result<()> {
    let tcp = TcpListener::bind(LOOPBACK).await?;
    let mut app = socks_connect(socks, tcp.local_addr()?).await?;
    let (mut target, _) = tcp.accept().await?;
    let upload = vec![0x31; 8193];
    let download = vec![0x92; 6145];
    app.write_all(&upload).await?;
    app.shutdown().await?;
    let mut bytes = Vec::new();
    target.read_to_end(&mut bytes).await?;
    ensure!(bytes == upload, "TCP upload or EOF");
    target.write_all(&download).await?;
    target.shutdown().await?;
    bytes.clear();
    app.read_to_end(&mut bytes).await?;
    ensure!(bytes == download, "TCP download or EOF");

    let mut control = TcpStream::connect(socks).await?;
    control.write_all(&[5, 1, 0]).await?;
    let mut method = [0; 2];
    control.read_exact(&mut method).await?;
    ensure!(method == [5, 0]);
    control.write_all(&[5, 3, 0, 1, 0, 0, 0, 0, 0, 0]).await?;
    let mut reply = [0; 10];
    control.read_exact(&mut reply).await?;
    ensure!(
        reply[..8] == [5, 0, 0, 1, 127, 0, 0, 1],
        "UDP association did not return loopback"
    );
    let app = UdpSocket::bind(LOOPBACK).await?;
    app.connect(SocketAddr::from((
        [127, 0, 0, 1],
        u16::from_be_bytes([reply[8], reply[9]]),
    )))
    .await?;
    let target = UdpSocket::bind(LOOPBACK).await?;
    let mut header = vec![0, 0, 0, 1, 127, 0, 0, 1];
    header.extend_from_slice(&target.local_addr()?.port().to_be_bytes());
    let mut buf = [0; 256];
    let mut first_peer = None;
    for request in [b"upload-one".as_slice(), b"upload-two"] {
        app.send(&[&header, request].concat()).await?;
        let (size, peer) = target.recv_from(&mut buf).await?;
        ensure!(&buf[..size] == request && peer.ip().is_loopback());
        ensure!(
            *first_peer.get_or_insert(peer) == peer,
            "UDP source port changed"
        );
        for suffix in [b"-first".as_slice(), b"-second"] {
            let response = [request, suffix].concat();
            target.send_to(&response, peer).await?;
            let size = app.recv(&mut buf).await?;
            ensure!(
                buf[..size] == [header.as_slice(), &response].concat(),
                "independent UDP reply"
            );
        }
    }
    Ok(())
}

fn replace(input: &str, from: &str, to: &str) -> Result<String> {
    ensure!(
        input.matches(from).count() == 1,
        "unexpected generated config template"
    );
    Ok(input.replacen(from, to, 1))
}

struct Installation {
    directory: PathBuf,
    backup: PathBuf,
    updated: String,
}

impl Installation {
    fn new(root: &Path, role: &str, old: &Path, original: &str, setting: &str) -> Result<Self> {
        let directory = root.join(role);
        let backup = root.join(format!("{role}-backup"));
        fs::create_dir(&directory)?;
        fs::create_dir(&backup)?;
        fs::create_dir(directory.join("public"))?;
        fs::copy(old, directory.join("maverick"))?;
        let path = directory.join("config.yaml");
        use std::io::Write;
        fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&path)?
            .write_all(original.as_bytes())?;
        for file in ["maverick", "config.yaml"] {
            fs::copy(directory.join(file), backup.join(file))?;
        }
        let (key, _) = setting.split_once(": ").context("bad fixture setting")?;
        let updated = replace(original, setting, &format!("{key}: 64"))?;
        Ok(Self {
            directory,
            backup,
            updated,
        })
    }

    fn install(&self, candidate: Option<&Path>) -> Result<()> {
        let program = self.directory.join("maverick");
        let config = self.directory.join("config.yaml");
        // macOS can cache the code signature of a previously executed inode.
        // Stage the executable beside the live path for both upgrade and rollback.
        let previous_inode = fs::metadata(&program)?.ino();
        let incoming = self.directory.join("maverick.incoming");
        let original = self.backup.join("maverick");
        fs::copy(candidate.unwrap_or(&original), &incoming)?;
        fs::rename(incoming, &program)?;
        ensure!(
            fs::metadata(&program)?.ino() != previous_inode,
            "installer reused the live executable inode"
        );
        if candidate.is_some() {
            fs::write(config, &self.updated)?;
        } else {
            fs::copy(self.backup.join("config.yaml"), config)?;
        }
        Ok(())
    }

    async fn verify(&self, role: &str, binary: &Path, upgraded: bool) -> Result<()> {
        let program = self.directory.join("maverick");
        let config = self.directory.join("config.yaml");
        ensure!(
            fs::read(&program)? == fs::read(binary)?,
            "installed program mismatch"
        );
        let expected = if upgraded {
            self.updated.clone()
        } else {
            fs::read_to_string(self.backup.join("config.yaml"))?
        };
        ensure!(
            fs::read_to_string(&config)? == expected,
            "installed config mismatch"
        );
        ensure!(
            fs::metadata(&config)?.permissions().mode() & 0o077 == 0,
            "non-private config"
        );
        ensure!(
            cli(
                &program,
                &self.directory,
                &["check-config", "--kind", role, "-c", "config.yaml"]
            )
            .await?
                == format!("{role} config OK\n").as_bytes()
        );
        Ok(())
    }
}

// Reserve both protocols before assigning the DNS socket. A TCP port
// selected by the OS can already be occupied on UDP. As in start_dual,
// reselect only during setup and only on a UDP address conflict.
async fn reserve_udp(tcp: &mut TcpListener) -> Result<UdpSocket> {
    let mut remaining = 3;
    loop {
        match UdpSocket::bind(tcp.local_addr()?).await {
            Ok(udp) => return Ok(udp),
            Err(e) if e.kind() == std::io::ErrorKind::AddrInUse && remaining > 0 => {
                remaining -= 1;
                *tcp = TcpListener::bind(LOOPBACK).await?;
            }
            Err(e) => return Err(e).context("reserve package UDP listener"),
        }
    }
}

// A stopped server cannot hold its port while the next files are installed
// and verified. Reclaim the same address immediately, with no reselection.
// The silent UDP listener for auto-h2-only already spans all five states.
async fn hold_for_restart(
    origin: SocketAddr,
    route: &str,
) -> Result<(Option<TcpListener>, Option<UdpSocket>)> {
    let tcp = if route == "direct-h3" {
        None
    } else {
        Some(
            TcpListener::bind(origin)
                .await
                .context("reclaim original TCP port")?,
        )
    };
    let udp = if matches!(route, "direct-h3" | "auto-dual" | "auto-native") {
        Some(
            UdpSocket::bind(origin)
                .await
                .context("reclaim original UDP port")?,
        )
    } else {
        None
    };
    Ok((tcp, udp))
}

#[tokio::test]
async fn package_restart_holds_the_same_ports_and_rejects_contention() -> Result<()> {
    let mut tcp = TcpListener::bind(LOOPBACK).await?;
    let udp = reserve_udp(&mut tcp).await?;
    let origin = tcp.local_addr()?;
    drop(tcp);
    let h2 = hold_for_restart(origin, "auto-h2-only").await?;
    ensure!(h2.0.as_ref().unwrap().local_addr()? == origin && h2.1.is_none());
    ensure!(hold_for_restart(origin, "auto-dual").await.is_err());
    drop(h2);
    ensure!(hold_for_restart(origin, "auto-dual").await.is_err());
    drop(udp);
    for _ in 0..4 {
        let pair = hold_for_restart(origin, "auto-dual").await?;
        ensure!(pair.0.as_ref().unwrap().local_addr()? == origin);
        ensure!(pair.1.as_ref().unwrap().local_addr()? == origin);
        ensure!(UdpSocket::bind(origin).await.is_err());
        ensure!(TcpListener::bind(origin).await.is_err());
    }
    let h3 = hold_for_restart(origin, "direct-h3").await?;
    ensure!(h3.0.is_none() && h3.1.as_ref().unwrap().local_addr()? == origin);
    Ok(())
}

#[tokio::test]
async fn package_origin_reserves_udp_before_dns() -> Result<()> {
    let mut tcp = TcpListener::bind(LOOPBACK).await?;
    let occupied = reserve_udp(&mut tcp).await?;
    let selected = reserve_udp(&mut tcp).await?;
    let dns = UdpSocket::bind(LOOPBACK).await?;
    ensure!(selected.local_addr()? == tcp.local_addr()?);
    ensure!(selected.local_addr()? != occupied.local_addr()?);
    ensure!(selected.local_addr()? != dns.local_addr()?);
    Ok(())
}

async fn route(old: &Path, new: &Path, name: &str, flags: &[&str]) -> Result<usize> {
    let files = tempfile::tempdir()?;
    let root = files.path();
    let leaf = rcgen::generate_simple_self_signed(vec!["localhost".into()])?;
    let cert = root.join("origin.pem");
    fs::write(&cert, leaf.cert.pem())?;
    let key = root.join("origin.key");
    use std::io::Write;
    fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&key)?
        .write_all(leaf.signing_key.serialize_pem().as_bytes())?;
    let cert = cert.to_str().context("cert path")?;
    let mut args = vec!["gen-config"];
    args.extend(flags);
    if name == "protected-h2" {
        args.extend([
            "--relay",
            "--origin-name",
            "localhost",
            "--origin-cert",
            cert,
            "--origin-ca",
            cert,
        ]);
    }
    cli(old, root, &args).await?;
    let mut tcp = TcpListener::bind(LOOPBACK).await?;
    // Automatic selection probes UDP even when the origin only serves H2.
    // Hold that port silent across every installation so another socket
    // cannot answer the probe. The dual and H3 servers need it at startup.
    let (udp, _silent_udp) = match name {
        "direct-h3" | "auto-dual" | "auto-native" => (Some(reserve_udp(&mut tcp).await?), None),
        "auto-h2-only" => (None, Some(reserve_udp(&mut tcp).await?)),
        _ => (None, None),
    };
    let origin = tcp.local_addr()?;
    let mut reservation = Some((Some(tcp), udp));
    let client = fs::read_to_string(root.join("client.generated.yaml"))?;
    let client = replace(&client, "127.0.0.1:1080", LOOPBACK)?;
    let client = replace(&client, "example.com:443", &origin.to_string())?;
    let client = replace(
        &client,
        "server_name: \"example.com\"",
        "server_name: \"localhost\"",
    )?;
    let mut client = replace(
        &client,
        "ca_cert: null",
        &format!("ca_cert: {}", serde_json::to_string(cert)?),
    )?;
    let relay = if name == "protected-h2" {
        let cfg = ClientConfig::from_yaml_str(&client)
            .map_err(|_| anyhow::anyhow!("protected origin configuration"))?;
        let relay = Relay::start(cfg).await?;
        client = replace(&client, &origin.to_string(), &relay.config.server.address)?;
        // Only outer trust changes for the intermediary. The inner origin pin stays in the YAML.
        let outer =
            serde_json::to_string(relay.config.server.ca_cert.as_deref().context("edge CA")?)?;
        client = client.replacen(
            &format!("ca_cert: {}", serde_json::to_string(cert)?),
            &format!("ca_cert: {outer}"),
            1,
        );
        Some(relay)
    } else {
        None
    };
    let server = fs::read_to_string(root.join("server.generated.yaml"))?;
    let server = replace(&server, "0.0.0.0:443", &origin.to_string())?;
    let server = replace(&server, "./certs/fullchain.pem", cert)?;
    let server = replace(
        &server,
        "./certs/privkey.pem",
        key.to_str().context("key path")?,
    )?;
    let server = replace(&server, "allow_loopback: false", "allow_loopback: true")?;
    let dns = UdpSocket::bind(LOOPBACK).await?;
    let mut server = replace(&server, "1.1.1.1:53", &dns.local_addr()?.to_string())?;
    if name == "auto-h2-only" {
        server = replace(&server, "dual_h2_h3: true", "dual_h2_h3: false")?;
    }
    let initial_install = std::time::Instant::now();
    let client = Installation::new(root, "client", old, &client, "max_concurrent_flows: 256")?;
    let server = Installation::new(
        root,
        "server",
        old,
        &server,
        "max_concurrent_flows_per_user: 128",
    )?;
    let installed = initial_install.elapsed();
    let marker = match name {
        "direct-h3" => "Maverick H3 server listening",
        "auto-dual" | "auto-native" => "Maverick H2/H3 server listening",
        _ => "Maverick server listening",
    };
    let mut passed = 0;
    for (phase, c, s) in [
        ("baseline", false, false),
        ("new-client", true, false),
        ("new-server", false, true),
        ("upgraded", true, true),
        ("restored", false, false),
    ] {
        println!("package trial: route={name} phase={phase}");
        let install = if phase == "baseline" {
            installed
        } else {
            let start = std::time::Instant::now();
            client.install(c.then_some(new))?;
            server.install(s.then_some(new))?;
            start.elapsed()
        };
        // Keep the port reservation until both offline checks pass.
        let verify = std::time::Instant::now();
        tokio::try_join!(
            client.verify("client", if c { new } else { old }, c),
            server.verify("server", if s { new } else { old }, s)
        )?;
        let verified = verify.elapsed();
        let before = relay.as_ref().map(|r| r.capture.lock().unwrap().len());
        // Every installation and rollback must still bind the original port.
        drop(reservation.take());
        let startup = std::time::Instant::now();
        // The origin must keep the same port through every upgrade. Bind it
        // before the OS can give that port to the new SOCKS listener.
        let running = Running::start(&server.directory, "server", marker)
            .await
            .with_context(|| format!("{name} {phase} server startup"))?;
        ensure!(running.address == origin);
        let proxy = Running::start(
            &client.directory,
            "client",
            "Maverick SOCKS5 client listening",
        )
        .await
        .with_context(|| format!("{name} {phase} client startup"))?;
        let ready = startup.elapsed();
        let exchange = std::time::Instant::now();
        let result = transfer(proxy.address).await;
        let sent = exchange.elapsed();
        let stopping = std::time::Instant::now();
        let observations = proxy.stop(Signal::INT).await;
        let stopped = running.stop(Signal::TERM).await;
        let shutdown = stopping.elapsed();
        let next =
            if stopped.is_ok() && result.is_ok() && observations.is_ok() && phase != "restored" {
                Some(hold_for_restart(origin, name).await)
            } else {
                None
            };
        println!(
            "package elapsed_ms: route={name} phase={phase} offline={} startup={} exchange={} shutdown={} install={}",
            verified.as_millis(),
            ready.as_millis(),
            sent.as_millis(),
            shutdown.as_millis(),
            install.as_millis()
        );
        result.with_context(|| {
            let selected = observations.as_ref().ok().map(|obs| &obs.tcp);
            format!("{name} {phase} transfer, automatic TCP selection {selected:?}")
        })?;
        let obs = observations?;
        stopped?;
        reservation = next
            .transpose()
            .with_context(|| format!("{name} {phase} restart reservation"))?;
        if name.starts_with("auto-") {
            let expected = if name == "auto-h2-only" { "H2" } else { "H3" };
            ensure!(
                obs.tcp == [expected],
                "{name} {phase} expected one {expected} selection, observed {:?}, H2 pool counts {:?}",
                obs.tcp,
                obs.pool
            );
            if expected == "H3" {
                ensure!(obs.pool == [0], "unexpected pooled H2 connection");
            }
        }
        if let (Some(relay), Some(before)) = (&relay, before) {
            ensure!(
                relay.capture.lock().unwrap().len() > before,
                "relay saw no traffic"
            );
        }
        println!("{name} {phase}: TCP and UDP passed");
        passed += 1;
    }
    Ok(passed)
}

#[tokio::test]
#[ignore = "requires both verified native release archives"]
async fn stable_patch_package_interop() -> Result<()> {
    let old = PathBuf::from(
        std::env::var_os("MAVERICK_BASELINE_CLI").context("missing baseline program")?,
    )
    .canonicalize()?;
    let new = PathBuf::from(
        std::env::var_os("MAVERICK_CANDIDATE_CLI").context("missing candidate program")?,
    )
    .canonicalize()?;
    let dir = tempfile::tempdir()?;
    let baseline_version =
        std::env::var("MAVERICK_BASELINE_VERSION").unwrap_or_else(|_| "1.2.0".into());
    for (binary, version) in [
        (&old, baseline_version.as_str()),
        (&new, env!("CARGO_PKG_VERSION")),
    ] {
        let output = cli(binary, dir.path(), &["version"]).await?;
        ensure!(
            output.split(|&b| b == b'\n').next() == Some(format!("maverick {version}").as_bytes()),
            "packaged CLI version"
        );
    }
    let check = async |name: &str, flags: &[&str]| {
        timeout(Duration::from_secs(90), route(&old, &new, name, flags))
            .await
            .with_context(|| format!("{name} timed out"))?
            .with_context(|| format!("package route {name}"))
    };
    let fallback = check("auto-h2-only", &[]);
    let others = async {
        let mut passed = 0;
        for (name, flags) in [
            ("direct-h2", &["--h2"][..]),
            ("direct-h3", &["--quiche-h3"]),
            ("auto-dual", &[]),
            ("auto-native", &["--udp-policy", "native_required"]),
            ("protected-h2", &[]),
        ] {
            passed += check(name, flags).await?;
        }
        Ok::<_, anyhow::Error>(passed)
    };
    // No other live installation should request an ephemeral port during
    // a Linux restart. Still check both groups, including on failure.
    let (fallback, others) = if cfg!(target_os = "linux") {
        (fallback.await, others.await)
    } else {
        tokio::join!(fallback, others)
    };
    let passed = fallback? + others?;
    ensure!(passed == 30, "incomplete package matrix: {passed}/30");
    println!("Stable patch package matrix: {passed}/30 passed");
    Ok(())
}
