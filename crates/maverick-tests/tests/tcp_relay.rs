use std::net::SocketAddr;
use std::sync::Arc;

use anyhow::{Context, Result};
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use bytes::{Bytes, BytesMut};
use futures_util::{SinkExt, StreamExt};
use http::{HeaderMap, Method, Request, StatusCode};
use maverick_client::{
    connection_manager::H2ConnectionPoolSnapshot, transport, udp::UdpAssociation,
};
use maverick_core::auth::{ClientHello, ClientHelloV2};
use maverick_core::config::TlsFingerprintMode;
use maverick_core::config::{
    AuthV2Config, ClientAuthConfig, ClientConfig, ClientCredentialRotationConfig,
    ClientNextCredentialConfig, FallbackConfig, PreviousCredentialConfig, ShapingConfig,
};
use maverick_core::frame::{Frame, FrameType, OpenUdpPayload};
use maverick_core::grpc::{decode_grpc_frame_from, encode_grpc_frame};
use maverick_core::{Mode, SecretString};
use rustls::pki_types::{pem::PemObject, CertificateDer, ServerName};
use rustls::RootCertStore;
use time::format_description::well_known::Rfc3339;
use time::{Duration as TimeDuration, OffsetDateTime};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream, UdpSocket};
use tokio::sync::{oneshot, watch, Notify};
use tokio::time::{timeout, Duration, Instant};
use tokio_rustls::TlsConnector;
use tokio_tungstenite::{client_async, tungstenite::Message};

mod support;

use support::{
    socks_connect, start_echo_server, start_fake_dns_server, start_hold_open_server,
    start_stalling_tcp_server, start_udp_echo_server, tunnel_attempt_body, tunnel_attempt_body_at,
    HarnessOptions, MaverickHarness,
};

async fn fetch_metrics(metrics_addr: SocketAddr) -> Result<String> {
    let mut stream = TcpStream::connect(metrics_addr).await?;
    stream
        .write_all(b"GET /metrics HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
        .await?;
    let mut response = Vec::new();
    stream.read_to_end(&mut response).await?;
    Ok(String::from_utf8(response)?)
}

fn metric_value(response: &str, name: &str) -> Result<u64> {
    let needle = format!("\"{name}\":");
    let start = response.find(&needle).context("missing metric")? + needle.len();
    let digits: String = response[start..]
        .chars()
        .take_while(|ch| ch.is_ascii_digit())
        .collect();
    Ok(digits.parse()?)
}

async fn wait_for_metric(metrics_addr: SocketAddr, name: &str, minimum: u64) -> Result<String> {
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        let response = fetch_metrics(metrics_addr).await?;
        if metric_value(&response, name)? >= minimum {
            return Ok(response);
        }
        if Instant::now() >= deadline {
            anyhow::bail!("metric {name} did not reach {minimum}");
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

async fn wait_for_metric_value(
    metrics_addr: SocketAddr,
    name: &str,
    expected: u64,
) -> Result<String> {
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        let response = fetch_metrics(metrics_addr).await?;
        if metric_value(&response, name)? == expected {
            return Ok(response);
        }
        if Instant::now() >= deadline {
            anyhow::bail!("metric {name} did not reach {expected}");
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

async fn collect_h2_response(body: &mut h2::RecvStream) -> Result<(BytesMut, HeaderMap)> {
    let mut response_bytes = BytesMut::new();
    while let Some(chunk) = body.data().await {
        let chunk = chunk?;
        body.flow_control().release_capacity(chunk.len())?;
        response_bytes.extend_from_slice(&chunk);
    }
    let trailers = body
        .trailers()
        .await?
        .context("complete gRPC response did not contain trailers")?;
    Ok((response_bytes, trailers))
}

fn assert_grpc_status_ok(trailers: &HeaderMap) {
    assert_eq!(
        trailers
            .get("grpc-status")
            .and_then(|value| value.to_str().ok()),
        Some("0")
    );
}

async fn wait_for_pool_snapshot(
    client: &maverick_client::ClientHandle,
    predicate: impl Fn(H2ConnectionPoolSnapshot) -> bool,
) -> Result<H2ConnectionPoolSnapshot> {
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        let snapshot = client.h2_connection_pool_snapshot();
        if predicate(snapshot) {
            return Ok(snapshot);
        }
        if Instant::now() >= deadline {
            anyhow::bail!("H2 connection pool did not reach expected state: {snapshot:?}");
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

fn assert_fallback_body(body: &[u8]) {
    let text = String::from_utf8_lossy(body);
    assert!(
        text.contains("Maverick")
            || text.contains("Not Found")
            || text.contains("captured fallback"),
        "unexpected fallback body: {text:?}"
    );
}

#[derive(Debug, Eq, PartialEq)]
struct FallbackShape {
    status: StatusCode,
    content_type: Option<String>,
    body: Bytes,
}

async fn h2_request_shape(
    config: &ClientConfig,
    method: Method,
    uri: &str,
    hello: Option<Vec<u8>>,
) -> Result<FallbackShape> {
    match transport::connect(config).await? {
        transport::TunnelRequestSender::H2(mut h2) => {
            let mut request = Request::builder().method(method).uri(uri);
            if hello.is_some() {
                request = request
                    .header("content-type", "application/grpc")
                    .header("te", "trailers");
            }
            let end_stream = hello.is_none();
            let (response_fut, mut send_stream) =
                h2.sender.send_request(request.body(())?, end_stream)?;
            if let Some(hello) = hello {
                let frame = Frame::new(FrameType::ClientHello, 0, 0, hello);
                send_stream.send_data(encode_grpc_frame(frame, 65_536)?, true)?;
            }
            let mut response = response_fut.await?;
            let status = response.status();
            let content_type = response
                .headers()
                .get("content-type")
                .and_then(|value| value.to_str().ok())
                .map(str::to_owned);
            let mut body = BytesMut::new();
            while let Some(chunk) = response.body_mut().data().await {
                body.extend_from_slice(&chunk?);
            }
            Ok(FallbackShape {
                status,
                content_type,
                body: body.freeze(),
            })
        }
        _ => {
            anyhow::bail!("h2_request_shape requires the H2 carrier")
        }
    }
}

async fn start_capture_fallback() -> Result<(SocketAddr, oneshot::Receiver<(String, usize, usize)>)>
{
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let addr = listener.local_addr()?;
    let (request_line_tx, request_line_rx) = oneshot::channel();
    tokio::spawn(async move {
        if let Ok((mut stream, _)) = listener.accept().await {
            let mut request = Vec::new();
            let mut buf = [0u8; 1024];
            let header_end = loop {
                match stream.read(&mut buf).await {
                    Ok(0) | Err(_) => return,
                    Ok(n) => {
                        request.extend_from_slice(&buf[..n]);
                        if let Some(position) =
                            request.windows(4).position(|window| window == b"\r\n\r\n")
                        {
                            break position + 4;
                        }
                    }
                }
            };
            let headers = String::from_utf8_lossy(&request[..header_end]).into_owned();
            let content_length = headers
                .lines()
                .find_map(|line| {
                    line.split_once(':').and_then(|(name, value)| {
                        name.eq_ignore_ascii_case("content-length")
                            .then(|| value.trim().parse::<usize>().ok())
                            .flatten()
                    })
                })
                .unwrap_or(0);
            while request.len() < header_end + content_length {
                match stream.read(&mut buf).await {
                    Ok(0) | Err(_) => return,
                    Ok(n) => request.extend_from_slice(&buf[..n]),
                }
            }
            let request_line = headers.lines().next().unwrap_or_default().to_owned();
            let _ =
                request_line_tx.send((request_line, request.len() - header_end, content_length));
            let body = b"captured fallback";
            let response = format!(
                "HTTP/1.1 200 OK\r\ncontent-length: {}\r\ncontent-type: text/plain; charset=utf-8\r\nconnection: close\r\n\r\n",
                body.len()
            );
            let _ = stream.write_all(response.as_bytes()).await;
            let _ = stream.write_all(body).await;
        }
    });
    Ok((addr, request_line_rx))
}

async fn start_repeating_fallback(body: &'static [u8]) -> Result<SocketAddr> {
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let addr = listener.local_addr()?;
    tokio::spawn(async move {
        loop {
            let Ok((mut stream, _)) = listener.accept().await else {
                break;
            };
            tokio::spawn(async move {
                let mut request = Vec::new();
                let mut buf = [0u8; 1024];
                loop {
                    match stream.read(&mut buf).await {
                        Ok(0) | Err(_) => break,
                        Ok(n) => {
                            request.extend_from_slice(&buf[..n]);
                            if request.windows(4).any(|window| window == b"\r\n\r\n") {
                                break;
                            }
                        }
                    }
                }
                let response = format!(
                    "HTTP/1.1 200 OK\r\ncontent-length: {}\r\ncontent-type: text/plain; charset=utf-8\r\nconnection: close\r\n\r\n",
                    body.len()
                );
                let _ = stream.write_all(response.as_bytes()).await;
                let _ = stream.write_all(body).await;
            });
        }
    });
    Ok(addr)
}

async fn start_blocking_fallback(
    body: &'static [u8],
) -> Result<(SocketAddr, oneshot::Receiver<()>, oneshot::Sender<()>)> {
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let addr = listener.local_addr()?;
    let (entered_tx, entered_rx) = oneshot::channel();
    let (release_tx, release_rx) = oneshot::channel();
    tokio::spawn(async move {
        if let Ok((mut stream, _)) = listener.accept().await {
            let mut request = Vec::new();
            let mut buf = [0u8; 1024];
            loop {
                match stream.read(&mut buf).await {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        request.extend_from_slice(&buf[..n]);
                        if request.windows(4).any(|window| window == b"\r\n\r\n") {
                            break;
                        }
                    }
                }
            }
            let _ = entered_tx.send(());
            let _ = release_rx.await;
            let response = format!(
                "HTTP/1.1 200 OK\r\ncontent-length: {}\r\ncontent-type: text/plain; charset=utf-8\r\nconnection: close\r\n\r\n",
                body.len()
            );
            let _ = stream.write_all(response.as_bytes()).await;
            let _ = stream.write_all(body).await;
        }
    });
    Ok((addr, entered_rx, release_tx))
}

async fn start_slow_stream_server(chunks: usize, interval: Duration) -> Result<SocketAddr> {
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let addr = listener.local_addr()?;
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            tokio::spawn(async move {
                let mut first_byte = [0u8; 1];
                if stream.read_exact(&mut first_byte).await.is_err() {
                    return;
                }
                for _ in 0..chunks {
                    tokio::time::sleep(interval).await;
                    if stream.write_all(b"x").await.is_err() {
                        break;
                    }
                }
                tokio::time::sleep(interval).await;
            });
        }
    });
    Ok(addr)
}

#[tokio::test]
async fn tcp_relay_roundtrip() -> Result<()> {
    let fixture = MaverickHarness::start().await?;
    let echo_addr = start_echo_server().await?;
    let mut socks = TcpStream::connect(fixture.client.local_addr).await?;

    socks.write_all(&[0x05, 1, 0x00]).await?;
    let mut method_reply = [0u8; 2];
    socks.read_exact(&mut method_reply).await?;
    assert_eq!(method_reply, [0x05, 0x00]);

    let mut connect = vec![0x05, 0x01, 0x00, 0x01, 127, 0, 0, 1];
    connect.extend_from_slice(&echo_addr.port().to_be_bytes());
    socks.write_all(&connect).await?;
    let mut connect_reply = [0u8; 10];
    socks.read_exact(&mut connect_reply).await?;
    assert_eq!(connect_reply[1], 0x00);

    socks.write_all(b"maverick-echo").await?;
    let mut echoed = [0u8; 13];
    socks.read_exact(&mut echoed).await?;
    assert_eq!(&echoed, b"maverick-echo");

    fixture.shutdown().await?;
    Ok(())
}

#[tokio::test]
async fn socks_rejections_end_at_the_failing_stage_and_release_the_slot() -> Result<()> {
    let fixture = MaverickHarness::start_with_options(HarnessOptions {
        client_max_concurrent_flows: Some(1),
        metrics: true,
        ..HarnessOptions::default()
    })
    .await?;
    let metrics = fixture.server.metrics_addr.context("missing metrics")?;
    let addr = fixture.client.local_addr;
    timeout(Duration::from_secs(5), async {
        for (packet, code) in [
            (&[4, 1][..], 0xff),                     // Wrong greeting version.
            (&[5, 1, 0, 4, 1, 0, 1], 0x01),          // Wrong command version.
            (&[5, 1, 2][..], 0xff),                  // No acceptable method.
            (&[5, 1, 0, 5, 2, 0, 1], 0x07),          // BIND is unsupported.
            (&[5, 1, 0, 5, 1, 1, 1], 0x01),          // Nonzero reserved byte.
            (&[5, 1, 0, 5, 1, 0, 9], 0x08),          // Unknown address type.
            (&[5, 1, 0, 5, 1, 0, 3, 0], 0x04),       // Empty domain.
            (&[5, 1, 0, 5, 1, 0, 3, 1, 0xff], 0x04), // Invalid UTF-8.
        ] {
            let mut stream = TcpStream::connect(addr).await?;
            stream.write_all(packet).await?;
            let mut reply = Vec::new();
            stream.read_to_end(&mut reply).await?;
            if code == 0xff {
                assert_eq!(reply, [5, 0xff]);
            } else {
                assert_eq!(reply, [5, 0, 5, code, 0, 1, 0, 0, 0, 0, 0, 0]);
            }
        }
        let snapshot = fixture.client.connection_snapshot();
        assert_eq!(snapshot.local.socks_invalid, 8);
        assert_eq!(snapshot.tcp_requests, 0);
        assert_eq!(
            metric_value(&fetch_metrics(metrics).await?, "authenticated_sessions")?,
            0
        );
        let mut stream = socks_connect(addr, start_echo_server().await?).await?;
        stream.write_all(b"ok").await?;
        let mut echo = [0; 2];
        stream.read_exact(&mut echo).await?;
        assert_eq!(&echo, b"ok");
        Ok::<_, anyhow::Error>(())
    })
    .await??;
    fixture.shutdown().await
}

async fn fixture_tls(
    fixture: &MaverickHarness,
    alpn: &[u8],
) -> Result<tokio_rustls::client::TlsStream<TcpStream>> {
    let config = fixture.client_config();
    let ca_path = config.server.ca_cert.as_ref().context("missing CA cert")?;
    let certs: Vec<CertificateDer<'static>> =
        CertificateDer::pem_file_iter(ca_path)?.collect::<std::result::Result<Vec<_>, _>>()?;
    let mut roots = RootCertStore::empty();
    let (added, _) = roots.add_parsable_certificates(certs);
    assert!(added > 0);
    let mut tls_config = rustls::ClientConfig::builder()
        .with_root_certificates(roots)
        .with_no_client_auth();
    tls_config.alpn_protocols = vec![alpn.to_vec()];
    let connector = TlsConnector::from(Arc::new(tls_config));
    let tcp = TcpStream::connect(fixture.server.local_addr).await?;
    let server_name = ServerName::try_from("localhost".to_owned())?;
    Ok(connector.connect(server_name, tcp).await?)
}

#[test]
fn h2_reset_cancels_resolution_and_releases_the_only_user_slot() -> Result<()> {
    on_private_resolver_runtime(cancel_pending_h2_open())
}

fn on_private_resolver_runtime(case: impl std::future::Future<Output = Result<()>>) -> Result<()> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .max_blocking_threads(1)
        .build()?
        .block_on(async { timeout(Duration::from_secs(8), case).await? })
}

// Keep the localhost lookup pending on this runtime only. Dropping
// release also unblocks the worker if the test fails or times out.
async fn hold_resolver() -> Result<(std::sync::mpsc::Sender<()>, tokio::task::JoinHandle<()>)> {
    let (release, released) = std::sync::mpsc::channel::<()>();
    let (entered, blocked) = oneshot::channel();
    let worker = tokio::task::spawn_blocking(move || {
        let _ = entered.send(());
        let _ = released.recv();
    });
    blocked.await?;
    Ok((release, worker))
}

async fn authenticated_h2_stream(
    sender: &mut h2::client::SendRequest<Bytes>,
    config: &ClientConfig,
) -> Result<(h2::SendStream<Bytes>, h2::RecvStream)> {
    let request = Request::post(config.server.tunnel_path.as_str())
        .header("content-type", "application/grpc")
        .header("te", "trailers")
        .body(())?;
    let hello = ClientHello::new(
        config.server.credential_id.clone(),
        &config.server.secret,
        &config.server.tunnel_path,
        config.mode,
        0,
    )?;
    std::future::poll_fn(|cx| sender.poll_ready(cx)).await?;
    let (response, mut tx) = sender.send_request(request, false)?;
    let hello = Frame::new(FrameType::ClientHello, 0, 0, hello.encode());
    tx.send_data(encode_grpc_frame(hello, 65_536)?, false)?;
    Ok((tx, response.await?.into_body()))
}

async fn cancel_pending_h2_open() -> Result<()> {
    use maverick_core::frame::{OpenTcpPayload, TargetAddr};

    let fixture = MaverickHarness::start_with_options(HarnessOptions {
        user_max_concurrent_flows: Some(1),
        metrics: true,
        ..HarnessOptions::default()
    })
    .await?;
    let metrics = fixture.server.metrics_addr.context("missing metrics")?;
    let config = fixture.client_config();
    let (mut sender, driver) = h2::client::handshake(fixture_tls(&fixture, b"h2").await?).await?;
    let driver = tokio::spawn(driver);
    let cancelled = TcpListener::bind("127.0.0.1:0").await?;
    let next = TcpListener::bind("127.0.0.1:0").await?;

    let (release, worker) = hold_resolver().await?;
    for (host, listener) in [
        (TargetAddr::Domain("localhost".into()), &cancelled),
        (TargetAddr::Ipv4(std::net::Ipv4Addr::LOCALHOST), &next),
    ] {
        let (mut tx, mut body) = authenticated_h2_stream(&mut sender, &config).await?;
        let encode = |frame| encode_grpc_frame(frame, 65_536);
        let pending = matches!(host, TargetAddr::Domain(_));
        let open = OpenTcpPayload::new(host, listener.local_addr()?.port());
        tx.send_data(
            encode(Frame::new(FrameType::OpenTcp, 0, 1, open.encode()?))?,
            false,
        )?;
        if pending {
            wait_for_metric_value(metrics, "active_flows", 1).await?;
            tx.send_reset(h2::Reason::CANCEL);
            let after = wait_for_metric_value(metrics, "active_flows", 0).await?;
            assert_eq!(metric_value(&after, "h2_stream_resets")?, 1);
            assert_eq!(
                metric_value(&after, "target_resolution_duration_ms_count")?,
                0
            );
            assert_eq!(metric_value(&after, "tcp_flows")?, 0);
            continue;
        }
        // A half-close during the next open on this connection must
        // preserve the response, even while the old resolver is blocked.
        tx.send_data(
            encode(Frame::new(FrameType::TcpFin, 0, 1, Bytes::new()))?,
            true,
        )?;
        let (mut target, _) = listener.accept().await?;
        assert_eq!(target.read(&mut [0]).await?, 0);
        target.write_all(b"ok").await?;
        target.shutdown().await?;
        let (mut frames, trailers) = collect_h2_response(&mut body).await?;
        assert_grpc_status_ok(&trailers);
        let mut received = Vec::new();
        let mut ended = false;
        while let Some(frame) = decode_grpc_frame_from(&mut frames, 65_536)? {
            assert!(!ended, "message after TCP FIN");
            if frame.frame_type == FrameType::TcpData {
                received.extend_from_slice(&frame.payload);
            }
            ended = frame.frame_type == FrameType::TcpFin;
        }
        assert!(ended && frames.is_empty());
        assert_eq!(received, b"ok");
    }
    release.send(())?;
    worker.await?;
    tokio::task::spawn_blocking(|| ()).await?;
    assert!(futures_util::poll!(Box::pin(cancelled.accept()).as_mut()).is_pending());
    let after = wait_for_metric_value(metrics, "active_flows", 0).await?;
    assert_eq!(
        metric_value(&after, "target_resolution_duration_ms_count")?,
        1
    );
    assert_eq!(metric_value(&after, "tcp_flows")?, 1);
    assert_eq!(metric_value(&after, "flow_limit_rejections")?, 0);
    drop(sender);
    driver.await??;
    fixture.shutdown().await
}

async fn wait_for_datagram_reset(metrics: SocketAddr) -> Result<()> {
    // Shorter than either fixture timeout (DNS 1s, UDP 10s). Record the
    // observed upper bound including the interval between metric reads.
    let started = Instant::now();
    let after = timeout(
        Duration::from_millis(800),
        wait_for_metric_value(metrics, "active_flows", 0),
    )
    .await
    .context("cancelled request still holds the only user slot")??;
    assert_eq!(metric_value(&after, "h2_stream_resets")?, 1);
    eprintln!("cancel to observed slot release: {:?}", started.elapsed());
    Ok(())
}

#[tokio::test]
async fn h2_reset_cancels_upstream_dns_after_request_fin() -> Result<()> {
    timeout(Duration::from_secs(5), cancel_h2_datagram(true)).await?
}

#[tokio::test]
async fn h2_reset_cancels_upstream_udp_after_request_fin() -> Result<()> {
    timeout(Duration::from_secs(5), cancel_h2_datagram(false)).await?
}

async fn cancel_h2_datagram(dns_first: bool) -> Result<()> {
    use maverick_core::frame::{TargetAddr, UdpPacketPayload};

    let dns = UdpSocket::bind("127.0.0.1:0").await?;
    let udp = UdpSocket::bind("127.0.0.1:0").await?;
    let fixture = MaverickHarness::start_with_options(HarnessOptions {
        dns_upstream: Some(dns.local_addr()?),
        user_max_concurrent_flows: Some(1),
        metrics: true,
        ..HarnessOptions::default()
    })
    .await?;
    let metrics = fixture.server.metrics_addr.context("missing metrics")?;
    let config = fixture.client_config();
    let (mut sender, driver) = h2::client::handshake(fixture_tls(&fixture, b"h2").await?).await?;
    let driver = tokio::spawn(driver);
    let port = udp.local_addr()?.port();
    let packet = |data: &'static [u8]| {
        let addr = TargetAddr::Ipv4(std::net::Ipv4Addr::LOCALHOST);
        UdpPacketPayload::new(addr, port, data).encode()
    };
    // Alternate upstreams so a late packet has a distinct source even if
    // the OS reuses the relay socket's ephemeral port.
    let mut late: Option<(&UdpSocket, SocketAddr)> = None;
    for is_dns in [dns_first, !dns_first] {
        let (upstream, request, reply) = if is_dns {
            (
                &dns,
                Frame::new(FrameType::DnsQuery, 0, 1, &b"request"[..]),
                Frame::new(FrameType::DnsResponse, 0, 1, &b"fresh"[..]),
            )
        } else {
            (
                &udp,
                Frame::new(FrameType::UdpPacket, 0, 1, packet(b"request")?),
                Frame::new(FrameType::UdpPacket, 0, 1, packet(b"fresh")?),
            )
        };
        let (mut tx, mut body) = authenticated_h2_stream(&mut sender, &config).await?;
        tx.send_data(encode_grpc_frame(request, 65_536)?, true)?;
        let mut buf = [0; 32];
        let (len, peer) = upstream.recv_from(&mut buf).await?;
        assert_eq!(&buf[..len], b"request");
        let active = fetch_metrics(metrics).await?;
        assert_eq!(metric_value(&active, "active_flows")?, 1);
        if let Some((old, origin)) = late {
            old.send_to(b"late", origin).await?;
            upstream.send_to(b"fresh", peer).await?;
            let (mut frames, trailers) = collect_h2_response(&mut body).await?;
            assert_grpc_status_ok(&trailers);
            let hello = decode_grpc_frame_from(&mut frames, 65_536)?.context("missing hello")?;
            assert_eq!(hello.frame_type, FrameType::ServerHello);
            assert_eq!(decode_grpc_frame_from(&mut frames, 65_536)?, Some(reply));
            assert!(frames.is_empty());
        } else {
            tx.send_reset(h2::Reason::CANCEL);
            wait_for_datagram_reset(metrics).await?;
            late = Some((upstream, peer));
        }
    }
    let after = wait_for_metric_value(metrics, "active_flows", 0).await?;
    assert_eq!(metric_value(&after, "flow_limit_rejections")?, 0);
    assert_eq!(metric_value(&after, "h2_stream_resets")?, 1);
    drop(sender);
    driver.await??;
    fixture.shutdown().await
}

#[tokio::test]
async fn h2_reset_cancels_rate_limited_dns_request() -> Result<()> {
    cancel_paced_datagram(FrameType::DnsQuery, false).await
}

#[tokio::test]
async fn h2_reset_cancels_rate_limited_dns_reply() -> Result<()> {
    cancel_paced_datagram(FrameType::DnsQuery, true).await
}

#[tokio::test]
async fn h2_reset_cancels_rate_limited_one_shot_udp_request() -> Result<()> {
    cancel_paced_datagram(FrameType::UdpPacket, false).await
}

#[tokio::test]
async fn h2_reset_cancels_rate_limited_one_shot_udp_reply() -> Result<()> {
    cancel_paced_datagram(FrameType::UdpPacket, true).await
}

#[tokio::test]
async fn h2_reset_cancels_rate_limited_legacy_udp_request() -> Result<()> {
    cancel_paced_datagram(FrameType::OpenUdp, false).await
}

#[tokio::test]
async fn h2_reset_cancels_rate_limited_legacy_udp_reply() -> Result<()> {
    cancel_paced_datagram(FrameType::OpenUdp, true).await
}

async fn cancel_paced_datagram(kind: FrameType, reply: bool) -> Result<()> {
    use maverick_core::frame::{TargetAddr, UdpPacketPayload};

    let upstream = UdpSocket::bind("127.0.0.1:0").await?;
    let address = upstream.local_addr()?;
    let fixture = MaverickHarness::start_with_options(HarnessOptions {
        dns_upstream: Some(address),
        user_max_concurrent_flows: Some(1),
        user_bytes_per_second: Some(1024),
        metrics: true,
        ..HarnessOptions::default()
    })
    .await?;
    let metrics = fixture.server.metrics_addr.context("missing metrics")?;
    let config = fixture.client_config();
    let (mut sender, driver) = h2::client::handshake(fixture_tls(&fixture, b"h2").await?).await?;
    let driver = tokio::spawn(driver);
    let legacy = kind == FrameType::OpenUdp;
    let datagram = |data: Bytes, response: bool| -> Result<Frame> {
        if kind == FrameType::DnsQuery {
            let tag = if response {
                FrameType::DnsResponse
            } else {
                FrameType::DnsQuery
            };
            return Ok(Frame::new(tag, 0, 1, data));
        }
        let target = TargetAddr::Ipv4(std::net::Ipv4Addr::LOCALHOST);
        let packet = UdpPacketPayload::new(target, address.port(), data);
        Ok(Frame::new(FrameType::UdpPacket, 0, 1, packet.encode()?))
    };
    let encode = |frame| encode_grpc_frame(frame, 65_536);
    let large = Bytes::from(vec![0x5a; 2048]);
    let mut buf = [0; 2048];
    timeout(Duration::from_secs(6), async {
        for cancel in [true, false] {
            let (mut tx, mut body) = authenticated_h2_stream(&mut sender, &config).await?;
            if legacy {
                let open = OpenUdpPayload::new(10_000).encode();
                tx.send_data(encode(Frame::new(FrameType::OpenUdp, 0, 1, open))?, false)?;
            }
            let data = match (cancel, reply) {
                (true, false) => large.clone(),
                (true, true) => Bytes::from_static(b"old"),
                _ => Bytes::from_static(b"new"),
            };
            tx.send_data(encode(datagram(data, false)?)?, !legacy)?;
            if legacy {
                tx.send_data(
                    encode(Frame::new(FrameType::CloseFlow, 0, 1, Bytes::new()))?,
                    true,
                )?;
            }
            wait_for_metric_value(metrics, "active_flows", 1).await?;
            if cancel {
                if reply {
                    let (len, peer) = upstream.recv_from(&mut buf).await?;
                    assert_eq!(&buf[..len], b"old");
                    upstream.send_to(&large, peer).await?;
                }
                // Allow the two-second reservation to begin. The next
                // stream independently checks that it was actually charged.
                tokio::time::sleep(Duration::from_millis(150)).await;
                tx.send_reset(h2::Reason::CANCEL);
                wait_for_datagram_reset(metrics).await?;
                continue;
            }
            // The only flow slot is free, but this user's byte budget is shared.
            // A reset cannot refund it or allow a cancelled request to escape.
            assert!(
                timeout(Duration::from_millis(300), upstream.recv_from(&mut buf))
                    .await
                    .is_err()
            );
            let (len, peer) = upstream.recv_from(&mut buf).await?;
            assert_eq!(&buf[..len], b"new");
            upstream.send_to(b"fresh", peer).await?;
            let (mut frames, trailers) = collect_h2_response(&mut body).await?;
            assert_grpc_status_ok(&trailers);
            let hello = decode_grpc_frame_from(&mut frames, 65_536)?.context("missing hello")?;
            assert_eq!(hello.frame_type, FrameType::ServerHello);
            if legacy {
                let ack = Frame::new(FrameType::WindowUpdate, 0, 1, Bytes::new());
                assert_eq!(decode_grpc_frame_from(&mut frames, 65_536)?, Some(ack));
            }
            let expected = datagram(Bytes::from_static(b"fresh"), true)?;
            assert_eq!(decode_grpc_frame_from(&mut frames, 65_536)?, Some(expected));
            assert!(frames.is_empty());
        }
        let after = wait_for_metric_value(metrics, "active_flows", 0).await?;
        assert_eq!(metric_value(&after, "h2_stream_resets")?, 1);
        assert_eq!(metric_value(&after, "flow_limit_rejections")?, 0);
        drop(sender);
        driver.await??;
        Result::<()>::Ok(())
    })
    .await??;
    fixture.shutdown().await
}

#[tokio::test]
async fn h2_reset_cancels_reliable_udp_upload_rate_wait() -> Result<()> {
    timeout(Duration::from_secs(6), cancel_paced_reliable_udp(false)).await?
}

#[tokio::test]
async fn h2_reset_cancels_reliable_udp_bidirectional_rate_wait() -> Result<()> {
    timeout(Duration::from_secs(6), cancel_paced_reliable_udp(true)).await?
}

async fn cancel_paced_reliable_udp(with_reply: bool) -> Result<()> {
    use maverick_client::tunnel::{open, ClientTunnel};
    use maverick_core::frame::{OpenTcpPayload, TargetAddr, RELIABLE_UDP_FLAGS};

    let target = UdpSocket::bind("127.0.0.1:0").await?;
    let fixture = MaverickHarness::start_with_options(HarnessOptions {
        user_max_concurrent_flows: Some(1),
        user_bytes_per_second: Some(1024),
        metrics: true,
        ..HarnessOptions::default()
    })
    .await?;
    let metrics = fixture.server.metrics_addr.context("missing metrics")?;
    let address = TargetAddr::Ipv4(std::net::Ipv4Addr::LOCALHOST);
    let payload = OpenTcpPayload::new(address, target.local_addr()?.port()).encode()?;
    let mut tunnel = open(&fixture.client_config()).await?;
    let flags = RELIABLE_UDP_FLAGS;
    tunnel
        .send_frame(Frame::new(FrameType::OpenUdp, flags, 1, payload), false)
        .await?;
    let ack = tunnel
        .read_next_frame()
        .await?
        .context("missing admission")?;
    assert_eq!(
        (ack.frame_type, ack.flags),
        (FrameType::WindowUpdate, flags)
    );
    let packet = |data: Bytes| Frame::new(FrameType::UdpPacket, flags, 1, data);
    tunnel
        .send_frame(packet(Bytes::from_static(b"seed")), false)
        .await?;
    let mut data = [0; 2048];
    let (len, peer) = target.recv_from(&mut data).await?;
    assert_eq!(&data[..len], b"seed");

    // This upload takes 1.5 s. In the second case also occupy the
    // download rate wait, so neither direction is reading the request.
    tunnel
        .send_frame(packet(Bytes::from(vec![7; 1536])), false)
        .await?;
    let pause = Duration::from_millis(80);
    assert!(timeout(pause, target.recv_from(&mut data)).await.is_err());
    if with_reply {
        target.send_to(&[9; 1024], peer).await?;
        assert!(timeout(pause, tunnel.read_next_frame()).await.is_err());
    }
    assert_eq!(
        metric_value(&fetch_metrics(metrics).await?, "active_flows")?,
        1
    );
    let ClientTunnel::H2(mut stream) = tunnel else {
        anyhow::bail!("expected H2");
    };
    stream.send_stream.send_reset(h2::Reason::CANCEL);
    // Keep observing the target beyond the original wait even on a
    // failed release, distinguishing a late send from slow accounting.
    let (released, late) = tokio::join!(
        wait_for_datagram_reset(metrics),
        timeout(Duration::from_secs(3), target.recv_from(&mut data))
    );
    if let Ok(received) = late {
        let (len, _) = received?;
        anyhow::bail!("target received {len} bytes after reset, release: {released:?}");
    }
    released?;
    drop(stream);
    fixture.shutdown().await
}

#[test]
fn local_tcp_reset_cancels_pending_socks_and_http_but_fin_preserves_eager_bytes() -> Result<()> {
    on_private_resolver_runtime(async {
        check_local_reset(false).await?;
        check_local_reset(true).await
    })
}

async fn begin_local_request(
    listener: SocketAddr,
    http: bool,
    host: &str,
    port: u16,
    eager: &[u8],
) -> Result<TcpStream> {
    let mut app = TcpStream::connect(listener).await?;
    let mut request = if http {
        format!("CONNECT {host}:{port} HTTP/1.1\r\nHost: {host}:{port}\r\n\r\n").into_bytes()
    } else {
        app.write_all(&[5, 1, 0]).await?;
        let mut method = [0; 2];
        app.read_exact(&mut method).await?;
        assert_eq!(method, [5, 0]);
        let mut data = vec![5, 1, 0, 3, u8::try_from(host.len())?];
        data.extend_from_slice(host.as_bytes());
        data.extend_from_slice(&port.to_be_bytes());
        data
    };
    request.extend_from_slice(eager);
    app.write_all(&request).await?;
    Ok(app)
}

async fn check_local_reset(http: bool) -> Result<()> {
    use maverick_client::diagnostics::OpenFailure;

    let fixture = MaverickHarness::start_with_options(HarnessOptions {
        user_max_concurrent_flows: Some(1),
        client_max_concurrent_flows: Some(1),
        client_tls_fingerprint: Some(TlsFingerprintMode::RustlsDefault),
        http_connect: http,
        metrics: true,
        ..HarnessOptions::default()
    })
    .await?;
    let metrics = fixture.server.metrics_addr.context("missing metrics")?;
    let client = &fixture.client;
    let listener = if http {
        client.http_connect_addr.context("HTTP CONNECT")?
    } else {
        client.local_addr
    };
    let cancelled = TcpListener::bind("127.0.0.1:0").await?;
    let target = TcpListener::bind("127.0.0.1:0").await?;
    let (release, worker) = hold_resolver().await?;
    let app = begin_local_request(
        listener,
        http,
        "localhost",
        cancelled.local_addr()?.port(),
        &[],
    )
    .await?;
    wait_for_metric_value(metrics, "active_flows", 1).await?;
    app.set_zero_linger()?;
    drop(app);
    let after = wait_for_metric_value(metrics, "active_flows", 0).await?;
    assert_eq!(metric_value(&after, "h2_stream_resets")?, 1);
    assert_eq!(metric_value(&after, "tcp_flows")?, 0);
    let stats = client.connection_snapshot();
    assert_eq!((stats.tcp_requests, stats.tcp_open_failures), (1, 1));
    assert_eq!(stats.last_tcp_failure, Some(OpenFailure::Closed));
    assert_eq!(stats.tcp_h2, 0);

    // Reuse the only slot while the cancelled lookup is still blocked.
    // Send more than one HTTP header read and half-close before admission.
    let eager: Vec<_> = (0..2048).map(|i| (i % 251) as u8).collect();
    let mut app = begin_local_request(
        listener,
        http,
        "127.0.0.1",
        target.local_addr()?.port(),
        &eager,
    )
    .await?;
    app.shutdown().await?;
    let (mut peer, _) = target.accept().await?;
    let mut upload = Vec::new();
    peer.read_to_end(&mut upload).await?;
    assert!(upload == eager, "early application data changed");
    peer.write_all(b"answer").await?;
    peer.shutdown().await?;
    let mut received = Vec::new();
    app.read_to_end(&mut received).await?;
    if http {
        assert_eq!(
            received,
            b"HTTP/1.1 200 Connection Established\r\n\r\nanswer"
        );
    } else {
        assert_eq!(received, b"\x05\0\0\x01\0\0\0\0\0\0answer");
    }
    let pool = wait_for_pool_snapshot(client, |pool| pool.active_streams == 0).await?;
    assert_eq!((pool.connections_created, pool.streams_opened), (1, 2));
    let stats = client.connection_snapshot();
    let tcp = if http {
        stats.local.http_tcp
    } else {
        stats.local.socks_tcp
    };
    assert_eq!((tcp.requests, tcp.open_failures, tcp.admitted), (2, 1, 1));
    assert_eq!(tcp.newest_failure_reason, Some(OpenFailure::Closed));
    assert_eq!(tcp.unresolved_failure_request, 0);
    assert_eq!(tcp.relay_ends.graceful, 1);
    release.send(())?;
    worker.await?;
    tokio::task::spawn_blocking(|| ()).await?;
    assert!(futures_util::poll!(Box::pin(cancelled.accept()).as_mut()).is_pending());
    let after = wait_for_metric_value(metrics, "active_flows", 0).await?;
    assert_eq!(metric_value(&after, "tcp_flows")?, 1);
    assert_eq!(metric_value(&after, "flow_limit_rejections")?, 0);
    fixture.shutdown().await
}

// Read the peer's actual per-stream credit on a fresh request. Reserving
// space on an existing stream would also count earlier data and updates.
async fn stream_credit(sender: &mut h2::client::SendRequest<Bytes>) -> Result<usize> {
    std::future::poll_fn(|cx| sender.poll_ready(cx)).await?;
    let (response, mut stream) = sender.send_request(Request::get("/").body(())?, false)?;
    stream.reserve_capacity(8 * 1024 * 1024);
    let grant = std::future::poll_fn(|cx| stream.poll_capacity(cx))
        .await
        .context("missing stream credit")??;
    stream.reserve_capacity(0);
    stream.send_data(Bytes::new(), true)?;
    let mut body = response.await?.into_body();
    while let Some(chunk) = body.data().await {
        body.flow_control().release_capacity(chunk?.len())?;
    }
    Ok(grant)
}

#[tokio::test]
async fn direct_h2_bulk_windows_require_traffic_and_release_their_budget() -> Result<()> {
    use maverick_core::frame::{OpenTcpPayload, TargetAddr};

    const MIB: usize = 1024 * 1024;
    const BASE: usize = 4 * MIB - 128 * 1024;
    const BULK: usize = 6 * MIB;

    let fixture = MaverickHarness::start_with_features(None, true, false).await?;
    let metrics = fixture.server.metrics_addr.context("missing metrics")?;
    let config = fixture.client_config();
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let open = OpenTcpPayload {
        target: TargetAddr::Ipv4(std::net::Ipv4Addr::LOCALHOST),
        port: listener.local_addr()?.port(),
        initial_data: Bytes::new(),
    };
    let mut drivers = tokio::task::JoinSet::new();
    timeout(Duration::from_secs(20), async {
        let mut held = Vec::new();
        // At 4.25 MiB extra credit each, 15 connections fit under 64 MiB.
        // The sixteenth must still work. Reclaim one slot for the next peer.
        for index in 0..17 {
            if index == 16 {
                drop(held.swap_remove(0));
                wait_for_metric_value(metrics, "active_connections", 15).await?;
            }
            let tls = fixture_tls(&fixture, b"h2").await?;
            let (mut sender, driver) = h2::client::Builder::new()
                .max_send_buffer_size(8 * MIB)
                .handshake(tls)
                .await?;
            drivers.spawn(driver);
            let request = Request::post(config.server.tunnel_path.as_str())
                .header("content-type", "application/grpc")
                .header("te", "trailers")
                .body(())?;
            let (response, mut tx) = sender.send_request(request, false)?;
            let hello = ClientHello::new(
                config.server.credential_id.clone(),
                &config.server.secret,
                &config.server.tunnel_path,
                config.mode,
                0,
            )?;
            let encode = |frame| encode_grpc_frame(frame, 65_536);
            tx.send_data(
                encode(Frame::new(FrameType::ClientHello, 0, 0, hello.encode()))?,
                false,
            )?;
            let mut body = response.await?.into_body();
            tx.send_data(
                encode(Frame::new(FrameType::OpenTcp, 0, 1, open.encode()?))?,
                false,
            )?;
            let (mut target, _) = listener.accept().await?;

            let payload = vec![0x91; 65_536];
            let frame = encode(Frame::new(FrameType::TcpData, 0, 1, payload.clone()))?;
            let mut received = vec![0; payload.len()];
            for block in 0..16 {
                tx.send_data(frame.clone(), false)?;
                target.read_exact(&mut received).await?;
                assert!(received == payload, "incorrect upload on peer {index}");
                if block == 14 {
                    assert_eq!(stream_credit(&mut sender).await?, BASE);
                }
            }
            tx.send_data(
                encode(Frame::new(FrameType::TcpFin, 0, 1, Bytes::new()))?,
                true,
            )?;
            assert_eq!(target.read(&mut [0]).await?, 0);
            target.shutdown().await?;
            let (_, trailers) = collect_h2_response(&mut body).await?;
            assert_grpc_status_ok(&trailers);
            let expected = if index == 15 { BASE } else { BULK };
            assert_eq!(stream_credit(&mut sender).await?, expected, "peer {index}");
            held.push(sender);
        }
        drop(held);
        while let Some(result) = drivers.join_next().await {
            result??;
        }
        wait_for_metric_value(metrics, "active_connections", 0).await?;
        Ok::<_, anyhow::Error>(())
    })
    .await
    .context("H2 credit check timed out")??;
    fixture.shutdown().await?;
    Ok(())
}

#[tokio::test]
async fn tcp_relay_large_roundtrip_exceeds_h2_window() -> Result<()> {
    let fixture = MaverickHarness::start().await?;
    let echo_addr = start_echo_server().await?;
    let mut socks = socks_connect(fixture.client.local_addr, echo_addr).await?;
    let payload = vec![0x5au8; 2 * 1024 * 1024];
    let mut echoed = vec![0u8; payload.len()];

    socks.write_all(&payload).await?;
    timeout(Duration::from_secs(10), socks.read_exact(&mut echoed)).await??;

    assert_eq!(echoed, payload);
    fixture.shutdown().await?;
    Ok(())
}

async fn check_open_tcp_initial_data(options: HarnessOptions) -> Result<()> {
    use maverick_core::frame::{OpenTcpPayload, TargetAddr};

    let fixture = MaverickHarness::start_with_options(HarnessOptions {
        metrics: true,
        ..options
    })
    .await?;
    let metrics = fixture
        .server
        .metrics_addr
        .context("missing control metrics")?;
    for terminal in [
        FrameType::TcpFin,
        FrameType::CloseFlow,
        FrameType::Error,
        FrameType::TcpReset,
    ] {
        timeout(Duration::from_secs(5), async {
            let target = TcpListener::bind("127.0.0.1:0").await?;
            let open = OpenTcpPayload {
                target: TargetAddr::Ipv4(std::net::Ipv4Addr::LOCALHOST),
                port: target.local_addr()?.port(),
                initial_data: Bytes::from_static(b"first"),
            };
            let mut tunnel = maverick_client::tunnel::open(&fixture.client_config()).await?;
            tunnel
                .send_frame(Frame::new(FrameType::OpenTcp, 0, 1, open.encode()?), false)
                .await?;
            let admitted = tunnel
                .read_next_frame()
                .await?
                .context("missing TCP admission")?;
            assert_eq!(admitted.frame_type, FrameType::WindowUpdate);
            assert_eq!(admitted.flow_id, 1);
            let (mut target, _) = target.accept().await?;
            tunnel
                .send_frame(
                    Frame::new(FrameType::TcpData, 0, 1, Bytes::from_static(b" second")),
                    false,
                )
                .await?;
            let payload = if terminal == FrameType::Error {
                maverick_core::frame::ErrorCode::ProtocolError.encode()
            } else {
                Bytes::new()
            };
            tunnel
                .send_frame(Frame::new(terminal, 0, 1, payload), true)
                .await?;
            let mut received = Vec::new();
            target.read_to_end(&mut received).await?;
            assert_eq!(received, b"first second");
            match terminal {
                FrameType::TcpFin => {
                    // A half-close must still allow a new response.
                    target.write_all(b"x").await?;
                    target.shutdown().await?;
                    let data = tunnel
                        .read_next_frame()
                        .await?
                        .context("missing reply after FIN")?;
                    assert_eq!(data.frame_type, FrameType::TcpData);
                    assert_eq!(&data.payload[..], b"x");
                    let fin = tunnel
                        .read_next_frame()
                        .await?
                        .context("missing reply FIN")?;
                    assert_eq!((fin.flow_id, fin.frame_type), (1, FrameType::TcpFin));
                }
                FrameType::CloseFlow => {
                    // Keep the target's response half open. An acknowledgement
                    // must not depend on this application closing the socket.
                    let close = tunnel
                        .read_next_frame()
                        .await?
                        .context("missing full close")?;
                    assert_eq!((close.flow_id, close.frame_type), (1, terminal));
                    assert!(close.payload.is_empty());
                }
                _ => {
                    // A reset or protocol error cannot become a successful close.
                    if let Ok(Some(frame)) = tunnel.read_next_frame().await {
                        assert!(matches!(
                            frame.frame_type,
                            FrameType::TcpReset | FrameType::Error
                        ));
                    }
                }
            }
            wait_for_metric_value(metrics, "active_flows", 0).await?;
            Ok::<_, anyhow::Error>(())
        })
        .await
        .with_context(|| format!("initial TCP upload or {terminal:?} stalled"))??;
    }
    fixture.shutdown().await
}

#[tokio::test]
async fn open_tcp_initial_data_on_h2_and_websocket() -> Result<()> {
    for (end_to_end, experimental_cloudflare_ws) in [(false, false), (true, false), (false, true)] {
        check_open_tcp_initial_data(HarnessOptions {
            end_to_end,
            experimental_cloudflare_ws,
            ..HarnessOptions::default()
        })
        .await?;
    }
    Ok(())
}

#[cfg(feature = "experimental-h3")]
#[tokio::test]
async fn open_tcp_initial_data_on_h3() -> Result<()> {
    check_open_tcp_initial_data(HarnessOptions {
        quiche_h3: true,
        ..HarnessOptions::default()
    })
    .await
}

#[tokio::test]
async fn cloudflare_ws_tcp_relay_roundtrip() -> Result<()> {
    let fixture = MaverickHarness::start_with_options(HarnessOptions {
        experimental_cloudflare_ws: true,
        ..HarnessOptions::default()
    })
    .await?;
    let echo_addr = start_echo_server().await?;
    let mut socks = socks_connect(fixture.client.local_addr, echo_addr).await?;

    let payload = b"maverick-websocket-echo";
    socks.write_all(payload).await?;
    let mut echoed = vec![0u8; payload.len()];
    socks.read_exact(&mut echoed).await?;
    assert_eq!(&echoed, payload);
    let snapshot = fixture.client.h2_connection_pool_snapshot();
    assert_eq!(snapshot.connections_created, 0);
    assert_eq!(snapshot.streams_opened, 0);

    fixture.shutdown().await?;
    Ok(())
}

#[tokio::test]
async fn legacy_websocket_preserves_upload_after_target_fin() -> Result<()> {
    for fronted in [false, true] {
        let fixture = MaverickHarness::start_with_options(HarnessOptions {
            experimental_cloudflare_ws: !fronted,
            cdn_fronting: fronted,
            ..HarnessOptions::default()
        })
        .await?;
        let target = TcpListener::bind("127.0.0.1:0").await?;
        let target_addr = target.local_addr()?;
        let target_task = tokio::spawn(async move {
            let (mut socket, _) = target.accept().await?;
            socket.write_all(b"response-first").await?;
            socket.shutdown().await?;
            let mut upload = Vec::new();
            socket.read_to_end(&mut upload).await?;
            Ok::<_, anyhow::Error>(upload)
        });
        let mut client = socks_connect(fixture.client.local_addr, target_addr).await?;
        let mut response = Vec::new();
        timeout(Duration::from_secs(3), client.read_to_end(&mut response)).await??;
        assert_eq!(response, b"response-first");
        let payload = vec![0x5a; 64 * 1024];
        client.write_all(&payload).await?;
        client.shutdown().await?;
        let upload = timeout(Duration::from_secs(3), target_task).await???;
        assert!(
            upload == payload,
            "upload changed or truncated: received {} bytes, expected {}",
            upload.len(),
            payload.len()
        );
        fixture.shutdown().await?;
    }
    Ok(())
}

#[tokio::test]
async fn cdn_fronting_websocket_tcp_relay_roundtrip() -> Result<()> {
    let fixture = MaverickHarness::start_with_options(HarnessOptions {
        cdn_fronting: true,
        ..HarnessOptions::default()
    })
    .await?;
    assert!(!fixture.client_config().advanced.experimental_cloudflare_ws);
    assert!(fixture.client_config().advanced.cloudflare_ws_enabled());

    let echo_addr = start_echo_server().await?;
    let mut socks = socks_connect(fixture.client.local_addr, echo_addr).await?;

    let payload = b"maverick-cdn-websocket-echo";
    socks.write_all(payload).await?;
    let mut echoed = vec![0u8; payload.len()];
    socks.read_exact(&mut echoed).await?;
    assert_eq!(&echoed, payload);

    fixture.shutdown().await?;
    Ok(())
}

#[cfg(feature = "browser-tls")]
#[tokio::test]
async fn cdn_fronted_h2_uses_browser_tls_and_relays_tcp() -> Result<()> {
    let fixture = MaverickHarness::start_with_options(HarnessOptions {
        cdn_fronting_h2: true,
        client_tls_fingerprint: Some(TlsFingerprintMode::BrowserMimic),
        ..HarnessOptions::default()
    })
    .await?;
    let config = fixture.client_config();
    assert!(config.advanced.cdn_fronted_h2_enabled());
    assert!(config.advanced.tls_terminating_fronting_enabled());
    assert!(!config.advanced.cloudflare_ws_enabled());

    let echo_addr = start_echo_server().await?;
    run_single_socks_roundtrip(
        fixture.client.local_addr,
        echo_addr,
        b"maverick-cdn-h2-browser-echo",
    )
    .await?;
    let snapshot = wait_for_pool_snapshot(&fixture.client, |snapshot| {
        snapshot.connections_created == 1 && snapshot.active_streams == 0
    })
    .await?;
    assert_eq!(snapshot.streams_opened, 1);

    fixture.shutdown().await?;
    Ok(())
}

#[tokio::test]
async fn cloudflare_ws_rejects_non_tunnel_path() -> Result<()> {
    let fixture = MaverickHarness::start_with_options(HarnessOptions {
        experimental_cloudflare_ws: true,
        ..HarnessOptions::default()
    })
    .await?;
    let tls = fixture_tls(&fixture, b"http/1.1").await?;

    let result = timeout(
        Duration::from_secs(2),
        client_async("wss://localhost/not-maverick", tls),
    )
    .await?;
    assert!(result.is_err(), "websocket handshake accepted wrong path");

    fixture.shutdown().await?;
    Ok(())
}

#[tokio::test]
async fn cloudflare_ws_authenticated_stream_times_out_before_open_frame() -> Result<()> {
    let fixture = MaverickHarness::start_with_options(HarnessOptions {
        experimental_cloudflare_ws: true,
        server_handshake_timeout_ms: Some(100),
        ..HarnessOptions::default()
    })
    .await?;
    let mut config = fixture.client_config();
    config.advanced.experimental_cloudflare_ws = true;
    let mut ws = maverick_client::ws_transport::connect(&config)
        .await?
        .stream;
    let hello = ClientHello::new(
        config.server.credential_id.clone(),
        &config.server.secret,
        &config.server.tunnel_path,
        config.mode,
        0,
    )?
    .encode();
    ws.send(Message::Binary(
        Frame::new(FrameType::ClientHello, 0, 0, hello).encode(65_536)?,
    ))
    .await?;
    let server_hello = timeout(Duration::from_secs(1), ws.next())
        .await?
        .context("missing websocket server hello")??;
    assert!(matches!(server_hello, Message::Binary(_)));

    let started = Instant::now();
    let _ = timeout(Duration::from_secs(2), ws.next()).await?;
    assert!(started.elapsed() < Duration::from_secs(1));

    fixture.shutdown().await?;
    Ok(())
}

#[tokio::test]
async fn h2_active_tcp_flow_survives_connection_accept_idle_timeout() -> Result<()> {
    let fixture = MaverickHarness::start_with_options(HarnessOptions {
        server_idle_timeout_secs: Some(1),
        ..HarnessOptions::default()
    })
    .await?;
    let slow_addr = start_slow_stream_server(6, Duration::from_millis(200)).await?;
    let mut socks = socks_connect(fixture.client.local_addr, slow_addr).await?;

    socks.write_all(b"go").await?;
    let mut received = Vec::new();
    timeout(Duration::from_secs(4), socks.read_to_end(&mut received)).await??;
    assert_eq!(received, vec![b'x'; 6]);

    fixture.shutdown().await?;
    Ok(())
}

#[tokio::test]
async fn server_rejects_retired_v1_h3_config_with_fixed_error() -> Result<()> {
    let result = MaverickHarness::start_with_options(HarnessOptions {
        experimental_h3: true,
        ..HarnessOptions::default()
    })
    .await;
    let err = match result {
        Ok(fixture) => {
            fixture.shutdown().await?;
            anyhow::bail!("expected retired config-v1 H3 to fail");
        }
        Err(err) => err,
    };
    assert_eq!(
        err.to_string(),
        "configuration error: advanced.experimental_h3=true is retired for config version 1"
    );
    Ok(())
}

#[tokio::test]
async fn auth_v2_tcp_relay_roundtrip() -> Result<()> {
    let fixture = MaverickHarness::start_with_options(HarnessOptions {
        auth_v2_epoch: Some(202607),
        ..HarnessOptions::default()
    })
    .await?;
    let echo_addr = start_echo_server().await?;
    let mut socks = socks_connect(fixture.client.local_addr, echo_addr).await?;

    socks.write_all(b"maverick-v2-echo").await?;
    let mut echoed = [0u8; 16];
    socks.read_exact(&mut echoed).await?;
    assert_eq!(&echoed, b"maverick-v2-echo");

    fixture.shutdown().await?;
    Ok(())
}

#[tokio::test]
async fn auth_v1_stable_client_private_server_legacy_unconfirmed_policy_echo() -> Result<()> {
    // Auth v1 does not confirm a shared mode. This records legacy compatibility,
    // not agreement on a security policy.
    let fixture = MaverickHarness::start_with_options(HarnessOptions {
        client_mode: Mode::Stable,
        server_mode: Mode::Private,
        ..HarnessOptions::default()
    })
    .await?;
    let echo_addr = start_echo_server().await?;
    run_single_socks_roundtrip(
        fixture.client.local_addr,
        echo_addr,
        b"maverick-v1-legacy-mode-mismatch",
    )
    .await?;

    fixture.shutdown().await?;
    Ok(())
}

#[cfg(feature = "browser-tls")]
#[tokio::test]
async fn auth_v2_private_client_stable_server_legacy_unconfirmed_policy_echo() -> Result<()> {
    // Auth v2 authenticates the client's mode but does not confirm it matches the
    // server default. This records legacy compatibility, not policy agreement.
    let fixture = MaverickHarness::start_with_options(HarnessOptions {
        auth_v2_epoch: Some(202607),
        client_mode: Mode::Private,
        server_mode: Mode::Stable,
        ..HarnessOptions::default()
    })
    .await?;
    let echo_addr = start_echo_server().await?;
    run_single_socks_roundtrip(
        fixture.client.local_addr,
        echo_addr,
        b"maverick-v2-legacy-mode-mismatch",
    )
    .await?;

    fixture.shutdown().await?;
    Ok(())
}

#[tokio::test]
async fn auth_v2_private_client_rejects_rustls_fingerprint() -> Result<()> {
    let fixture = MaverickHarness::start_with_options(HarnessOptions {
        auth_v2_epoch: Some(202607),
        server_mode: Mode::Stable,
        ..HarnessOptions::default()
    })
    .await?;
    let mut config = fixture.client_config();
    config.mode = Mode::Private;
    config.advanced.stealth.tls_fingerprint = TlsFingerprintMode::RustlsDefault;

    let result = maverick_client::start_client(config).await;
    fixture.shutdown().await?;
    match result {
        Err(error) => assert_eq!(
            error.to_string(),
            "configuration error: advanced.stealth.tls_fingerprint=rustls_default is not allowed in private mode"
        ),
        Ok(client) => {
            client.shutdown().await?;
            anyhow::bail!("private client unexpectedly accepted the rustls fingerprint");
        }
    }
    Ok(())
}

#[tokio::test]
async fn auth_v2_unaccepted_epoch_is_rejected() -> Result<()> {
    let fixture = MaverickHarness::start_with_options(HarnessOptions {
        auth_v2_epoch: Some(202607),
        ..HarnessOptions::default()
    })
    .await?;
    let mut cfg = fixture.client_config();
    cfg.auth = auth_v2_client_config(202608);

    let result = maverick_client::tunnel::open(&cfg).await;
    assert!(result.is_err());

    fixture.shutdown().await?;
    Ok(())
}

#[tokio::test]
async fn auth_v2_replayed_client_hello_is_rejected_to_fallback() -> Result<()> {
    let fixture = MaverickHarness::start_with_options(HarnessOptions {
        auth_v2_epoch: Some(202607),
        ..HarnessOptions::default()
    })
    .await?;
    let cfg = fixture.client_config();
    let encoded = auth_v2_hello(&cfg, 202607)?;

    let first = tunnel_attempt_body(&cfg, Some(encoded.clone())).await?;
    assert!(!String::from_utf8_lossy(&first).contains("Maverick"));

    let second = tunnel_attempt_body(&cfg, Some(encoded)).await?;
    assert_fallback_body(&second);

    fixture.shutdown().await?;
    Ok(())
}

#[tokio::test]
async fn auth_v2_bad_auth_returns_fallback_not_protocol_error() -> Result<()> {
    let fixture = MaverickHarness::start_with_options(HarnessOptions {
        auth_v2_epoch: Some(202607),
        ..HarnessOptions::default()
    })
    .await?;
    let mut bad = fixture.client_config();
    bad.auth = auth_v2_client_config(202607);
    bad.server.secret = SecretString::generate();
    let encoded = auth_v2_hello(&bad, 202607)?;

    let body = tunnel_attempt_body(&bad, Some(encoded)).await?;
    assert_fallback_body(&body);

    fixture.shutdown().await?;
    Ok(())
}

#[tokio::test]
async fn repeated_bad_auth_keeps_fallback_shape_when_rate_limited() -> Result<()> {
    let fixture = MaverickHarness::start_with_options(HarnessOptions {
        metrics: true,
        server_max_auth_failures_per_window: Some(1),
        server_auth_failure_window_secs: Some(60),
        ..HarnessOptions::default()
    })
    .await?;
    let mut bad = fixture.client_config();
    bad.server.secret = SecretString::generate();
    let encoded = ClientHello::new(
        bad.server.credential_id.clone(),
        &bad.server.secret,
        &bad.server.tunnel_path,
        bad.mode,
        0,
    )?
    .encode();

    let first = tunnel_attempt_body(&bad, Some(encoded.clone())).await?;
    assert_fallback_body(&first);

    let second = tunnel_attempt_body(&bad, Some(encoded)).await?;
    assert_eq!(second, first);

    let metrics_addr = fixture
        .server
        .metrics_addr
        .context("missing metrics listener")?;
    let response = fetch_metrics(metrics_addr).await?;
    assert_eq!(metric_value(&response, "unauthenticated_rejections")?, 2);
    assert_eq!(metric_value(&response, "fallback_requests")?, 2);
    assert_eq!(metric_value(&response, "auth_rate_limit_rejections")?, 1);

    fixture.shutdown().await?;
    Ok(())
}

#[tokio::test]
async fn server_global_connection_limit_rejects_extra_connections() -> Result<()> {
    let fixture = MaverickHarness::start_with_options(HarnessOptions {
        metrics: true,
        server_max_concurrent_connections: Some(1),
        server_max_concurrent_connections_per_source: Some(8),
        server_handshake_timeout_ms: Some(1_000),
        ..HarnessOptions::default()
    })
    .await?;
    let metrics_addr = fixture
        .server
        .metrics_addr
        .context("missing metrics listener")?;

    let first = TcpStream::connect(fixture.server.local_addr).await?;
    wait_for_metric(metrics_addr, "active_connections", 1).await?;
    let second = TcpStream::connect(fixture.server.local_addr).await?;
    let metrics = wait_for_metric(metrics_addr, "connection_limit_rejections", 1).await?;

    assert_eq!(metric_value(&metrics, "active_connections")?, 1);
    assert_eq!(
        metric_value(&metrics, "source_connection_limit_rejections")?,
        0
    );

    drop(second);
    drop(first);
    fixture.shutdown().await?;
    Ok(())
}

#[tokio::test]
async fn server_per_source_connection_limit_rejects_extra_connections() -> Result<()> {
    let fixture = MaverickHarness::start_with_options(HarnessOptions {
        metrics: true,
        server_max_concurrent_connections: Some(8),
        server_max_concurrent_connections_per_source: Some(1),
        server_handshake_timeout_ms: Some(1_000),
        ..HarnessOptions::default()
    })
    .await?;
    let metrics_addr = fixture
        .server
        .metrics_addr
        .context("missing metrics listener")?;

    let first = TcpStream::connect(fixture.server.local_addr).await?;
    wait_for_metric(metrics_addr, "active_connections", 1).await?;
    let second = TcpStream::connect(fixture.server.local_addr).await?;
    let metrics = wait_for_metric(metrics_addr, "source_connection_limit_rejections", 1).await?;

    assert_eq!(metric_value(&metrics, "active_connections")?, 1);
    assert_eq!(metric_value(&metrics, "connection_limit_rejections")?, 0);

    drop(second);
    drop(first);
    fixture.shutdown().await?;
    Ok(())
}

#[tokio::test]
async fn stalled_fallback_bodies_release_pre_auth_capacity_without_disconnect() -> Result<()> {
    let fixture = MaverickHarness::start_with_options(HarnessOptions {
        metrics: true,
        server_pre_auth_max_concurrent: Some(3),
        server_handshake_timeout_ms: Some(1_000),
        ..HarnessOptions::default()
    })
    .await?;
    let metrics_addr = fixture
        .server
        .metrics_addr
        .context("missing metrics listener")?;
    let transport::TunnelRequestSender::H2(mut ordinary) =
        transport::connect(&fixture.client_config()).await?
    else {
        anyhow::bail!("expected H2 transport");
    };
    let mut stalled = Vec::new();
    for _ in 0..2 {
        let request = Request::builder()
            .method(Method::POST)
            .uri("/ordinary")
            .body(())?;
        // Keep both request bodies and the underlying connection open.
        stalled.push(ordinary.sender.send_request(request, false)?);
    }
    wait_for_metric_value(metrics_addr, "active_pre_auth", 3).await?;
    wait_for_metric_value(metrics_addr, "active_pre_auth", 1).await?;

    // Reclaim request capacity without closing the original H2 connection.
    let (response, _) = ordinary.sender.send_request(
        Request::builder().method(Method::GET).uri("/").body(())?,
        true,
    )?;
    assert_eq!(response.await?.status(), StatusCode::OK);
    let echo = start_echo_server().await?;
    let mut client = socks_connect(fixture.client.local_addr, echo).await?;
    client.write_all(b"after-timeout").await?;
    let mut reply = [0; 13];
    client.read_exact(&mut reply).await?;
    assert_eq!(&reply, b"after-timeout");
    drop(client);
    drop(stalled);
    drop(ordinary);
    fixture.shutdown().await?;
    Ok(())
}

#[tokio::test]
async fn fallback_overload_returns_generic_http_without_protocol_detail() -> Result<()> {
    let (fallback_addr, fallback_entered_rx, fallback_release_tx) =
        start_blocking_fallback(b"captured fallback").await?;
    let fixture = MaverickHarness::start_with_options(HarnessOptions {
        metrics: true,
        server_fallback_max_concurrent: Some(1),
        fallback: Some(FallbackConfig::ReverseProxy {
            upstream: format!("http://{fallback_addr}/mirror"),
        }),
        ..HarnessOptions::default()
    })
    .await?;
    let config = fixture.client_config();
    let ordinary_config = config.clone();
    let ordinary =
        tokio::spawn(
            async move { h2_request_shape(&ordinary_config, Method::GET, "/", None).await },
        );
    timeout(Duration::from_secs(2), fallback_entered_rx).await??;

    let mut bad = config.clone();
    bad.server.secret = SecretString::generate();
    let bad_hello = ClientHello::new(
        bad.server.credential_id.clone(),
        &bad.server.secret,
        &bad.server.tunnel_path,
        bad.mode,
        0,
    )?
    .encode();
    let overloaded = h2_request_shape(
        &bad,
        Method::POST,
        bad.server.tunnel_path.as_str(),
        Some(bad_hello),
    )
    .await?;
    assert_eq!(overloaded.status, StatusCode::SERVICE_UNAVAILABLE);
    let overload_body = String::from_utf8_lossy(&overloaded.body);
    assert!(!overload_body.contains("Maverick"));
    assert!(!overload_body.contains("auth"));
    assert!(!overload_body.contains("tunnel"));

    let metrics_addr = fixture
        .server
        .metrics_addr
        .context("missing metrics listener")?;
    let metrics = fetch_metrics(metrics_addr).await?;
    assert_eq!(metric_value(&metrics, "active_fallbacks")?, 1);
    assert_eq!(metric_value(&metrics, "fallback_overload_rejections")?, 1);

    let _ = fallback_release_tx.send(());
    let ordinary = ordinary.await??;
    assert_eq!(ordinary.status, StatusCode::OK);
    assert_eq!(&ordinary.body[..], b"captured fallback");

    fixture.shutdown().await?;
    Ok(())
}

#[tokio::test]
async fn auth_v2_disabled_user_returns_fallback_not_protocol_error() -> Result<()> {
    let fixture = MaverickHarness::start_with_options(HarnessOptions {
        user_enabled: false,
        auth_v2_epoch: Some(202607),
        ..HarnessOptions::default()
    })
    .await?;
    let mut cfg = fixture.client_config();
    cfg.auth = auth_v2_client_config(202607);
    let encoded = auth_v2_hello(&cfg, 202607)?;

    let body = tunnel_attempt_body(&cfg, Some(encoded)).await?;
    assert_fallback_body(&body);

    fixture.shutdown().await?;
    Ok(())
}

#[tokio::test]
async fn auth_v2_require_rejects_v1_client_hello_to_fallback() -> Result<()> {
    let fixture = MaverickHarness::start_with_options(HarnessOptions {
        auth_v2_epoch: Some(202607),
        auth_v2_require: true,
        ..HarnessOptions::default()
    })
    .await?;
    let cfg = fixture.client_config();

    let body = tunnel_attempt_body(&cfg, None).await?;
    assert_fallback_body(&body);

    fixture.shutdown().await?;
    Ok(())
}

#[tokio::test]
async fn auth_v2_accepts_current_and_previous_configured_epochs() -> Result<()> {
    let fixture = MaverickHarness::start_with_options(HarnessOptions {
        auth_v2_epoch: Some(202607),
        auth_v2_extra_accepted_epochs: vec![202606],
        ..HarnessOptions::default()
    })
    .await?;

    let mut previous_epoch = fixture.client_config();
    previous_epoch.auth = auth_v2_client_config(202606);
    maverick_client::tunnel::open(&previous_epoch).await?;

    let mut current_epoch = fixture.client_config();
    current_epoch.auth = auth_v2_client_config(202607);
    maverick_client::tunnel::open(&current_epoch).await?;

    fixture.shutdown().await?;
    Ok(())
}

#[tokio::test]
async fn auth_v2_expired_epoch_is_rejected_outside_rotation_window() -> Result<()> {
    let fixture = MaverickHarness::start_with_options(HarnessOptions {
        auth_v2_epoch: Some(202607),
        auth_v2_extra_accepted_epochs: vec![202606],
        ..HarnessOptions::default()
    })
    .await?;
    let mut expired_epoch = fixture.client_config();
    expired_epoch.auth = auth_v2_client_config(202605);

    let result = maverick_client::tunnel::open(&expired_epoch).await;
    assert!(result.is_err());

    fixture.shutdown().await?;
    Ok(())
}

#[tokio::test]
async fn runtime_shaping_padding_tcp_relay_roundtrip() -> Result<()> {
    let shaping = ShapingConfig {
        enabled: true,
        max_padding_bytes_per_frame: 32,
        max_overhead_ratio: 0.5,
        ..ShapingConfig::default()
    };
    let fixture = MaverickHarness::start_with_options(HarnessOptions {
        client_shaping: Some(shaping),
        ..HarnessOptions::default()
    })
    .await?;
    let echo_addr = start_echo_server().await?;
    let mut socks = socks_connect(fixture.client.local_addr, echo_addr).await?;

    socks.write_all(b"maverick-shaped").await?;
    let mut echoed = [0u8; 15];
    socks.read_exact(&mut echoed).await?;
    assert_eq!(&echoed, b"maverick-shaped");

    fixture.shutdown().await?;
    Ok(())
}

#[tokio::test]
async fn runtime_shaping_batching_tcp_relay_roundtrip() -> Result<()> {
    let shaping = ShapingConfig {
        enabled: true,
        max_padding_bytes_per_frame: 16,
        max_overhead_ratio: 0.25,
        max_delay_ms: 1,
        max_batch_bytes: 128,
        ..ShapingConfig::default()
    };
    let fixture = MaverickHarness::start_with_options(HarnessOptions {
        client_shaping: Some(shaping),
        ..HarnessOptions::default()
    })
    .await?;
    let echo_addr = start_echo_server().await?;
    let mut socks = socks_connect(fixture.client.local_addr, echo_addr).await?;

    socks.write_all(b"maverick-batched").await?;
    let mut echoed = [0u8; 16];
    socks.read_exact(&mut echoed).await?;
    assert_eq!(&echoed, b"maverick-batched");

    fixture.shutdown().await?;
    Ok(())
}

#[tokio::test]
async fn runtime_cover_traffic_tcp_relay_roundtrip() -> Result<()> {
    let shaping = ShapingConfig {
        enabled: true,
        max_padding_bytes_per_frame: 32,
        max_overhead_ratio: 0.5,
        max_delay_ms: 1,
        max_batch_bytes: 128,
        cover_traffic: true,
        cover_traffic_operator_approved: true,
        cover_traffic_window_ms: 1_000,
    };
    let fixture = MaverickHarness::start_with_options(HarnessOptions {
        client_shaping: Some(shaping),
        ..HarnessOptions::default()
    })
    .await?;
    let echo_addr = start_echo_server().await?;
    let mut socks = socks_connect(fixture.client.local_addr, echo_addr).await?;

    socks.write_all(b"maverick-cover-client").await?;
    let mut echoed = [0u8; 21];
    socks.read_exact(&mut echoed).await?;
    assert_eq!(&echoed, b"maverick-cover-client");

    fixture.shutdown().await?;
    Ok(())
}

#[tokio::test]
async fn server_side_runtime_padding_tcp_relay_roundtrip() -> Result<()> {
    let shaping = ShapingConfig {
        enabled: true,
        max_padding_bytes_per_frame: 32,
        max_overhead_ratio: 0.5,
        max_delay_ms: 1,
        max_batch_bytes: 128,
        ..ShapingConfig::default()
    };
    let fixture = MaverickHarness::start_with_options(HarnessOptions {
        metrics: true,
        server_shaping: Some(shaping),
        ..HarnessOptions::default()
    })
    .await?;
    let echo_addr = start_echo_server().await?;
    let mut socks = socks_connect(fixture.client.local_addr, echo_addr).await?;

    socks.write_all(b"maverick-server-padding").await?;
    let mut echoed = [0u8; 23];
    socks.read_exact(&mut echoed).await?;
    assert_eq!(&echoed, b"maverick-server-padding");

    let metrics_addr = fixture
        .server
        .metrics_addr
        .context("missing metrics listener")?;
    let metrics = fetch_metrics(metrics_addr).await?;
    assert!(metric_value(&metrics, "shaping_padding_frames")? > 0);
    assert!(metric_value(&metrics, "shaping_padding_bytes")? > 0);

    fixture.shutdown().await?;
    Ok(())
}

#[tokio::test]
async fn server_side_runtime_cover_traffic_metrics() -> Result<()> {
    let shaping = ShapingConfig {
        enabled: true,
        max_padding_bytes_per_frame: 32,
        max_overhead_ratio: 0.5,
        max_delay_ms: 1,
        max_batch_bytes: 128,
        cover_traffic: true,
        cover_traffic_operator_approved: true,
        cover_traffic_window_ms: 1_000,
    };
    let fixture = MaverickHarness::start_with_options(HarnessOptions {
        metrics: true,
        server_shaping: Some(shaping),
        ..HarnessOptions::default()
    })
    .await?;
    let echo_addr = start_echo_server().await?;
    let mut socks = socks_connect(fixture.client.local_addr, echo_addr).await?;

    socks.write_all(b"maverick-cover-server").await?;
    let mut echoed = [0u8; 21];
    socks.read_exact(&mut echoed).await?;
    assert_eq!(&echoed, b"maverick-cover-server");

    let metrics_addr = fixture
        .server
        .metrics_addr
        .context("missing metrics listener")?;
    let metrics = fetch_metrics(metrics_addr).await?;
    assert!(metric_value(&metrics, "shaping_padding_frames")? > 0);
    assert!(metric_value(&metrics, "shaping_padding_bytes")? > 0);
    assert!(metric_value(&metrics, "cover_traffic_padding_frames")? > 0);
    assert!(metric_value(&metrics, "cover_traffic_padding_bytes")? > 0);

    fixture.shutdown().await?;
    Ok(())
}

#[tokio::test]
async fn bad_auth_returns_fallback_not_protocol_error() -> Result<()> {
    let fixture = MaverickHarness::start().await?;
    let mut bad = fixture.client_config();
    bad.server.secret = SecretString::generate();

    let body = tunnel_attempt_body(&bad, None).await?;
    assert_fallback_body(&body);

    fixture.shutdown().await?;
    Ok(())
}

#[tokio::test]
async fn active_probe_h2_rejections_match_same_path_static_fallback_shape() -> Result<()> {
    let fixture = MaverickHarness::start().await?;
    let config = fixture.client_config();
    let ordinary = h2_request_shape(
        &config,
        Method::GET,
        config.server.tunnel_path.as_str(),
        None,
    )
    .await?;

    let mut bad = config.clone();
    bad.server.secret = SecretString::generate();
    let bad_hello = ClientHello::new(
        bad.server.credential_id.clone(),
        &bad.server.secret,
        &bad.server.tunnel_path,
        bad.mode,
        0,
    )?
    .encode();
    let bad_auth = h2_request_shape(
        &bad,
        Method::POST,
        bad.server.tunnel_path.as_str(),
        Some(bad_hello),
    )
    .await?;
    assert_eq!(bad_auth, ordinary);

    let malformed = h2_request_shape(
        &config,
        Method::POST,
        config.server.tunnel_path.as_str(),
        Some(vec![0x00]),
    )
    .await?;
    assert_eq!(malformed, ordinary);

    fixture.shutdown().await?;
    Ok(())
}

#[tokio::test]
async fn active_probe_h2_rejections_match_reverse_proxy_fallback_shape() -> Result<()> {
    let fallback_addr = start_repeating_fallback(b"captured fallback").await?;
    let fixture = MaverickHarness::start_with_options(HarnessOptions {
        fallback: Some(FallbackConfig::ReverseProxy {
            upstream: format!("http://{fallback_addr}/mirror"),
        }),
        ..HarnessOptions::default()
    })
    .await?;
    let config = fixture.client_config();
    let ordinary = h2_request_shape(&config, Method::GET, "/", None).await?;

    let mut bad = config.clone();
    bad.server.secret = SecretString::generate();
    let bad_hello = ClientHello::new(
        bad.server.credential_id.clone(),
        &bad.server.secret,
        &bad.server.tunnel_path,
        bad.mode,
        0,
    )?
    .encode();
    let bad_auth = h2_request_shape(
        &bad,
        Method::POST,
        bad.server.tunnel_path.as_str(),
        Some(bad_hello),
    )
    .await?;
    assert_eq!(bad_auth, ordinary);

    let malformed = h2_request_shape(
        &config,
        Method::POST,
        config.server.tunnel_path.as_str(),
        Some(vec![0x00]),
    )
    .await?;
    assert_eq!(malformed, ordinary);

    fixture.shutdown().await?;
    Ok(())
}

#[tokio::test]
async fn bad_auth_reverse_proxy_fallback_preserves_path_query_and_available_body() -> Result<()> {
    let (fallback_addr, request_line_rx) = start_capture_fallback().await?;
    let fixture = MaverickHarness::start_with_options(HarnessOptions {
        fallback: Some(FallbackConfig::ReverseProxy {
            upstream: format!("http://{fallback_addr}/mirror"),
        }),
        ..HarnessOptions::default()
    })
    .await?;
    let mut bad = fixture.client_config();
    bad.server.secret = SecretString::generate();

    let body = tunnel_attempt_body_at(&bad, "/assets/upload?case=bad-auth", None).await?;
    assert_fallback_body(&body);
    let (request_line, body_len, declared_body_len) =
        timeout(Duration::from_secs(2), request_line_rx).await??;
    assert_eq!(
        request_line,
        "POST /mirror/assets/upload?case=bad-auth HTTP/1.1"
    );
    assert!(body_len > 0);
    assert_eq!(body_len, declared_body_len);

    fixture.shutdown().await?;
    Ok(())
}

#[tokio::test]
async fn malformed_client_hello_returns_fallback_not_protocol_error() -> Result<()> {
    let fixture = MaverickHarness::start().await?;
    let cfg = fixture.client_config();

    let body = tunnel_attempt_body(&cfg, Some(vec![0x00])).await?;
    assert_fallback_body(&body);

    fixture.shutdown().await?;
    Ok(())
}

#[tokio::test]
async fn previous_credential_inside_rotation_window_authenticates() -> Result<()> {
    let previous_secret = SecretString::generate();
    let previous_id = "u_test_previous";
    let fixture = MaverickHarness::start_with_options(HarnessOptions {
        previous_credentials: vec![previous_credential(
            previous_id,
            previous_secret.clone(),
            -60,
            3_600,
        )?],
        ..HarnessOptions::default()
    })
    .await?;
    let mut cfg = fixture.client_config();
    cfg.server.credential_id = previous_id.into();
    cfg.server.secret = previous_secret;

    let body = tunnel_attempt_body(&cfg, None).await?;
    assert!(!String::from_utf8_lossy(&body).contains("Maverick"));

    fixture.shutdown().await?;
    Ok(())
}

#[tokio::test]
async fn h2_tunnel_authenticates_when_channel_binding_is_required() -> Result<()> {
    let fixture = MaverickHarness::start_with_options(HarnessOptions {
        auth_channel_binding_require: true,
        ..HarnessOptions::default()
    })
    .await?;

    maverick_client::tunnel::open(&fixture.client_config()).await?;

    fixture.shutdown().await?;
    Ok(())
}

#[tokio::test]
async fn previous_credential_after_rotation_window_returns_fallback() -> Result<()> {
    let previous_secret = SecretString::generate();
    let previous_id = "u_test_previous";
    let fixture = MaverickHarness::start_with_options(HarnessOptions {
        previous_credentials: vec![previous_credential(
            previous_id,
            previous_secret.clone(),
            -3_600,
            -60,
        )?],
        ..HarnessOptions::default()
    })
    .await?;
    let mut cfg = fixture.client_config();
    cfg.server.credential_id = previous_id.into();
    cfg.server.secret = previous_secret;

    let body = tunnel_attempt_body(&cfg, None).await?;
    assert_fallback_body(&body);

    fixture.shutdown().await?;
    Ok(())
}

#[tokio::test]
async fn client_auto_switches_to_next_credential_after_not_before() -> Result<()> {
    let fixture = MaverickHarness::start().await?;
    let current = fixture.client_config();
    let mut cfg = current.clone();
    cfg.server.credential_id = "u_test_previous_local".into();
    cfg.server.secret = SecretString::generate();
    cfg.auth.rotation = ClientCredentialRotationConfig {
        next_credential_id: Some(current.server.credential_id.clone()),
        auto_switch: true,
        next: Some(ClientNextCredentialConfig {
            id: current.server.credential_id.clone(),
            secret: current.server.secret.clone(),
            not_before: rfc3339_offset(-60)?,
        }),
        ..ClientCredentialRotationConfig::default()
    };

    maverick_client::tunnel::open(&cfg).await?;

    fixture.shutdown().await?;
    Ok(())
}

#[tokio::test]
async fn client_keeps_active_credential_before_next_not_before() -> Result<()> {
    let fixture = MaverickHarness::start().await?;
    let current = fixture.client_config();
    let mut cfg = current.clone();
    cfg.server.credential_id = "u_test_previous_local".into();
    cfg.server.secret = SecretString::generate();
    cfg.auth.rotation = ClientCredentialRotationConfig {
        next_credential_id: Some(current.server.credential_id.clone()),
        auto_switch: true,
        next: Some(ClientNextCredentialConfig {
            id: current.server.credential_id.clone(),
            secret: current.server.secret.clone(),
            not_before: rfc3339_offset(3_600)?,
        }),
        ..ClientCredentialRotationConfig::default()
    };

    let result = maverick_client::tunnel::open(&cfg).await;
    assert!(result.is_err());

    fixture.shutdown().await?;
    Ok(())
}

#[tokio::test]
async fn replayed_client_hello_is_rejected_to_fallback() -> Result<()> {
    let fixture = MaverickHarness::start().await?;
    let cfg = fixture.client_config();
    let hello = ClientHello::new(
        cfg.server.credential_id.clone(),
        &cfg.server.secret,
        &cfg.server.tunnel_path,
        cfg.mode,
        0,
    )?;
    let encoded = hello.encode();

    let first = tunnel_attempt_body(&cfg, Some(encoded.clone())).await?;
    assert!(!String::from_utf8_lossy(&first).contains("Maverick"));

    let second = tunnel_attempt_body(&cfg, Some(encoded)).await?;
    assert_fallback_body(&second);

    fixture.shutdown().await?;
    Ok(())
}

#[tokio::test]
async fn h2_authenticated_stream_times_out_before_open_frame() -> Result<()> {
    let fixture = MaverickHarness::start_with_options(HarnessOptions {
        server_handshake_timeout_ms: Some(100),
        ..HarnessOptions::default()
    })
    .await?;
    let config = fixture.client_config();
    let sender = transport::connect(&config).await?;
    let mut h2 = match sender {
        transport::TunnelRequestSender::H2(h2) => h2,
        _ => anyhow::bail!("expected h2 transport"),
    };
    let request = Request::builder()
        .method("POST")
        .uri(config.server.tunnel_path.as_str())
        .header("content-type", "application/grpc")
        .header("te", "trailers")
        .body(())?;
    let (response_fut, mut send_stream) = h2.sender.send_request(request, false)?;
    let hello = ClientHello::new(
        config.server.credential_id.clone(),
        &config.server.secret,
        &config.server.tunnel_path,
        config.mode,
        0,
    )?
    .encode();
    send_stream.send_data(
        encode_grpc_frame(Frame::new(FrameType::ClientHello, 0, 0, hello), 65_536)?,
        false,
    )?;
    let response = response_fut.await?;
    let mut body = response.into_body();
    let started = Instant::now();
    let (mut response_bytes, trailers) =
        timeout(Duration::from_secs(2), collect_h2_response(&mut body)).await??;
    assert!(started.elapsed() < Duration::from_secs(1));
    assert_grpc_status_ok(&trailers);

    let mut frame_types = Vec::new();
    while let Some(frame) = decode_grpc_frame_from(&mut response_bytes, 65_536)? {
        frame_types.push(frame.frame_type);
    }
    assert!(response_bytes.is_empty());
    assert_eq!(frame_types, vec![FrameType::ServerHello, FrameType::Error]);

    fixture.shutdown().await?;
    Ok(())
}

#[tokio::test]
async fn h2_udp_explicit_close_flow_ends_with_grpc_ok_trailers() -> Result<()> {
    let fixture = MaverickHarness::start().await?;
    let config = fixture.client_config();
    let sender = transport::connect(&config).await?;
    let mut h2 = match sender {
        transport::TunnelRequestSender::H2(h2) => h2,
        _ => anyhow::bail!("expected h2 transport"),
    };
    let request = Request::builder()
        .method("POST")
        .uri(config.server.tunnel_path.as_str())
        .header("content-type", "application/grpc")
        .header("te", "trailers")
        .body(())?;
    let (response_fut, mut send_stream) = h2.sender.send_request(request, false)?;
    let hello = ClientHello::new(
        config.server.credential_id.clone(),
        &config.server.secret,
        &config.server.tunnel_path,
        config.mode,
        0,
    )?
    .encode();
    send_stream.send_data(
        encode_grpc_frame(Frame::new(FrameType::ClientHello, 0, 0, hello), 65_536)?,
        false,
    )?;
    send_stream.send_data(
        encode_grpc_frame(
            Frame::new(
                FrameType::OpenUdp,
                0,
                1,
                OpenUdpPayload::new(1_000).encode(),
            ),
            65_536,
        )?,
        false,
    )?;
    send_stream.send_data(
        encode_grpc_frame(Frame::new(FrameType::CloseFlow, 0, 1, Bytes::new()), 65_536)?,
        true,
    )?;

    let response = response_fut.await?;
    let mut body = response.into_body();
    let (mut response_bytes, trailers) =
        timeout(Duration::from_secs(2), collect_h2_response(&mut body)).await??;
    assert_grpc_status_ok(&trailers);

    let mut frame_types = Vec::new();
    while let Some(frame) = decode_grpc_frame_from(&mut response_bytes, 65_536)? {
        frame_types.push(frame.frame_type);
    }
    assert!(response_bytes.is_empty());
    assert_eq!(
        frame_types,
        vec![FrameType::ServerHello, FrameType::WindowUpdate]
    );

    fixture.shutdown().await?;
    Ok(())
}

#[tokio::test]
async fn h2_udp_bare_request_eof_resets_without_grpc_ok_trailers() -> Result<()> {
    let fixture = MaverickHarness::start().await?;
    let config = fixture.client_config();
    let sender = transport::connect(&config).await?;
    let mut h2 = match sender {
        transport::TunnelRequestSender::H2(h2) => h2,
        _ => anyhow::bail!("expected h2 transport"),
    };
    let request = Request::builder()
        .method("POST")
        .uri(config.server.tunnel_path.as_str())
        .header("content-type", "application/grpc")
        .header("te", "trailers")
        .body(())?;
    let (response_fut, mut send_stream) = h2.sender.send_request(request, false)?;
    let hello = ClientHello::new(
        config.server.credential_id.clone(),
        &config.server.secret,
        &config.server.tunnel_path,
        config.mode,
        0,
    )?
    .encode();
    send_stream.send_data(
        encode_grpc_frame(Frame::new(FrameType::ClientHello, 0, 0, hello), 65_536)?,
        false,
    )?;
    send_stream.send_data(
        encode_grpc_frame(
            Frame::new(
                FrameType::OpenUdp,
                0,
                1,
                OpenUdpPayload::new(1_000).encode(),
            ),
            65_536,
        )?,
        true,
    )?;

    let response = response_fut.await?;
    let mut body = response.into_body();
    let mut saw_reset = false;
    loop {
        match timeout(Duration::from_secs(2), body.data()).await? {
            Some(Ok(chunk)) => {
                body.flow_control().release_capacity(chunk.len())?;
            }
            Some(Err(_)) => {
                saw_reset = true;
                break;
            }
            None => break,
        }
    }
    assert!(
        saw_reset,
        "bare UDP request EOF must reset instead of sending grpc-status: 0"
    );

    fixture.shutdown().await?;
    Ok(())
}

fn previous_credential(
    id: &str,
    secret: SecretString,
    not_before_offset_secs: i64,
    not_after_offset_secs: i64,
) -> Result<PreviousCredentialConfig> {
    Ok(PreviousCredentialConfig {
        id: id.into(),
        secret,
        not_before: rfc3339_offset(not_before_offset_secs)?,
        not_after: rfc3339_offset(not_after_offset_secs)?,
    })
}

fn rfc3339_offset(offset_secs: i64) -> Result<String> {
    Ok((OffsetDateTime::now_utc() + TimeDuration::seconds(offset_secs)).format(&Rfc3339)?)
}

fn auth_v2_client_config(epoch: u64) -> ClientAuthConfig {
    ClientAuthConfig {
        channel_binding: Default::default(),
        v2: AuthV2Config {
            enabled: true,
            require: false,
            accepted_epochs: Vec::new(),
        },
        rotation: ClientCredentialRotationConfig {
            active_epoch: Some(epoch.to_string()),
            ..ClientCredentialRotationConfig::default()
        },
    }
}

fn auth_v2_hello(config: &ClientConfig, epoch: u64) -> Result<Vec<u8>> {
    Ok(ClientHelloV2::new(
        config.server.credential_id.as_bytes().to_vec(),
        &config.server.secret,
        epoch,
        &config.server.tunnel_path,
        config.mode,
        0,
        0,
    )?
    .encode()?)
}

#[tokio::test]
async fn dns_relay_roundtrip() -> Result<()> {
    let upstream = start_fake_dns_server().await?;
    let fixture = MaverickHarness::start_with_dns(Some(upstream)).await?;
    let dns_addr = fixture.client.dns_addr.context("missing DNS listener")?;

    let socket = UdpSocket::bind("127.0.0.1:0").await?;
    socket.send_to(b"example-query", dns_addr).await?;
    let mut buf = [0u8; 512];
    let (len, _) = socket.recv_from(&mut buf).await?;
    assert_eq!(&buf[..len], b"dns-response:example-query");

    fixture.shutdown().await?;
    Ok(())
}

#[tokio::test]
async fn server_user_flow_limit_rejects_dns_query_when_tcp_flow_is_active() -> Result<()> {
    let upstream = start_fake_dns_server().await?;
    let fixture = MaverickHarness::start_with_options(HarnessOptions {
        dns_upstream: Some(upstream),
        user_max_concurrent_flows: Some(1),
        ..HarnessOptions::default()
    })
    .await?;
    let hold_addr = start_hold_open_server().await?;
    let mut first = socks_connect(fixture.client.local_addr, hold_addr).await?;
    let dns_addr = fixture.client.dns_addr.context("missing DNS listener")?;

    let socket = UdpSocket::bind("127.0.0.1:0").await?;
    socket.send_to(b"blocked-dns-query", dns_addr).await?;
    let mut buf = [0u8; 512];
    let result = timeout(Duration::from_millis(500), socket.recv_from(&mut buf)).await;
    assert!(
        result.is_err(),
        "DNS query unexpectedly succeeded while user flow limit was exhausted"
    );

    first.shutdown().await?;
    fixture.shutdown().await?;
    Ok(())
}

#[tokio::test]
async fn metrics_endpoint_reports_loopback_counts() -> Result<()> {
    let fixture = MaverickHarness::start_with_features(None, true, false).await?;
    let metrics_addr = fixture
        .server
        .metrics_addr
        .context("missing metrics listener")?;
    assert!(metrics_addr.ip().is_loopback());

    let response = fetch_metrics(metrics_addr).await?;
    assert!(response.contains("\"authenticated_sessions\":0"));
    assert!(response.contains("\"fallback_requests\":0"));
    assert_eq!(metric_value(&response, "target_resolution_timeouts")?, 0);
    assert_eq!(metric_value(&response, "target_resolution_failures")?, 0);
    assert_eq!(metric_value(&response, "target_connect_timeouts")?, 0);
    assert_eq!(metric_value(&response, "target_connect_failures")?, 0);
    assert_eq!(
        metric_value(&response, "target_resolution_duration_ms_count")?,
        0
    );
    assert_eq!(
        metric_value(&response, "target_resolution_duration_ms_le_inf")?,
        0
    );
    assert_eq!(
        metric_value(&response, "target_connect_duration_ms_count")?,
        0
    );
    assert_eq!(
        metric_value(&response, "target_connect_duration_ms_le_inf")?,
        0
    );
    assert_eq!(metric_value(&response, "h2_stream_resets")?, 0);
    assert_eq!(metric_value(&response, "h2_send_stalls")?, 0);
    assert_eq!(metric_value(&response, "active_flows")?, 0);
    assert_eq!(metric_value(&response, "active_connections")?, 0);
    assert_eq!(metric_value(&response, "connection_limit_rejections")?, 0);
    assert_eq!(
        metric_value(&response, "source_connection_limit_rejections")?,
        0
    );
    assert_eq!(metric_value(&response, "active_pre_auth")?, 0);
    assert_eq!(metric_value(&response, "active_fallbacks")?, 0);
    assert_eq!(metric_value(&response, "fallback_overload_rejections")?, 0);
    assert_eq!(metric_value(&response, "shaping_padding_frames")?, 0);
    assert_eq!(metric_value(&response, "shaping_padding_bytes")?, 0);

    fixture.shutdown().await?;
    Ok(())
}

#[tokio::test]
async fn metrics_endpoint_reports_active_flow_pressure() -> Result<()> {
    let fixture = MaverickHarness::start_with_features(None, true, false).await?;
    let hold_addr = start_hold_open_server().await?;
    let metrics_addr = fixture
        .server
        .metrics_addr
        .context("missing metrics listener")?;

    let mut first = socks_connect(fixture.client.local_addr, hold_addr).await?;
    let response = wait_for_metric(metrics_addr, "active_flows", 1).await?;

    assert_eq!(metric_value(&response, "active_flows")?, 1);
    assert_eq!(metric_value(&response, "tcp_flows")?, 1);
    assert_eq!(
        metric_value(&response, "target_resolution_duration_ms_count")?,
        1
    );
    assert_eq!(
        metric_value(&response, "target_resolution_duration_ms_le_inf")?,
        1
    );
    assert_eq!(
        metric_value(&response, "target_connect_duration_ms_count")?,
        1
    );
    assert_eq!(
        metric_value(&response, "target_connect_duration_ms_le_inf")?,
        1
    );

    first.shutdown().await?;
    fixture.shutdown().await?;
    Ok(())
}

#[tokio::test]
async fn http_connect_relay_roundtrip() -> Result<()> {
    let fixture = MaverickHarness::start_with_features(None, false, true).await?;
    let echo_addr = start_echo_server().await?;
    let http_addr = fixture
        .client
        .http_connect_addr
        .context("missing HTTP CONNECT listener")?;
    let mut stream = TcpStream::connect(http_addr).await?;
    stream
        .write_all(
            format!(
                "CONNECT 127.0.0.1:{} HTTP/1.1\r\nHost: 127.0.0.1:{}\r\n\r\nhttp-connect",
                echo_addr.port(),
                echo_addr.port()
            )
            .as_bytes(),
        )
        .await?;
    let mut response = Vec::new();
    let mut byte = [0u8; 1];
    while !response.ends_with(b"\r\n\r\n") {
        stream.read_exact(&mut byte).await?;
        response.push(byte[0]);
    }
    assert!(String::from_utf8(response)?.starts_with("HTTP/1.1 200"));

    let mut echoed = [0u8; 12];
    stream.read_exact(&mut echoed).await?;
    assert_eq!(&echoed, b"http-connect");

    fixture.shutdown().await?;
    Ok(())
}

async fn run_single_socks_roundtrip(
    socks_addr: SocketAddr,
    echo_addr: SocketAddr,
    payload: &[u8],
) -> Result<()> {
    let mut socks = socks_connect(socks_addr, echo_addr).await?;
    socks.write_all(payload).await?;
    let mut echoed = vec![0u8; payload.len()];
    socks.read_exact(&mut echoed).await?;
    anyhow::ensure!(echoed == payload, "echo payload mismatch");
    socks.shutdown().await?;
    Ok(())
}

async fn start_stallable_first_connection_proxy(
    upstream_addr: SocketAddr,
) -> Result<(SocketAddr, watch::Sender<bool>, Arc<Notify>)> {
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let proxy_addr = listener.local_addr()?;
    let (stall_tx, stall_rx) = watch::channel(false);
    let first_stalled = Arc::new(Notify::new());
    let proxy_first_stalled = Arc::clone(&first_stalled);
    tokio::spawn(async move {
        let mut first_connection = true;
        while let Ok((mut client, _)) = listener.accept().await {
            let Ok(mut upstream) = TcpStream::connect(upstream_addr).await else {
                continue;
            };
            if first_connection {
                first_connection = false;
                let mut stall_rx = stall_rx.clone();
                let first_stalled = Arc::clone(&proxy_first_stalled);
                tokio::spawn(async move {
                    let stalled = {
                        let copy = tokio::io::copy_bidirectional(&mut client, &mut upstream);
                        tokio::pin!(copy);
                        tokio::select! {
                            _ = &mut copy => false,
                            changed = async {
                                while !*stall_rx.borrow() {
                                    stall_rx.changed().await?;
                                }
                                Result::<()>::Ok(())
                            } => changed.is_ok(),
                        }
                    };
                    if stalled {
                        first_stalled.notify_one();
                        let _client = client;
                        let _upstream = upstream;
                        std::future::pending::<()>().await;
                    }
                });
            } else {
                tokio::spawn(async move {
                    let _ = tokio::io::copy_bidirectional(&mut client, &mut upstream).await;
                });
            }
        }
    });
    Ok((proxy_addr, stall_tx, first_stalled))
}

#[tokio::test]
async fn concurrent_tcp_relay_roundtrips() -> Result<()> {
    let fixture = MaverickHarness::start().await?;
    let echo_addr = start_echo_server().await?;
    run_concurrent_socks_roundtrips(fixture.client.local_addr, echo_addr, "h2").await?;
    let snapshot = wait_for_pool_snapshot(&fixture.client, |snapshot| {
        snapshot.streams_opened == 16 && snapshot.active_streams == 0
    })
    .await?;
    assert_eq!(snapshot.connections_created, 1);
    assert_eq!(snapshot.streams_opened, 16);
    assert_eq!(snapshot.streams_reused, 15);
    assert_eq!(snapshot.reconnects, 0);
    assert_eq!(snapshot.active_streams, 0);
    assert!(snapshot.cached_connection);
    fixture.shutdown().await?;
    Ok(())
}

#[tokio::test]
async fn h2_pool_is_shared_across_local_frontends() -> Result<()> {
    let upstream = start_fake_dns_server().await?;
    let fixture = MaverickHarness::start_with_options(HarnessOptions {
        dns_upstream: Some(upstream),
        http_connect: true,
        ..HarnessOptions::default()
    })
    .await?;
    let echo_addr = start_echo_server().await?;

    run_single_socks_roundtrip(fixture.client.local_addr, echo_addr, b"pool-socks").await?;

    let dns_addr = fixture.client.dns_addr.context("missing DNS listener")?;
    let dns_socket = UdpSocket::bind("127.0.0.1:0").await?;
    dns_socket.send_to(b"pool-dns", dns_addr).await?;
    let mut dns_response = [0u8; 64];
    let (dns_len, _) = dns_socket.recv_from(&mut dns_response).await?;
    assert_eq!(&dns_response[..dns_len], b"dns-response:pool-dns");

    let http_addr = fixture
        .client
        .http_connect_addr
        .context("missing HTTP CONNECT listener")?;
    let mut http = TcpStream::connect(http_addr).await?;
    http.write_all(
        format!(
            "CONNECT 127.0.0.1:{} HTTP/1.1\r\nHost: 127.0.0.1:{}\r\n\r\npool-http",
            echo_addr.port(),
            echo_addr.port()
        )
        .as_bytes(),
    )
    .await?;
    let mut headers = Vec::new();
    let mut byte = [0u8; 1];
    while !headers.ends_with(b"\r\n\r\n") {
        http.read_exact(&mut byte).await?;
        headers.push(byte[0]);
    }
    assert!(String::from_utf8(headers)?.starts_with("HTTP/1.1 200"));
    let mut echoed = [0u8; 9];
    http.read_exact(&mut echoed).await?;
    assert_eq!(&echoed, b"pool-http");
    http.shutdown().await?;

    let snapshot = wait_for_pool_snapshot(&fixture.client, |snapshot| {
        snapshot.streams_opened == 3 && snapshot.active_streams == 0
    })
    .await?;
    assert_eq!(snapshot.connections_created, 1);
    assert_eq!(snapshot.streams_reused, 2);
    assert_eq!(snapshot.reconnects, 0);

    fixture.shutdown().await?;
    Ok(())
}

#[tokio::test]
async fn h2_pool_reconnects_after_server_closes_idle_connection() -> Result<()> {
    let fixture = MaverickHarness::start_with_options(HarnessOptions {
        metrics: true,
        client_idle_timeout_secs: Some(30),
        server_idle_timeout_secs: Some(1),
        ..HarnessOptions::default()
    })
    .await?;
    let echo_addr = start_echo_server().await?;
    let metrics_addr = fixture
        .server
        .metrics_addr
        .context("missing metrics listener")?;

    run_single_socks_roundtrip(fixture.client.local_addr, echo_addr, b"before-close").await?;
    wait_for_pool_snapshot(&fixture.client, |snapshot| snapshot.active_streams == 0).await?;
    wait_for_metric_value(metrics_addr, "active_connections", 0).await?;

    run_single_socks_roundtrip(fixture.client.local_addr, echo_addr, b"after-close").await?;
    let snapshot = wait_for_pool_snapshot(&fixture.client, |snapshot| {
        snapshot.connections_created == 2 && snapshot.active_streams == 0
    })
    .await?;
    assert_eq!(snapshot.reconnects, 1);
    assert!(snapshot.closed_retirements + snapshot.readiness_failures >= 1);

    fixture.shutdown().await?;
    Ok(())
}

#[tokio::test]
async fn h2_pool_retires_idle_client_connection() -> Result<()> {
    let fixture = MaverickHarness::start_with_options(HarnessOptions {
        client_idle_timeout_secs: Some(1),
        server_idle_timeout_secs: Some(30),
        ..HarnessOptions::default()
    })
    .await?;
    let echo_addr = start_echo_server().await?;

    run_single_socks_roundtrip(fixture.client.local_addr, echo_addr, b"before-retire").await?;
    let retired = wait_for_pool_snapshot(&fixture.client, |snapshot| {
        snapshot.idle_retirements == 1 && !snapshot.cached_connection
    })
    .await?;
    assert_eq!(retired.connections_created, 1);

    run_single_socks_roundtrip(fixture.client.local_addr, echo_addr, b"after-retire").await?;
    let snapshot = wait_for_pool_snapshot(&fixture.client, |snapshot| {
        snapshot.connections_created == 2 && snapshot.active_streams == 0
    })
    .await?;
    assert_eq!(snapshot.reconnects, 1);
    assert_eq!(snapshot.idle_retirements, 1);

    fixture.shutdown().await?;
    Ok(())
}

#[tokio::test]
async fn h2_pool_capacity_timeout_keeps_healthy_connection() -> Result<()> {
    let fixture = MaverickHarness::start_with_options(HarnessOptions {
        client_max_concurrent_flows: Some(2),
        client_connect_timeout_ms: Some(250),
        server_h2_max_concurrent_streams: Some(1),
        ..HarnessOptions::default()
    })
    .await?;
    let hold_addr = start_hold_open_server().await?;
    let mut first = socks_connect(fixture.client.local_addr, hold_addr).await?;

    let second = TcpStream::connect(fixture.client.local_addr).await?;
    expect_second_socks_flow_rejected(second, hold_addr).await?;
    let timed_out = fixture.client.h2_connection_pool_snapshot();
    assert_eq!(timed_out.connections_created, 1);
    assert_eq!(timed_out.streams_opened, 2);
    assert_eq!(timed_out.streams_reused, 1);
    assert_eq!(timed_out.readiness_failures, 0);
    assert_eq!(timed_out.stream_open_failures, 0);
    assert_eq!(timed_out.handshake_timeouts, 1);
    assert_eq!(timed_out.timeout_retirements, 0);
    assert_eq!(timed_out.timeout_recoveries, 0);
    assert_eq!(timed_out.active_streams, 1);

    first.shutdown().await?;
    drop(first);
    wait_for_pool_snapshot(&fixture.client, |snapshot| snapshot.active_streams == 0).await?;

    let echo_addr = start_echo_server().await?;
    run_single_socks_roundtrip(fixture.client.local_addr, echo_addr, b"after-capacity").await?;
    let snapshot = wait_for_pool_snapshot(&fixture.client, |snapshot| {
        snapshot.streams_opened == 3 && snapshot.active_streams == 0
    })
    .await?;
    assert_eq!(snapshot.connections_created, 1);
    assert_eq!(snapshot.streams_reused, 2);
    assert_eq!(snapshot.reconnects, 0);
    assert_eq!(snapshot.readiness_failures, 0);
    assert_eq!(snapshot.stream_open_failures, 0);
    assert_eq!(snapshot.handshake_timeouts, 1);
    assert_eq!(snapshot.timeout_retirements, 0);
    assert_eq!(snapshot.timeout_recoveries, 0);

    fixture.shutdown().await?;
    Ok(())
}

#[tokio::test]
async fn shared_h2_authentication_stall_has_one_category_across_tcp_entry_points() -> Result<()> {
    use maverick_client::{
        connector::{ProxyConnector, TargetAddr},
        diagnostics::OpenFailure,
    };
    let fixture = MaverickHarness::start_with_features(None, false, true).await?;
    let target = start_hold_open_server().await?;
    let mut config = fixture.client_config();
    config.advanced.connect_timeout_ms = 350;
    let (proxy, stall, stalled) =
        start_stallable_first_connection_proxy(fixture.server.local_addr).await?;
    config.server.address = proxy.to_string();
    let client = maverick_client::start_client(config.clone()).await?;
    // One real admitted stream keeps this generation shared. Only an
    // unshared stale connection is eligible for a retry.
    let held = socks_connect(client.local_addr, target).await?;
    stall.send(true)?;
    timeout(Duration::from_secs(2), stalled.notified()).await?;
    let mut socks = TcpStream::connect(client.local_addr).await?;
    timeout(Duration::from_secs(2), async {
        socks.write_all(&[5, 1, 0]).await?;
        let mut greeting = [0; 2];
        socks.read_exact(&mut greeting).await?;
        assert_eq!(greeting, [5, 0]);
        let mut req = vec![5, 1, 0, 1, 127, 0, 0, 1];
        req.extend_from_slice(&target.port().to_be_bytes());
        socks.write_all(&req).await?;
        let mut reply = [0; 10];
        socks.read_exact(&mut reply).await?;
        assert_eq!(&reply[..4], &[5, 1, 0, 1]);
        assert_eq!(
            client.connection_snapshot().last_tcp_failure,
            Some(OpenFailure::HandshakeTimeout)
        );
        // Open the local HTTP connection only when ready to send its header.
        let mut http =
            TcpStream::connect(client.http_connect_addr.context("HTTP listener")?).await?;
        http.write_all(format!("CONNECT {target} HTTP/1.1\r\nHost: {target}\r\n\r\n").as_bytes())
            .await?;
        let mut response = Vec::new();
        (&mut http).take(1024).read_to_end(&mut response).await?;
        assert!(response.starts_with(b"HTTP/1.1 504 "));
        let snapshot = client.connection_snapshot();
        assert_eq!(snapshot.tcp_h2, 1);
        assert_eq!(snapshot.tcp_open_failures, 2);
        assert_eq!(
            snapshot.last_tcp_failure,
            Some(OpenFailure::HandshakeTimeout)
        );
        Ok::<_, anyhow::Error>(())
    })
    .await
    .context("SOCKS or HTTP exceeded setup budget")??;
    drop(held);
    client.shutdown().await?;

    let (proxy, stall, stalled) =
        start_stallable_first_connection_proxy(fixture.server.local_addr).await?;
    config.server.address = proxy.to_string();
    let sdk = ProxyConnector::new(config)?;
    let open = || {
        sdk.connect_tcp(
            TargetAddr::Ipv4(std::net::Ipv4Addr::LOCALHOST),
            target.port(),
        )
    };
    let active = open().await?;
    stall.send(true)?;
    timeout(Duration::from_secs(2), stalled.notified()).await?;
    let error = timeout(Duration::from_secs(2), open())
        .await?
        .err()
        .context("SDK open succeeded during stall")?;
    assert_eq!(OpenFailure::classify(&error), OpenFailure::HandshakeTimeout);
    assert_eq!(
        sdk.connection_snapshot().last_tcp_failure,
        Some(OpenFailure::HandshakeTimeout)
    );
    drop(active);
    sdk.close();
    fixture.shutdown().await
}

#[tokio::test]
async fn h2_pool_recovers_once_after_unshared_tunnel_handshake_timeout() -> Result<()> {
    let fixture = MaverickHarness::start().await?;
    let (proxy_addr, stall_tx, first_stalled) =
        start_stallable_first_connection_proxy(fixture.server.local_addr).await?;
    let mut client_config = fixture.client_config();
    client_config.local.socks5.listen = "127.0.0.1:0".parse()?;
    client_config.server.address = proxy_addr.to_string();
    client_config.advanced.connect_timeout_ms = 250;
    let client = maverick_client::start_client(client_config).await?;
    let echo_addr = start_echo_server().await?;

    run_single_socks_roundtrip(client.local_addr, echo_addr, b"before-stall").await?;
    wait_for_pool_snapshot(&client, |snapshot| {
        snapshot.connections_created == 1
            && snapshot.active_streams == 0
            && snapshot.cached_connection
    })
    .await?;

    stall_tx.send(true)?;
    timeout(Duration::from_secs(1), first_stalled.notified())
        .await
        .context("first proxy connection did not enter its deterministic stall")?;

    run_single_socks_roundtrip(client.local_addr, echo_addr, b"after-stall").await?;
    let recovered = wait_for_pool_snapshot(&client, |snapshot| {
        snapshot.connections_created == 2
            && snapshot.timeout_retirements == 1
            && snapshot.timeout_recoveries == 1
            && snapshot.active_streams == 0
    })
    .await?;
    assert_eq!(recovered.reconnects, 1);
    assert_eq!(recovered.handshake_timeouts, 1);
    assert_eq!(recovered.readiness_failures, 0);
    assert_eq!(recovered.stream_open_failures, 0);

    client.shutdown().await?;
    fixture.shutdown().await?;
    Ok(())
}

#[tokio::test]
async fn h2_pool_does_not_retry_authentication_failure() -> Result<()> {
    let fixture = MaverickHarness::start().await?;
    let mut bad_config = fixture.client_config();
    bad_config.local.socks5.listen = "127.0.0.1:0".parse()?;
    bad_config.server.secret = SecretString::generate();
    let bad_client = maverick_client::start_client(bad_config).await?;
    let echo_addr = start_echo_server().await?;

    let stream = TcpStream::connect(bad_client.local_addr).await?;
    expect_second_socks_flow_rejected(stream, echo_addr).await?;
    let snapshot = wait_for_pool_snapshot(&bad_client, |snapshot| {
        snapshot.streams_opened == 1 && snapshot.active_streams == 0
    })
    .await?;
    assert_eq!(snapshot.connections_created, 1);
    assert_eq!(snapshot.reconnects, 0);
    assert_eq!(snapshot.readiness_failures, 0);
    assert_eq!(snapshot.stream_open_failures, 0);
    assert_eq!(snapshot.handshake_timeouts, 0);

    bad_client.shutdown().await?;
    fixture.shutdown().await?;
    Ok(())
}

#[cfg(feature = "browser-tls")]
#[tokio::test]
async fn browser_tls_h2_pool_uses_channel_binding() -> Result<()> {
    let fixture = MaverickHarness::start_with_options(HarnessOptions {
        auth_channel_binding_require: true,
        client_tls_fingerprint: Some(TlsFingerprintMode::BrowserMimic),
        ..HarnessOptions::default()
    })
    .await?;
    let echo_addr = start_echo_server().await?;

    run_single_socks_roundtrip(
        fixture.client.local_addr,
        echo_addr,
        b"browser-channel-binding",
    )
    .await?;
    let snapshot = wait_for_pool_snapshot(&fixture.client, |snapshot| {
        snapshot.streams_opened == 1 && snapshot.active_streams == 0
    })
    .await?;
    assert_eq!(snapshot.connections_created, 1);
    assert_eq!(snapshot.reconnects, 0);

    fixture.shutdown().await?;
    Ok(())
}

async fn open_socks_udp(socks: SocketAddr) -> Result<(TcpStream, SocketAddr)> {
    let mut control = TcpStream::connect(socks).await?;

    control.write_all(&[0x05, 1, 0x00]).await?;
    let mut method_reply = [0u8; 2];
    control.read_exact(&mut method_reply).await?;
    assert_eq!(method_reply, [0x05, 0x00]);

    control
        .write_all(&[0x05, 0x03, 0x00, 0x01, 0, 0, 0, 0, 0, 0])
        .await?;
    let mut associate_reply = [0u8; 10];
    control.read_exact(&mut associate_reply).await?;
    assert_eq!(associate_reply[1], 0x00);
    let udp_port = u16::from_be_bytes([associate_reply[8], associate_reply[9]]);
    let udp_bind = SocketAddr::from(([127, 0, 0, 1], udp_port));
    Ok((control, udp_bind))
}

#[tokio::test]
async fn socks_control_close_cancels_upstream_legacy_udp() -> Result<()> {
    let fixture = MaverickHarness::start_with_options(HarnessOptions {
        client_max_concurrent_flows: Some(1),
        user_max_concurrent_flows: Some(1),
        metrics: true,
        ..HarnessOptions::default()
    })
    .await?;
    let metrics = fixture.server.metrics_addr.context("missing metrics")?;
    let socks = fixture.client.local_addr;
    timeout(Duration::from_secs(5), async {
        let upstream = UdpSocket::bind("127.0.0.1:0").await?;
        let app = UdpSocket::bind("127.0.0.1:0").await?;
        let (control, relay) = open_socks_udp(socks).await?;
        let mut packet = vec![0, 0, 0, 1, 127, 0, 0, 1];
        packet.extend_from_slice(&upstream.local_addr()?.port().to_be_bytes());
        packet.extend_from_slice(b"pending");
        app.send_to(&packet, relay).await?;
        let mut buf = [0; 32];
        let (len, _) = upstream.recv_from(&mut buf).await?;
        assert_eq!(&buf[..len], b"pending");
        let active = fetch_metrics(metrics).await?;
        assert_eq!(metric_value(&active, "active_flows")?, 1);
        drop(control);
        wait_for_datagram_reset(metrics).await?;

        run_single_socks_roundtrip(socks, start_echo_server().await?, b"next").await?;
        let pool = wait_for_pool_snapshot(&fixture.client, |p| p.active_streams == 0).await?;
        assert_eq!(pool.connections_created, 1);
        assert_eq!(pool.streams_reused, 1);
        let after = wait_for_metric_value(metrics, "active_flows", 0).await?;
        assert_eq!(metric_value(&after, "flow_limit_rejections")?, 0);
        Result::<()>::Ok(())
    })
    .await??;
    fixture.shutdown().await
}

#[tokio::test]
async fn socks5_udp_associate_roundtrip() -> Result<()> {
    let fixture = MaverickHarness::start().await?;
    let udp_echo_addr = start_udp_echo_server().await?;
    let (_control, udp_bind) = open_socks_udp(fixture.client.local_addr).await?;

    let udp = UdpSocket::bind("127.0.0.1:0").await?;
    let mut datagram = vec![0x00, 0x00, 0x00, 0x01, 127, 0, 0, 1];
    datagram.extend_from_slice(&udp_echo_addr.port().to_be_bytes());
    datagram.extend_from_slice(b"udp-echo");
    udp.send_to(&datagram, udp_bind).await?;

    let mut response = [0u8; 1024];
    let (len, _) = timeout(Duration::from_secs(5), udp.recv_from(&mut response)).await??;
    assert_eq!(&response[..4], &[0x00, 0x00, 0x00, 0x01]);
    assert_eq!(&response[len - 8..len], b"udp-echo");

    // Only a malformed message from the bound application belongs to
    // this association. Follow both inputs with a new, distinct reply.
    let other = UdpSocket::bind("127.0.0.1:0").await?;
    other.send_to(b"x", udp_bind).await?;
    udp.send_to(b"y", udp_bind).await?;
    datagram.extend_from_slice(b"-again");
    udp.send_to(&datagram, udp_bind).await?;
    let (len, _) = timeout(Duration::from_secs(5), udp.recv_from(&mut response)).await??;
    assert!(response[..len].ends_with(b"udp-echo-again"));
    assert_eq!(fixture.client.connection_snapshot().local.udp_invalid, 1);

    fixture.shutdown().await?;
    Ok(())
}

#[tokio::test]
async fn server_user_flow_limit_rejects_udp_association_when_tcp_flow_is_active() -> Result<()> {
    let fixture = MaverickHarness::start_with_user_flow_limit(1).await?;
    let hold_addr = start_hold_open_server().await?;

    let mut first = socks_connect(fixture.client.local_addr, hold_addr).await?;
    let result = timeout(
        Duration::from_secs(2),
        UdpAssociation::open(&fixture.client_config()),
    )
    .await?;
    assert!(
        result.is_err(),
        "UDP association unexpectedly opened while user flow limit was exhausted"
    );

    first.shutdown().await?;
    fixture.shutdown().await?;
    Ok(())
}

async fn run_concurrent_socks_roundtrips(
    socks_addr: SocketAddr,
    echo_addr: SocketAddr,
    label: &'static str,
) -> Result<()> {
    let mut tasks = Vec::new();
    for idx in 0..16 {
        tasks.push(tokio::spawn(async move {
            let payload = format!("maverick-{label}-{idx:02}");
            let mut socks = socks_connect(socks_addr, echo_addr).await?;
            socks.write_all(payload.as_bytes()).await?;
            let mut echoed = vec![0u8; payload.len()];
            socks.read_exact(&mut echoed).await?;
            anyhow::ensure!(echoed == payload.as_bytes(), "echo payload mismatch");
            Result::<()>::Ok(())
        }));
    }
    for task in tasks {
        task.await??;
    }
    Ok(())
}

#[tokio::test]
async fn socks5_udp_associate_reuses_single_tunnel_flow() -> Result<()> {
    let fixture = MaverickHarness::start_with_features(None, true, false).await?;
    let udp_echo_addr = start_udp_echo_server().await?;
    let (_control, udp_bind) = open_socks_udp(fixture.client.local_addr).await?;
    let udp = UdpSocket::bind("127.0.0.1:0").await?;

    for payload in [b"udp-one".as_slice(), b"udp-two".as_slice()] {
        let mut datagram = vec![0x00, 0x00, 0x00, 0x01, 127, 0, 0, 1];
        datagram.extend_from_slice(&udp_echo_addr.port().to_be_bytes());
        datagram.extend_from_slice(payload);
        udp.send_to(&datagram, udp_bind).await?;

        let mut response = [0u8; 1024];
        let (len, _) = timeout(Duration::from_secs(5), udp.recv_from(&mut response)).await??;
        assert_eq!(&response[..4], &[0x00, 0x00, 0x00, 0x01]);
        assert_eq!(&response[len - payload.len()..len], payload);
    }

    let pool = fixture.client.h2_connection_pool_snapshot();
    assert_eq!(pool.connections_created, 1);
    assert_eq!(pool.streams_opened, 1);
    assert_eq!(pool.streams_reused, 0);
    assert_eq!(pool.active_streams, 1);

    let metrics_addr = fixture
        .server
        .metrics_addr
        .context("missing metrics listener")?;
    let response = fetch_metrics(metrics_addr).await?;
    assert!(response.contains("\"authenticated_sessions\":1"));

    fixture.shutdown().await?;
    Ok(())
}

#[tokio::test]
async fn cert_pin_accepts_expected_certificate_and_rejects_wrong_pin() -> Result<()> {
    let fixture = MaverickHarness::start().await?;
    let mut pinned = fixture.client_config();
    pinned.server.cert_pin = Some(fixture.cert_pin());
    let body = tunnel_attempt_body(&pinned, None).await?;
    assert!(!String::from_utf8_lossy(&body).contains("Maverick"));

    let mut wrong = fixture.client_config();
    wrong.server.cert_pin = Some(format!("sha256/{}", URL_SAFE_NO_PAD.encode([7u8; 32])));
    assert!(tunnel_attempt_body(&wrong, None).await.is_err());

    fixture.shutdown().await?;
    Ok(())
}

#[tokio::test]
async fn client_connect_timeout_covers_stalled_tls_handshake() -> Result<()> {
    let fixture = MaverickHarness::start().await?;
    let stalling_addr = start_stalling_tcp_server().await?;
    let mut config = fixture.client_config();
    config.server.address = stalling_addr.to_string();
    config.advanced.connect_timeout_ms = 50;

    let started = Instant::now();
    let result = timeout(Duration::from_secs(2), transport::connect(&config)).await?;
    assert!(result.is_err());
    assert!(started.elapsed() < Duration::from_secs(1));

    fixture.shutdown().await?;
    Ok(())
}

#[tokio::test]
async fn server_rejects_tls12_only_client() -> Result<()> {
    let fixture = MaverickHarness::start().await?;
    let config = fixture.client_config();
    let ca_path = config.server.ca_cert.as_ref().context("missing CA cert")?;
    let certs: Vec<CertificateDer<'static>> =
        CertificateDer::pem_file_iter(ca_path)?.collect::<std::result::Result<Vec<_>, _>>()?;
    let mut roots = RootCertStore::empty();
    let (added, _) = roots.add_parsable_certificates(certs);
    assert!(added > 0);
    let tls_config =
        rustls::ClientConfig::builder_with_protocol_versions(&[&rustls::version::TLS12])
            .with_root_certificates(roots)
            .with_no_client_auth();
    let connector = TlsConnector::from(Arc::new(tls_config));
    let tcp = TcpStream::connect(fixture.server.local_addr).await?;
    let server_name = ServerName::try_from("localhost".to_owned())?;

    let result = timeout(Duration::from_secs(2), connector.connect(server_name, tcp)).await?;
    assert!(
        result.is_err(),
        "TLS 1.2-only client unexpectedly connected"
    );

    fixture.shutdown().await?;
    Ok(())
}

#[tokio::test]
async fn disabled_user_returns_fallback_not_protocol_error() -> Result<()> {
    let fixture = MaverickHarness::start_with_options(HarnessOptions {
        user_enabled: false,
        ..HarnessOptions::default()
    })
    .await?;
    let body = tunnel_attempt_body(&fixture.client_config(), None).await?;
    assert_fallback_body(&body);

    fixture.shutdown().await?;
    Ok(())
}

#[tokio::test]
async fn per_user_flow_limit_rejects_second_tcp_flow() -> Result<()> {
    let fixture = MaverickHarness::start_with_user_flow_limit(1).await?;
    let hold_addr = start_hold_open_server().await?;

    let mut first = socks_connect(fixture.client.local_addr, hold_addr).await?;
    let mut second = TcpStream::connect(fixture.client.local_addr).await?;
    second.write_all(&[0x05, 1, 0x00]).await?;
    let mut method_reply = [0u8; 2];
    second.read_exact(&mut method_reply).await?;
    assert_eq!(method_reply, [0x05, 0x00]);
    let mut connect = vec![0x05, 0x01, 0x00, 0x01, 127, 0, 0, 1];
    connect.extend_from_slice(&hold_addr.port().to_be_bytes());
    second.write_all(&connect).await?;
    let mut connect_reply = [0u8; 10];
    second.read_exact(&mut connect_reply).await?;
    assert_ne!(connect_reply[1], 0x00);

    first.shutdown().await?;
    fixture.shutdown().await?;
    Ok(())
}

#[tokio::test]
async fn client_flow_limit_rejects_second_tcp_flow_locally() -> Result<()> {
    let fixture = MaverickHarness::start_with_client_flow_limit(1).await?;
    let hold_addr = start_hold_open_server().await?;

    let mut first = socks_connect(fixture.client.local_addr, hold_addr).await?;
    let second = TcpStream::connect(fixture.client.local_addr).await?;
    expect_second_socks_flow_rejected(second, hold_addr).await?;

    first.shutdown().await?;
    fixture.shutdown().await?;
    Ok(())
}

async fn expect_second_socks_flow_rejected(
    mut stream: TcpStream,
    target_addr: SocketAddr,
) -> Result<()> {
    let attempt = timeout(Duration::from_secs(2), async {
        stream.write_all(&[0x05, 1, 0x00]).await?;
        let mut method_reply = [0u8; 2];
        stream.read_exact(&mut method_reply).await?;
        if method_reply != [0x05, 0x00] {
            return Ok::<bool, anyhow::Error>(true);
        }

        let mut connect = vec![0x05, 0x01, 0x00, 0x01, 127, 0, 0, 1];
        connect.extend_from_slice(&target_addr.port().to_be_bytes());
        stream.write_all(&connect).await?;
        let mut connect_reply = [0u8; 10];
        stream.read_exact(&mut connect_reply).await?;
        Ok::<bool, anyhow::Error>(connect_reply[1] != 0x00)
    })
    .await;

    match attempt {
        Ok(Ok(true)) | Ok(Err(_)) => Ok(()),
        Ok(Ok(false)) => anyhow::bail!("second SOCKS flow unexpectedly succeeded"),
        Err(_) => anyhow::bail!("timed out waiting for second SOCKS flow rejection"),
    }
}
