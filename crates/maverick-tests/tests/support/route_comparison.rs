//! One manual workload for direct, TLS and Maverick paths. All targets and
//! TLS identities are created inside this test. No machine settings change.
use super::*;
use std::net::SocketAddr;
use std::time::Instant;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::TcpStream;
use tokio_rustls::{TlsAcceptor, TlsConnector};

const MIB: usize = 1024 * 1024;
const CHUNK: usize = 64 * 1024;

#[derive(Clone)]
enum Path {
    Direct,
    // Fixed loopback destination, fresh TLS 1.3 connection, no user auth.
    Tls(TlsConnector, TlsAcceptor),
    Socks(SocketAddr),
}

fn tls_control() -> Result<Path> {
    let identity = rcgen::generate_simple_self_signed(vec!["localhost".into()])?;
    let cert = identity.cert.der().clone();
    let key = PrivatePkcs8KeyDer::from(identity.signing_key.serialize_der());
    let versions = &[&rustls::version::TLS13];
    let server = rustls::ServerConfig::builder_with_protocol_versions(versions)
        .with_no_client_auth()
        .with_single_cert(vec![cert.clone()], key.into())?;
    let mut roots = rustls::RootCertStore::empty();
    roots.add(cert)?;
    let mut client = rustls::ClientConfig::builder_with_protocol_versions(versions)
        .with_root_certificates(roots)
        .with_no_client_auth();
    client.resumption = rustls::client::Resumption::disabled();
    Ok(Path::Tls(Arc::new(client).into(), Arc::new(server).into()))
}

async fn receive(
    mut socket: impl AsyncRead + AsyncWrite + Unpin,
    start: Instant,
    bytes: usize,
) -> Result<(f64, f64)> {
    let connected_ms = start.elapsed().as_secs_f64() * 1000.;
    socket.write_u8(1).await?;
    ensure!(socket.read_u8().await? == 0x5a);
    let first_ms = start.elapsed().as_secs_f64() * 1000.;
    let mut received = 1;
    let mut buffer = vec![0; CHUNK];
    loop {
        let n = socket.read(&mut buffer).await?;
        if n == 0 {
            break;
        }
        ensure!(buffer[..n].iter().all(|&b| b == 0x5a), "content mismatch");
        received += n;
    }
    ensure!(received == bytes, "length mismatch");
    socket.shutdown().await?;
    Ok((connected_ms, first_ms))
}

async fn download(route: Path, bytes: usize, paced: bool) -> Result<(f64, f64)> {
    let target = TcpListener::bind("127.0.0.1:0").await?;
    let address = target.local_addr()?;
    let source = async {
        let (mut socket, _) = target.accept().await?;
        ensure!(socket.read_u8().await? == 1, "missing start signal");
        let block = vec![0x5a; CHUNK];
        let start = tokio::time::Instant::now();
        for offset in (0..bytes).step_by(CHUNK) {
            let end = bytes.min(offset + CHUNK);
            if paced {
                let interval = Duration::from_secs_f64(end as f64 * 8. / 100_000_000.);
                tokio::time::sleep_until(start + interval).await;
            }
            socket.write_all(&block[..end - offset]).await?;
        }
        socket.shutdown().await?;
        Ok::<_, anyhow::Error>(())
    };
    let tunnel = if matches!(route, Path::Tls(..)) {
        Some(TcpListener::bind("127.0.0.1:0").await?)
    } else {
        None
    };
    let start = Instant::now();
    let request = async {
        match route {
            Path::Direct => receive(TcpStream::connect(address).await?, start, bytes).await,
            Path::Socks(proxy) => receive(socks_connect(proxy, address).await?, start, bytes).await,
            Path::Tls(client, server) => {
                let tunnel = tunnel.context("missing TLS control")?;
                let local = tunnel.local_addr()?;
                let relay = async {
                    let (tcp, _) = tunnel.accept().await?;
                    let mut tls = server.accept(tcp).await?;
                    let mut up = TcpStream::connect(address).await?;
                    tls.write_u8(1).await?;
                    tls.flush().await?;
                    tokio::io::copy_bidirectional(&mut tls, &mut up).await?;
                    Ok::<_, anyhow::Error>(())
                };
                let consumer = async {
                    let name = rustls::pki_types::ServerName::try_from("localhost")?;
                    let mut tls = client
                        .connect(name, TcpStream::connect(local).await?)
                        .await?;
                    ensure!(tls.read_u8().await? == 1);
                    receive(tls, start, bytes).await
                };
                Ok(tokio::try_join!(relay, consumer)?.1)
            }
        }
    };
    let ((), measurements) = tokio::try_join!(source, request)?;
    Ok(measurements)
}

fn rank(data: &mut [f64], percent: usize) -> f64 {
    data.sort_by(f64::total_cmp);
    data[(data.len() * percent).div_ceil(100) - 1]
}

async fn measure(name: &str, route: Path) -> Result<()> {
    let (cold, _) = download(route.clone(), 4096, false).await?;
    let mut connects = Vec::new();
    let mut first = Vec::new();
    for _ in 0..50 {
        let (setup, response) = download(route.clone(), 4096, false).await?;
        connects.push(setup);
        first.push(response);
    }
    let mut row = serde_json::json!({
        "path": name, "first_open_ms": cold,
        "open_p50_ms": rank(&mut connects, 50), "open_p95_ms": rank(&mut connects, 95),
        "reply_p50_ms": rank(&mut first, 50), "reply_p95_ms": rank(&mut first, 95)
    });
    for (label, flows, paced) in [
        ("one_mbit_s", 1, false),
        ("four_mbit_s", 4, false),
        ("paced_mbit_s", 1, true),
    ] {
        let mut trials = Vec::new();
        for _ in 0..5 {
            let mut tasks = JoinSet::new();
            let started = Instant::now();
            for _ in 0..flows {
                tasks.spawn(download(route.clone(), 8 * MIB / flows, paced));
            }
            while let Some(result) = tasks.join_next().await {
                result??;
            }
            trials.push((8 * MIB * 8) as f64 / 1e6 / started.elapsed().as_secs_f64());
        }
        row[label] = rank(&mut trials, 50).into();
    }
    println!("route_comparison {row}");
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "manual release-mode route comparison, no timing thresholds"]
async fn same_workload_across_routes() -> Result<()> {
    ensure!(!cfg!(debug_assertions), "use --release");
    timeout(Duration::from_secs(240), async {
        measure("direct", Path::Direct).await?;
        measure("tls13", tls_control()?).await?;
        for h3 in [false, true] {
            let origin = MaverickHarness::start_with_options(HarnessOptions {
                quiche_h3: h3,
                auth_channel_binding_require: true,
                auth_v2_epoch: Some(7),
                ..Default::default()
            })
            .await?;
            measure(
                if h3 { "h3" } else { "h2" },
                Path::Socks(origin.client.local_addr),
            )
            .await?;
            if h3 {
                let mut config = origin.client_config();
                config.advanced.quiche_h3 = false;
                config.advanced.auto_h3 = true;
                let auto = maverick_client::start_client(config).await?;
                measure("auto", Path::Socks(auto.local_addr)).await?;
                let counts = auto.connection_snapshot();
                ensure!(counts.tcp_h3 > 0 && counts.tcp_h2 == 0 && counts.tcp_open_failures == 0);
                auto.shutdown().await?;
            }
            origin.shutdown().await?;
        }
        let origin = harness(true).await?;
        let relay = Relay::with_capture(origin.client_config(), false).await?;
        let client = maverick_client::start_client(relay.config.clone()).await?;
        measure("protected_h2", Path::Socks(client.local_addr)).await?;
        client.shutdown().await?;
        drop(relay);
        origin.shutdown().await
    })
    .await
    .context("route comparison timed out")?
}
