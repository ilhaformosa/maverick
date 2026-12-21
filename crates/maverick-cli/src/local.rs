//! Real loopback endpoints shared by user-smoke and bench-local.
use super::{init_tracing, mode_name, parse_mode, tls_fingerprint_name, write_private_file};
use anyhow::{ensure, Context, Result};
use maverick_client::start_client;
use maverick_core::config::{
    ClientAdvancedConfig, ClientServerConfig, FallbackConfig, LocalConfig, LogConfig,
    MaverickServerConfig, ServerAdvancedConfig, ShapingConfig, Socks5Config, TlsConfig, UserConfig,
};
use maverick_core::{ClientConfig, SecretString, ServerConfig};
use maverick_server::start_server;
use std::fs;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::time::timeout;

#[derive(Debug, clap::Args)]
pub(super) struct Bench {
    #[arg(long, default_value_t = 1024 * 1024)]
    bytes: usize,
    #[arg(long, default_value_t = 1)]
    concurrency: usize,
    /// Number of equal-sized batches per path, alternating which path goes first.
    #[arg(long, default_value_t = 5)]
    rounds: usize,
    /// Outside the timed batches. Defaults to 25 ms per concurrent flow for
    /// runs over 1024 flows per path, zero for smaller runs.
    #[arg(long)]
    pause_ms: Option<u64>,
    /// Use fixed H3 for the proxy path. The default is fixed H2.
    #[arg(long)]
    quiche_h3: bool,
    #[arg(long, value_parser = ["auto", "stable", "private"], default_value = "auto")]
    mode: String,
    #[arg(long)]
    client_shaping: bool,
    #[arg(long)]
    server_shaping: bool,
}

async fn check_udp_session(mut config: ClientConfig) -> Result<()> {
    use maverick_client::connector::{Bytes, ProxyConnector, TargetAddr};
    use maverick_core::config::UdpPolicy;
    tokio::time::timeout(Duration::from_secs(5), async {
        config.advanced.udp_policy = Some(if config.advanced.quiche_h3 {
            UdpPolicy::NativeRequired
        } else {
            UdpPolicy::AllowReliable
        });
        let connector = ProxyConnector::new(config)?;
        let target = tokio::net::UdpSocket::bind("127.0.0.1:0").await?;
        let mut session = connector
            .open_udp(
                TargetAddr::Ipv4(std::net::Ipv4Addr::LOCALHOST),
                target.local_addr()?.port(),
            )
            .await?;
        let mut data = [0; 64];
        let mut peer = None;
        for _ in 0..2 {
            anyhow::ensure!(
                session.send(Bytes::from_static(b"udp-session-smoke"))?,
                "UDP smoke packet not queued"
            );
            let (size, source) = target.recv_from(&mut data).await?;
            anyhow::ensure!(
                &data[..size] == b"udp-session-smoke",
                "UDP smoke upload mismatch"
            );
            if let Some(peer) = peer {
                anyhow::ensure!(peer == source, "UDP source port changed");
            }
            peer = Some(source);
        }
        for _ in 0..2 {
            target
                .send_to(
                    b"independent-reply",
                    peer.context("missing UDP smoke source")?,
                )
                .await?;
            anyhow::ensure!(
                session.recv().await?.as_ref() == b"independent-reply",
                "UDP smoke response mismatch"
            );
        }
        session.close().await?;
        connector.close();
        Ok::<_, anyhow::Error>(())
    })
    .await
    .context("UDP session smoke timed out")?
}

pub(super) async fn smoke(quiche_h3: bool) -> Result<()> {
    run(short_run(quiche_h3), Purpose::Smoke).await
}

pub(super) async fn bench(options: Bench) -> Result<()> {
    run(options, Purpose::Benchmark).await
}

pub(super) async fn practice() -> Result<(), &'static str> {
    run(short_run(false), Purpose::Check)
        .await
        .map_err(|_| "loopback_h2")?;
    if cfg!(feature = "experimental-h3") {
        run(short_run(true), Purpose::Check)
            .await
            .map_err(|_| "loopback_h3")?;
        run(short_run(false), Purpose::CheckAuto)
            .await
            .map_err(|_| "loopback_auto")?;
    }
    Ok(())
}

enum Purpose {
    Benchmark,
    Smoke,
    Check,
    CheckAuto,
}

fn short_run(quiche_h3: bool) -> Bench {
    Bench {
        bytes: 4096,
        concurrency: 1,
        rounds: 1,
        pause_ms: None,
        mode: "auto".into(),
        client_shaping: false,
        server_shaping: false,
        quiche_h3,
    }
}

async fn run(options: Bench, purpose: Purpose) -> Result<()> {
    let smoke = !matches!(purpose, Purpose::Benchmark);
    let automatic = matches!(purpose, Purpose::CheckAuto);
    let verbose = matches!(purpose, Purpose::Smoke | Purpose::Benchmark);
    let Bench {
        bytes,
        concurrency,
        rounds,
        pause_ms,
        mode,
        client_shaping,
        server_shaping,
        quiche_h3,
    } = options;
    let mode = parse_mode(&mode)?;
    ensure!(bytes > 0, "payload size must be positive");
    ensure!(
        (1..=128).contains(&concurrency),
        "concurrency must be between 1 and 128"
    );
    ensure!(
        rounds > 0 && rounds <= 16_384 / concurrency,
        "choose 1 to 16384 total flows per path (local credential budget)"
    );
    ensure!(
        !quiche_h3 || cfg!(feature = "experimental-h3"),
        "--quiche-h3 requires a build with --features experimental-h3"
    );
    if verbose {
        init_tracing("warn", false, false, false);
    }
    let echo_addr = start_echo_server().await?;
    let tmp = tempfile::tempdir()?;
    let cert_path = tmp.path().join("cert.pem");
    let key_path = tmp.path().join("key.pem");
    let certified = rcgen::generate_simple_self_signed(vec!["localhost".into()])?;
    fs::write(&cert_path, certified.cert.pem())?;
    write_private_file(&key_path, certified.signing_key.serialize_pem())?;
    let public_dir = tmp.path().join("public");
    fs::create_dir(&public_dir)?;
    fs::write(
        public_dir.join("index.html"),
        "<html><body>Maverick</body></html>",
    )?;

    let secret = SecretString::generate();
    let mut server_advanced = ServerAdvancedConfig {
        quiche_h3,
        dual_h2_h3: automatic,
        ..ServerAdvancedConfig::default()
    };
    server_advanced.egress.allow_loopback = true;
    if server_shaping {
        server_advanced.shaping = ShapingConfig {
            enabled: true,
            ..ShapingConfig::default()
        };
    }
    let server = start_server(ServerConfig {
        version: 1,
        listen: "127.0.0.1:0".parse()?,
        tls: TlsConfig {
            cert_path: cert_path.clone(),
            key_path,
        },
        maverick: MaverickServerConfig {
            tunnel_path: "/assets/upload".into(),
            mode_default: mode,
            replay_window_secs: 120,
            replay_cache_entries_per_credential: 16_384,
            replay_cache_max_credentials_per_shard: 1_024,
            max_concurrent_flows_per_user: 128,
        },
        users: vec![UserConfig {
            id: "u_bench".into(),
            name: Some("bench".into()),
            secret: secret.clone(),
            enabled: true,
            rate_limit: None,
            max_concurrent_flows: None,
            rotation: None,
        }],
        fallback: FallbackConfig::Static {
            static_dir: public_dir,
            index: "index.html".into(),
        },
        auth: Default::default(),
        dns: None,
        metrics: None,
        log: LogConfig::default(),
        advanced: server_advanced,
    })
    .await?;
    let mut client_advanced = ClientAdvancedConfig {
        quiche_h3,
        auto_h3: automatic,
        ..ClientAdvancedConfig::default()
    };
    if client_shaping {
        client_advanced.shaping = ShapingConfig {
            enabled: true,
            ..ShapingConfig::default()
        };
    }
    let client_config = |credential: SecretString, advanced: ClientAdvancedConfig| ClientConfig {
        version: 1,
        mode,
        local: LocalConfig {
            socks5: Socks5Config {
                listen: "127.0.0.1:0".parse().expect("valid loopback address"),
            },
            dns: None,
            http_connect: None,
        },
        server: ClientServerConfig {
            address: server.local_addr.to_string(),
            server_name: "localhost".into(),
            tunnel_path: "/assets/upload".into(),
            credential_id: "u_bench".into(),
            secret: credential,
            ca_cert: Some(cert_path.clone()),
            cert_pin: None,
        },
        auth: Default::default(),
        log: LogConfig::default(),
        advanced,
    };

    if smoke {
        let wrong_client = start_client(client_config(
            SecretString::generate(),
            client_advanced.clone(),
        ))
        .await?;
        let (_, status) = timeout(
            Duration::from_secs(15),
            socks_open(wrong_client.local_addr, echo_addr),
        )
        .await
        .context("wrong-credential check timed out")??;
        wrong_client.shutdown().await?;
        ensure!(
            status != 0 && server.rejected_client_hellos() > 0,
            "missing server authentication rejection or SOCKS failure"
        );
    }
    let tls_fingerprint = client_advanced.stealth.tls_fingerprint;
    let config = client_config(secret, client_advanced);
    let client = start_client(config.clone()).await?;
    if verbose {
        println!("carrier: {}", if quiche_h3 { "h3" } else { "h2" });
        if !quiche_h3 {
            println!("tls_fingerprint: {}", tls_fingerprint_name(tls_fingerprint));
        }
    }
    if smoke {
        timeout(
            Duration::from_secs(15),
            measure_flow(Some(client.local_addr), echo_addr, bytes),
        )
        .await
        .context("correct-credential check timed out")??;
        if verbose {
            println!("wrong_credential_rejected: PASS");
            println!("correct_credential_roundtrip: PASS");
        }
        check_udp_session(config).await?;
        if verbose {
            println!("udp_session_roundtrip: PASS");
        }
    } else {
        // A proxied flow consumes two local TCP connections in addition to
        // its direct control. Large consecutive runs exhausted local ports.
        let pause = pause_ms.unwrap_or(if rounds * concurrency > 1024 {
            25 * concurrency as u64
        } else {
            0
        });
        println!("payload_bytes: {bytes}");
        println!("concurrency: {concurrency}");
        println!("rounds: {rounds}");
        println!("pause_ms: {pause}");
        println!("mode: {}", mode_name(mode));
        println!("client_shaping: {client_shaping}");
        println!("server_shaping: {server_shaping}");
        let mut direct = Measurements::default();
        let mut proxy = Measurements::default();
        for round in 0..rounds {
            if round > 0 && pause > 0 {
                tokio::time::sleep(Duration::from_millis(pause)).await;
            }
            for via_proxy in [round % 2 != 0, round % 2 == 0] {
                let results = if via_proxy { &mut proxy } else { &mut direct };
                results
                    .batch(
                        via_proxy.then_some(client.local_addr),
                        echo_addr,
                        bytes,
                        concurrency,
                    )
                    .await?;
            }
            if direct.failed + proxy.failed != 0 {
                break;
            }
        }
        direct.report("direct", bytes);
        proxy.report("socks", bytes);
        if let Some(failure) = client.connection_snapshot().last_tcp_failure {
            println!("last_proxy_open_failure: {}", failure.as_str());
        }
        ensure!(
            direct.failed + proxy.failed == 0,
            "benchmark stopped after a failed round. For local port pressure, increase --pause-ms"
        );
    }
    client.shutdown().await?;
    server.shutdown().await?;
    Ok(())
}

async fn socks_open(proxy: SocketAddr, target: SocketAddr) -> Result<(TcpStream, u8)> {
    let mut stream = TcpStream::connect(proxy).await?;
    stream.write_all(&[5, 1, 0]).await?;
    let mut greeting = [0; 2];
    stream.read_exact(&mut greeting).await?;
    ensure!(greeting == [5, 0], "SOCKS method rejected");
    let mut request = vec![5, 1, 0, 1, 127, 0, 0, 1];
    request.extend_from_slice(&target.port().to_be_bytes());
    stream.write_all(&request).await?;
    let mut reply = [0; 10];
    stream.read_exact(&mut reply).await?;
    ensure!(
        reply[0] == 5 && reply[2..4] == [0, 1],
        "invalid SOCKS reply"
    );
    Ok((stream, reply[1]))
}

#[derive(Clone, Copy)]
struct Sample {
    connect: Duration,
    first_byte: Duration,
    transfer: Duration,
    total: Duration,
}

// Same clock boundaries and verified echo workload on the two paths. Keep
// memory proportional to the number of flows, independent of payload length.
async fn measure_flow(
    proxy: Option<SocketAddr>,
    target: SocketAddr,
    bytes: usize,
) -> Result<Sample> {
    const BLOCK: usize = 16 * 1024;
    let payload: Vec<_> = (0..BLOCK).map(|n| (n % 251) as u8).collect();
    let mut echoed = vec![0; BLOCK];
    let start = Instant::now();
    let mut stream = if let Some(addr) = proxy {
        let (stream, status) = socks_open(addr, target).await?;
        ensure!(status == 0, "SOCKS connect failed");
        stream
    } else {
        TcpStream::connect(target).await?
    };
    let connected = Instant::now();
    let (mut read, mut write) = stream.split();
    let upload = async {
        for offset in (0..bytes).step_by(BLOCK) {
            write
                .write_all(&payload[..(bytes - offset).min(BLOCK)])
                .await?;
        }
        Ok::<_, anyhow::Error>(())
    };
    let download = async {
        read.read_exact(&mut echoed[..1]).await?;
        let first_byte = start.elapsed();
        for offset in (0..bytes).step_by(BLOCK) {
            let n = (bytes - offset).min(BLOCK);
            read.read_exact(&mut echoed[usize::from(offset == 0)..n])
                .await?;
            ensure!(echoed[..n] == payload[..n], "echo mismatch");
        }
        Ok::<_, anyhow::Error>(first_byte)
    };
    let (_, first_byte) = tokio::try_join!(upload, download)?;
    let done = Instant::now();
    Ok(Sample {
        connect: connected - start,
        first_byte,
        transfer: done - connected,
        total: done - start,
    })
}

#[derive(Default)]
struct Measurements {
    samples: Vec<Sample>,
    failed: usize,
    failures: std::collections::BTreeMap<&'static str, usize>,
    elapsed: Duration,
}

impl Measurements {
    async fn batch(
        &mut self,
        proxy: Option<SocketAddr>,
        target: SocketAddr,
        bytes: usize,
        count: usize,
    ) -> Result<()> {
        let barrier = Arc::new(tokio::sync::Barrier::new(count + 1));
        let mut tasks = tokio::task::JoinSet::new();
        for _ in 0..count {
            let ready = Arc::clone(&barrier);
            tasks.spawn(async move {
                ready.wait().await;
                measure_flow(proxy, target, bytes).await
            });
        }
        let start = Instant::now();
        barrier.wait().await;
        while let Some(result) = tasks.join_next().await {
            match result? {
                Ok(sample) => self.samples.push(sample),
                Err(err) => {
                    self.failed += 1;
                    let kind = match err.downcast_ref::<std::io::Error>().map(|e| e.kind()) {
                        Some(
                            std::io::ErrorKind::AddrNotAvailable | std::io::ErrorKind::AddrInUse,
                        ) => "local_address_unavailable",
                        Some(_) => "io",
                        None => "negotiation_or_echo",
                    };
                    *self.failures.entry(kind).or_default() += 1;
                }
            }
        }
        self.elapsed += start.elapsed();
        Ok(())
    }

    fn report(&self, path: &str, bytes: usize) {
        let count = self.samples.len();
        println!("{path}_successful_flows: {count}");
        println!("{path}_failed_flows: {}", self.failed);
        for (kind, n) in &self.failures {
            println!("{path}_failed_{kind}: {n}");
        }
        if count == 0 {
            return;
        }
        // Count the echoed payload once. This includes setup and teardown
        // scheduling across concurrent flows, not the sum of their latencies.
        let mib = bytes as f64 * count as f64 / (1024.0 * 1024.0);
        println!("{path}_echo_mib_s: {:.3}", mib / self.elapsed.as_secs_f64());
        let distribution = |name: &str, metric: fn(&Sample) -> Duration| {
            let mut ms: Vec<_> = self
                .samples
                .iter()
                .map(|s| metric(s).as_secs_f64() * 1000.0)
                .collect();
            ms.sort_by(f64::total_cmp);
            let [mean, p50, p95, p99] = summarize(&ms);
            println!("{path}_{name}_ms: mean={mean:.3} p50={p50:.3} p95={p95:.3} p99={p99:.3}");
        };
        distribution("connect", |s| s.connect);
        distribution("first_byte", |s| s.first_byte);
        distribution("transfer", |s| s.transfer);
        distribution("total", |s| s.total);
    }
}

fn summarize(sorted: &[f64]) -> [f64; 4] {
    let percentile = |p: usize| sorted[(sorted.len() * p).div_ceil(100) - 1];
    [
        sorted.iter().sum::<f64>() / sorted.len() as f64,
        percentile(50),
        percentile(95),
        percentile(99),
    ]
}

async fn start_echo_server() -> Result<SocketAddr> {
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let addr = listener.local_addr()?;
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            tokio::spawn(async move {
                let mut buf = [0u8; 16 * 1024];
                loop {
                    match stream.read(&mut buf).await {
                        Ok(0) | Err(_) => break,
                        Ok(n) => {
                            if stream.write_all(&buf[..n]).await.is_err() {
                                break;
                            }
                        }
                    }
                }
            });
        }
    });
    Ok(addr)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Cli, Commands};
    use clap::Parser;

    #[test]
    fn flow_durations_are_independent_of_batch_wall_time() {
        assert_eq!(summarize(&[100.0; 100]), [100.0; 4]);
        let ms: Vec<_> = (1..=100).map(f64::from).collect();
        assert_eq!(summarize(&ms), [50.5, 50., 95., 99.]);
        assert_eq!(summarize(&[1.0]), [1.; 4]);
    }

    #[test]
    fn bench_local_parses_shaping_scenario_flags() {
        let cli = Cli::try_parse_from([
            "maverick",
            "bench-local",
            "--bytes",
            "256",
            "--concurrency",
            "2",
            "--mode",
            "private",
            "--client-shaping",
            "--server-shaping",
        ])
        .unwrap();
        match cli.command {
            Commands::BenchLocal(Bench {
                bytes,
                concurrency,
                mode,
                client_shaping,
                server_shaping,
                ..
            }) => {
                assert_eq!(bytes, 256);
                assert_eq!(concurrency, 2);
                assert_eq!(mode, "private");
                assert!(client_shaping);
                assert!(server_shaping);
            }
            _ => panic!("expected bench-local command"),
        }
    }
}
