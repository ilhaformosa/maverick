use anyhow::{ensure, Context, Result};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use maverick_sdk::*;
use sha2::{Digest, Sha256};
use std::{net::Ipv4Addr, time::Duration};
use tempfile::TempDir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, UdpSocket};
use tokio::time::timeout;

#[path = "support/udp_sessions.rs"]
mod udp_sessions;

struct Fixture {
    _files: TempDir,
    server: MaverickServer,
    client: ClientConfig,
}

impl Fixture {
    async fn start(protected: bool, carrier: u8) -> Result<Self> {
        Self::start_with_idle(protected, carrier, 30_000).await
    }

    async fn start_with_idle(
        protected: bool,
        carrier: u8,
        udp_idle_timeout_ms: u64,
    ) -> Result<Self> {
        let files = TempDir::new()?;
        let cert = rcgen::generate_simple_self_signed(vec!["localhost".into()])?;
        let cert_path = files.path().join("cert.pem");
        let key_path = files.path().join("key.pem");
        std::fs::write(&cert_path, cert.cert.pem())?;
        std::fs::write(&key_path, cert.signing_key.serialize_pem())?;
        let pin = format!(
            "sha256/{}",
            URL_SAFE_NO_PAD.encode(Sha256::digest(cert.cert.der()))
        );
        let secret = SecretString::generate();
        let mut options = ServerAdvancedConfig {
            udp_idle_timeout_ms,
            end_to_end: protected,
            quiche_h3: carrier == 1,
            dual_h2_h3: carrier == 2,
            ..Default::default()
        };
        options.egress.allow_loopback = true;
        let server = MaverickServer::start(
            server_config_builder()
                .tls_paths(&cert_path, &key_path)
                .user("sdk-test", secret.clone())
                .static_fallback_dir(files.path())
                .advanced(options)
                .build()?,
        )
        .await?;
        let mut options = ClientAdvancedConfig {
            max_concurrent_flows: 1,
            quiche_h3: carrier == 1,
            auto_h3: carrier == 2,
            connect_timeout_ms: 3000,
            ..Default::default()
        };
        if protected {
            std::fs::copy(&cert_path, files.path().join("origin.pem"))?;
            options.end_to_end = Some(EndToEndClientConfig {
                server_name: "localhost".into(),
                ca_cert: Some("origin.pem".into()),
                cert_pin: pin.clone(),
            });
            // Protected fronting must survive stored-profile materialization,
            // including required INNER exporter binding.
            options.stealth.cdn_fronting.enabled = true;
            options.stealth.cdn_fronting.carrier = config::CdnFrontingCarrier::H2;
            options
                .stealth
                .cdn_fronting
                .trusted_tls_terminating_provider = true;
        }
        let mut auth = ClientAuthConfig::default();
        auth.channel_binding.require = true;
        let client = client_config_builder()
            .server_address(server.local_addr().context("missing server")?.to_string())
            .server_name("localhost")
            .credential("sdk-test", secret)
            .ca_cert("cert.pem")
            .cert_pin(pin)
            .auth(auth)
            .advanced(options)
            .build()?
            .with_ca_base(files.path());
        Ok(Self {
            _files: files,
            server,
            client,
        })
    }
}

async fn transfer(session: TcpSession, target: &TcpListener, target_first: bool) -> Result<()> {
    let (mut app, local) = tokio::io::duplex(64);
    let relay = session.relay(local);
    let peer = async {
        let (mut peer, _) = target.accept().await?;
        if target_first {
            peer.write_all(b"reply").await?;
            peer.shutdown().await?;
        }
        let mut data = Vec::new();
        peer.read_to_end(&mut data).await?;
        ensure!(data == b"request");
        if !target_first {
            peer.write_all(b"reply").await?;
            peer.shutdown().await?;
        }
        Ok::<_, anyhow::Error>(())
    };
    let application = async {
        if target_first {
            let mut data = Vec::new();
            app.read_to_end(&mut data).await?;
            ensure!(data == b"reply");
        }
        app.write_all(b"request").await?;
        app.shutdown().await?;
        if !target_first {
            let mut data = Vec::new();
            app.read_to_end(&mut data).await?;
            ensure!(data == b"reply");
        }
        Ok::<_, anyhow::Error>(())
    };
    tokio::try_join!(relay, peer, application)?;
    Ok(())
}

#[tokio::test]
async fn listener_shutdown_snapshot_includes_a_relay_cancelled_during_stop() -> Result<()> {
    timeout(Duration::from_secs(10), async {
        let mut fixture = Fixture::start(false, 0).await?;
        fixture.client.local.socks5.listen = "127.0.0.1:0".parse()?;
        let client = MaverickClient::start(fixture.client).await?;
        let address = client.local_addr().context("missing listener")?;
        let target = TcpListener::bind("127.0.0.1:0").await?;
        let mut local = tokio::net::TcpStream::connect(address).await?;
        local.write_all(&[5, 1, 0]).await?;
        let mut greeting = [0; 2];
        local.read_exact(&mut greeting).await?;
        ensure!(greeting == [5, 0]);
        let mut request = vec![5, 1, 0, 1, 127, 0, 0, 1];
        request.extend(target.local_addr()?.port().to_be_bytes());
        local.write_all(&request).await?;
        let mut accepted = [0; 10];
        local.read_exact(&mut accepted).await?;
        ensure!(accepted[..2] == [5, 0]);
        let (mut peer, _) = target.accept().await?;
        peer.write_u8(37).await?;
        ensure!(local.read_u8().await? == 37);

        let before = client
            .connection_snapshot()
            .context("missing live counters")?;
        ensure!(before.active_tcp_relays == 1 && before.tcp_relay_ends.cancelled == 0);
        let stopped = client.shutdown_with_snapshot().await?;
        ensure!(stopped.tcp_requests == 1 && stopped.tcp_with_reply == 1);
        ensure!(stopped.active_tcp_relays == 0 && stopped.tcp_relay_ends.cancelled == 1);
        ensure!(stopped.tcp_relay_ends.graceful == 0);
        let _rebound = TcpListener::bind(address).await?;
        fixture.server.shutdown().await
    })
    .await
    .context("listener shutdown observation timed out")?
}

async fn tcp_matrix(protected: bool, carrier: u8) -> Result<()> {
    timeout(Duration::from_secs(20), async {
        let mut fixture = Fixture::start(protected, carrier).await?;
        let occupied = TcpListener::bind("127.0.0.1:0").await?;
        fixture.client.local.socks5.listen = occupied.local_addr()?;
        let mut secrets = InMemoryProfileSecretStore::new();
        let profile =
            StoredClientProfile::store_from_config("sdk-test", &fixture.client, &mut secrets)?;
        let json = serde_json::to_string(&profile)?;
        ensure!(!json.contains(fixture.client.server.secret.expose_secret()));
        let restored: StoredClientProfile = serde_json::from_str(&json)?;
        ensure!(restored.compatibility_status() == StoredClientProfileCompatibility::Current);
        let restored = restored.to_client_config(&secrets)?;
        ensure!(restored.advanced.auto_h3 == (carrier == 2));
        ensure!(restored.advanced.end_to_end.is_some() == protected);
        let connector = ProxyConnector::new(restored)?;
        ensure!(connector.connection_snapshot() == ConnectionSnapshot::default());
        ensure!(connector.h2_pool_snapshot().connections_created == 0);
        let target = TcpListener::bind("127.0.0.1:0").await?;
        for target_first in [false, true] {
            let session = connector
                .connect_tcp(
                    TargetAddr::Ipv4(Ipv4Addr::LOCALHOST),
                    target.local_addr()?.port(),
                )
                .await?;
            ensure!(
                session.carrier()
                    == if carrier == 0 {
                        TransportKind::H2
                    } else {
                        TransportKind::H3
                    }
            );
            let capacity_error = connector
                .connect_tcp(
                    TargetAddr::Ipv4(Ipv4Addr::LOCALHOST),
                    target.local_addr()?.port(),
                )
                .await
                .err()
                .context("local flow limit bypassed")?;
            ensure!(OpenFailure::classify(&capacity_error) == OpenFailure::LocalCapacity);
            transfer(session, &target, target_first).await?;
        }
        let observed = connector.connection_snapshot();
        ensure!(
            observed.last_tcp_carrier
                == Some(if carrier == 0 {
                    TransportKind::H2
                } else {
                    TransportKind::H3
                })
        );
        ensure!(observed.tcp_h2 + observed.tcp_h3 == 2 && observed.tcp_with_reply == 2);
        ensure!(observed.active_tcp_relays == 0);
        ensure!(observed.local.socks_tcp == ListenerTcpSnapshot::default());
        ensure!(observed.local.http_tcp == ListenerTcpSnapshot::default());
        let events = observed.activity;
        ensure!(events.tcp_requested.unwrap().sequence < events.tcp_admitted.unwrap().sequence);
        ensure!(events.tcp_admitted.unwrap().sequence < events.tcp_first_reply.unwrap().sequence);
        ensure!(events.tcp_failed.is_none());
        if carrier == 0 {
            ensure!(
                connector.h2_pool_snapshot().connections_created == 1,
                "SDK did not reuse H2"
            );
        } else {
            ensure!(
                connector.h2_pool_snapshot().connections_created == 0,
                "SDK did not select H3"
            );
        }
        let session = connector
            .connect_tcp(
                TargetAddr::Ipv4(Ipv4Addr::LOCALHOST),
                target.local_addr()?.port(),
            )
            .await?;
        connector.close();
        let closed = connector
            .connect_tcp(
                TargetAddr::Ipv4(Ipv4Addr::LOCALHOST),
                target.local_addr()?.port(),
            )
            .await
            .err()
            .context("session admitted after close")?;
        ensure!(OpenFailure::classify(&closed) == OpenFailure::Closed);
        transfer(session, &target, false).await?;
        fixture.server.shutdown().await?;
        Ok::<_, anyhow::Error>(())
    })
    .await
    .context("SDK TCP connector test timed out")?
}

#[tokio::test]
async fn h2_connector_preserves_pool_admission_half_close_and_owner_lifecycle() -> Result<()> {
    tcp_matrix(false, 0).await
}

#[tokio::test]
async fn protected_profile_roundtrip_and_connector_preserve_inner_binding() -> Result<()> {
    tcp_matrix(true, 0).await
}

#[tokio::test]
async fn protected_upload_survives_pool_shutdown_and_a_target_first_fin() -> Result<()> {
    timeout(Duration::from_secs(12), async {
        let fixture = Fixture::start(true, 0).await?;
        let target = TcpListener::bind("127.0.0.1:0").await?;
        let connector = ProxyConnector::new(fixture.client)?;
        let session = connector
            .connect_tcp(
                TargetAddr::Ipv4(Ipv4Addr::LOCALHOST),
                target.local_addr()?.port(),
            )
            .await?;
        connector.close();
        // The target sends its FIN before the application writes. Verify the
        // actual request at the target even when the relay reports success.
        transfer(session, &target, true).await?;
        connector.close_and_wait(Duration::from_secs(4)).await?;
        fixture.server.shutdown().await
    })
    .await?
}

#[tokio::test]
async fn h2_uploads_survive_host_runtime_exit_after_close_and_wait() -> Result<()> {
    async fn upload(session: TcpSession, reply: &[u8], data: &[u8]) -> Result<()> {
        let (mut app, local) = tokio::io::duplex(4096);
        let application = async {
            let mut received = Vec::new();
            app.read_to_end(&mut received).await?;
            ensure!(received == reply, "unexpected target reply");
            app.write_all(data).await?;
            app.shutdown().await?;
            Ok::<_, anyhow::Error>(())
        };
        tokio::try_join!(session.relay(local), application)?;
        Ok(())
    }

    async fn observe(listener: TcpListener, reply: &[u8]) -> Result<Vec<u8>> {
        let (mut target, _) = listener.accept().await?;
        target.write_all(reply).await?;
        target.shutdown().await?;
        let mut data = Vec::new();
        target.read_to_end(&mut data).await?;
        Ok(data)
    }

    for protected in [false, true] {
        let fixture = Fixture::start(protected, 0).await?;
        let mut config = fixture.client;
        config.advanced.max_concurrent_flows = 2;
        let small = TcpListener::bind("127.0.0.1:0").await?;
        let large = TcpListener::bind("127.0.0.1:0").await?;
        let ports = [small.local_addr()?.port(), large.local_addr()?.port()];
        let expected = Bytes::from(
            (0..65_537)
                .map(|i| (i ^ (i >> 8)) as u8)
                .collect::<Vec<_>>(),
        );
        let payload = expected.clone();
        // The host has no target-side completion signal. Its current-thread
        // runtime stops polling drivers as soon as close_and_wait returns.
        let host = tokio::task::spawn_blocking(move || -> Result<()> {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?;
            runtime.block_on(async move {
                timeout(Duration::from_secs(12), async {
                    let connector = ProxyConnector::new(config)?;
                    let addr = TargetAddr::Ipv4(Ipv4Addr::LOCALHOST);
                    let first = connector.connect_tcp(addr.clone(), ports[0]).await?;
                    let second = connector.connect_tcp(addr, ports[1]).await?;
                    let pool = connector.h2_pool_snapshot();
                    ensure!(pool.connections_created == 1 && pool.active_streams == 2);
                    tokio::try_join!(
                        upload(first, b"short", b"request"),
                        upload(second, b"large", &payload),
                    )?;
                    connector.close_and_wait(Duration::from_secs(4)).await
                })
                .await?
            })
        });
        let targets = timeout(Duration::from_secs(15), async {
            tokio::try_join!(observe(small, b"short"), observe(large, b"large"))
        });
        let (exit, received) = tokio::join!(host, targets);
        let stopped = fixture.server.shutdown().await;
        exit??;
        let (short, long) = received.context("target timed out waiting for upload EOF")??;
        ensure!(
            short == b"request" && long == expected,
            "incomplete upload after host exit (protected={protected}, lengths={}/{})",
            short.len(),
            long.len()
        );
        stopped?;
    }
    Ok(())
}

#[cfg(feature = "experimental-h3")]
#[tokio::test]
async fn h3_and_auto_sdk_features_forward_real_tcp() -> Result<()> {
    tcp_matrix(false, 1).await?;
    tcp_matrix(false, 2).await
}

async fn close_matrix(carrier: u8) -> Result<()> {
    fn expect_closed<T>(result: Result<T>) -> Result<()> {
        let error = result.err().context("session admitted after close")?;
        ensure!(OpenFailure::classify(&error) == OpenFailure::Closed);
        Ok(())
    }

    let mut fixture = Fixture::start(false, carrier).await?;
    fixture.client.advanced.udp_policy = Some(UdpPolicy::AllowReliable);
    let address = TargetAddr::Ipv4(Ipv4Addr::LOCALHOST);
    let short = Duration::from_millis(1);
    let limit = Duration::from_secs(5);
    let empty = ProxyConnector::new(fixture.client.clone())?;
    empty.close_and_wait(limit).await?;
    ensure!(empty.connection_snapshot() == ConnectionSnapshot::default());
    ensure!(empty.h2_pool_snapshot().shutdown);

    // Hold one session at a time so either missing wait is observable.
    let tcp = ProxyConnector::new(fixture.client.clone())?;
    let target = TcpListener::bind("127.0.0.1:0").await?;
    let port = target.local_addr()?.port();
    let first = tcp.connect_tcp(address.clone(), port).await?;
    transfer(first, &target, false).await?;
    let held = tcp.connect_tcp(address.clone(), port).await?;
    if carrier == 0 {
        ensure!(held.carrier() == TransportKind::H2);
    } else {
        ensure!(held.carrier() == TransportKind::H3);
        ensure!(tcp.connection_snapshot().h3_streams_reused == 1);
    }
    // An admitted TCP session belongs to its caller even before relay starts.
    let error = tcp
        .close_and_wait(short)
        .await
        .expect_err("closed with a TCP session still held");
    ensure!(error.is::<tokio::time::error::Elapsed>());
    expect_closed(tcp.connect_tcp(address.clone(), port).await)?;
    transfer(held, &target, true).await?;
    tcp.close_and_wait(limit).await?;
    let stats = tcp.connection_snapshot();
    ensure!(stats.tcp_relay_ends.graceful == 2 && stats.active_tcp_relays == 0);
    ensure!(carrier == 0 || stats.h3_finished_traffic);

    // An uncached H3 driver must also publish its final traffic before success.
    if carrier != 0 {
        fixture.client.advanced.h3_pool_size = Some(0);
    }
    let udp = ProxyConnector::new(fixture.client)?;
    let target = UdpSocket::bind("127.0.0.1:0").await?;
    let port = target.local_addr()?.port();
    let mut held = udp.open_udp(address.clone(), port).await?;
    let expected = if carrier == 0 {
        UdpCarrier::H2Reliable
    } else {
        UdpCarrier::H3Native
    };
    ensure!(held.carrier() == expected);
    let error = udp
        .close_and_wait(short)
        .await
        .expect_err("closed with a UDP session still held");
    ensure!(error.is::<tokio::time::error::Elapsed>());
    expect_closed(udp.open_udp(address.clone(), port).await)?;
    ensure!(held.send(Bytes::from_static(b"request"))?);
    let mut buf = [0; 16];
    let (n, peer) = target.recv_from(&mut buf).await?;
    ensure!(&buf[..n] == b"request");
    target.send_to(b"reply", peer).await?;
    ensure!(held.recv().await?.as_ref() == b"reply");
    held.close().await?;
    udp.close_and_wait(limit).await?;
    let stats = udp.connection_snapshot();
    if carrier != 0 {
        ensure!(stats.h3_finished_traffic);
        ensure!(stats.h3_datagrams_sent == 1 && stats.h3_datagrams_received == 1);
    }
    for connector in [&empty, &tcp, &udp] {
        let before = connector.connection_snapshot();
        connector.close_and_wait(limit).await?;
        ensure!(before == connector.connection_snapshot());
        let pool = connector.h2_pool_snapshot();
        ensure!(pool.shutdown && !pool.cached_connection && pool.active_streams == 0);
        expect_closed(connector.open_udp(address.clone(), port).await)?;
    }
    fixture.server.shutdown().await
}

#[tokio::test]
async fn close_and_wait_preserves_sessions_and_can_resume_after_timeout() -> Result<()> {
    let carriers: &[u8] = if cfg!(feature = "experimental-h3") {
        &[0, 1, 2]
    } else {
        &[0]
    };
    for &carrier in carriers {
        timeout(Duration::from_secs(20), close_matrix(carrier))
            .await
            .context("SDK close and wait timed out")??;
    }
    Ok(())
}

#[tokio::test]
async fn connector_errors_do_not_open_target_and_dropped_opens_release_capacity() -> Result<()> {
    timeout(Duration::from_secs(15), async {
        let fixture = Fixture::start(false, 0).await?;
        let target = TcpListener::bind("127.0.0.1:0").await?;
        for pin_error in [false, true] {
            let mut config = fixture.client.clone();
            if pin_error { config.server.cert_pin = Some(format!("sha256/{}", URL_SAFE_NO_PAD.encode([0; 32]))); }
            else { config.server.secret = SecretString::generate(); }
            let connector = ProxyConnector::new(config)?;
            let error = connector.connect_tcp(TargetAddr::Ipv4(Ipv4Addr::LOCALHOST), target.local_addr()?.port()).await.err().context("unexpected target admission")?;
            ensure!(OpenFailure::classify(&error) == if pin_error { OpenFailure::Tls } else { OpenFailure::Handshake });
            let snapshot=connector.connection_snapshot();
            ensure!(snapshot.tcp_open_failures==1 && snapshot.last_tcp_carrier.is_none());
            ensure!(snapshot.last_tcp_failure==Some(OpenFailure::classify(&error)));
            ensure!(timeout(Duration::from_millis(60), target.accept()).await.is_err());
        }
        let silent = TcpListener::bind("127.0.0.1:0").await?;
        let mut config = fixture.client.clone();
        config.server.address = silent.local_addr()?.to_string();
        config.advanced.connect_timeout_ms = 200;
        let connector = ProxyConnector::new(config)?;
        let error = connector.connect_tcp(TargetAddr::Ipv4(Ipv4Addr::LOCALHOST),target.local_addr()?.port()).await.err().context("silent peer opened")?;
        ensure!(OpenFailure::classify(&error)==OpenFailure::ProxyTimeout);
        drop(silent.accept().await?);
        for attempt in 0..2 {
            let open = connector.connect_tcp(TargetAddr::Ipv4(Ipv4Addr::LOCALHOST), target.local_addr()?.port());
            tokio::pin!(open);
            let peer = tokio::select! {
                result = &mut open => { ensure!(result.is_ok(), "capacity was not released after cancellation"); anyhow::bail!("silent TLS peer accepted"); }
                accepted = silent.accept() => accepted?.0,
            };
            if attempt == 1 {
                let error = connector.close_and_wait(Duration::from_millis(1)).await
                    .expect_err("a pending open still owns a slot");
                ensure!(error.is::<tokio::time::error::Elapsed>());
            }
            drop(peer);
            // Dropping the pinned future cancels the unfinished connection.
        }
        connector.close_and_wait(Duration::from_secs(2)).await?;
        fixture.server.shutdown().await?;
        Ok::<_, anyhow::Error>(())
    }).await.context("SDK denial/cancellation test timed out")?
}

#[tokio::test]
async fn sdk_legacy_udp_exchange_uses_existing_h2_semantics() -> Result<()> {
    timeout(Duration::from_secs(10), async {
        let fixture = Fixture::start(false, 0).await?;
        let connector = ProxyConnector::new(fixture.client)?;
        let target = UdpSocket::bind("127.0.0.1:0").await?;
        let request = UdpPacketPayload::new(
            TargetAddr::Ipv4(Ipv4Addr::LOCALHOST),
            target.local_addr()?.port(),
            Bytes::from_static(b"udp"),
        );
        let echo = async {
            let mut data = [0; 16];
            let (n, peer) = target.recv_from(&mut data).await?;
            target.send_to(&data[..n], peer).await?;
            Ok::<_, anyhow::Error>(())
        };
        let (response, _) = tokio::try_join!(connector.exchange_udp(request), echo)?;
        ensure!(response.data.as_ref() == b"udp");
        connector.close();
        fixture.server.shutdown().await?;
        Ok::<_, anyhow::Error>(())
    })
    .await?
}

#[cfg(feature = "experimental-h3")]
#[tokio::test]
async fn sdk_native_udp_is_independent_and_retains_its_flow_permit() -> Result<()> {
    timeout(Duration::from_secs(10), async {
        let fixture = Fixture::start(false, 2).await?;
        let connector = ProxyConnector::new(fixture.client)?;
        let target = UdpSocket::bind("127.0.0.1:0").await?;
        let mut session = connector
            .open_native_udp(
                TargetAddr::Ipv4(Ipv4Addr::LOCALHOST),
                target.local_addr()?.port(),
            )
            .await?;
        let full = connector
            .open_native_udp(
                TargetAddr::Ipv4(Ipv4Addr::LOCALHOST),
                target.local_addr()?.port(),
            )
            .await
            .err()
            .context("second native open exceeded the local flow limit")?;
        ensure!(OpenFailure::classify(&full) == OpenFailure::LocalCapacity);
        let snapshot = connector.connection_snapshot();
        ensure!(snapshot.udp_h3_native == 1 && snapshot.udp_open_failures == 0);
        connector.close();
        ensure!(!session.send(vec![0; session.max_payload() + 1].into())?);
        ensure!(session.send(Bytes::from_static(b"udp"))?);
        let mut data = [0; 1200];
        let (n, peer) = target.recv_from(&mut data).await?;
        ensure!(&data[..n] == b"udp");
        for value in [&b"first"[..], &b""[..], &b"last"[..]] {
            target.send_to(value, peer).await?;
            ensure!(session.recv().await?.as_ref() == value);
        }
        session.close().await?;
        fixture.server.shutdown().await?;
        Ok::<_, anyhow::Error>(())
    })
    .await?
}

#[test]
fn connector_requires_runtime_without_spawning_or_binding() -> Result<()> {
    let config = client_config_builder()
        .server_address("127.0.0.1:1")
        .server_name("localhost")
        .credential("sdk-test", SecretString::generate())
        .build()?;
    let error = ProxyConnector::new(config)
        .err()
        .context("connector unexpectedly constructed without runtime")?;
    ensure!(error.to_string().contains("Tokio runtime"));
    ensure!(OpenFailure::classify(&error) == OpenFailure::Config);
    Ok(())
}

#[tokio::test]
async fn idle_flow_is_distinct_from_open_failure_and_eof() -> Result<()> {
    let mut fixture = Fixture::start(false, 0).await?;
    fixture.client.advanced.idle_timeout_secs = 1;
    let proxy = ProxyConnector::new(fixture.client)?;
    let target = TcpListener::bind("127.0.0.1:0").await?;
    let session = proxy
        .connect_tcp(
            TargetAddr::Ipv4(Ipv4Addr::LOCALHOST),
            target.local_addr()?.port(),
        )
        .await?;
    let (_peer, _) = target.accept().await?;
    let (_app, relay) = tokio::io::duplex(64);
    let error = timeout(Duration::from_secs(4), session.relay(relay))
        .await?
        .expect_err("idle timeout reported as graceful close");
    ensure!(error.is::<TcpIdleTimeout>());
    let snapshot = proxy.connection_snapshot();
    ensure!(snapshot.tcp_h2 == 1 && snapshot.tcp_with_reply == 0);
    ensure!(snapshot.tcp_idle_timeouts == 1 && snapshot.tcp_open_failures == 0);
    ensure!(snapshot.activity.tcp_first_reply.is_none());
    ensure!(snapshot.activity.tcp_idle_timeout.is_some() && snapshot.active_tcp_relays == 0);
    ensure!(snapshot.last_tcp_failure.is_none());
    proxy.close();
    fixture.server.shutdown().await
}

#[tokio::test]
async fn missing_udp_policy_is_a_local_configuration_error() -> Result<()> {
    let unused = TcpListener::bind("127.0.0.1:0").await?;
    let config = client_config_builder()
        .server_address(unused.local_addr()?.to_string())
        .server_name("localhost")
        .credential("sdk-test", SecretString::generate())
        .build()?;
    let proxy = ProxyConnector::new(config)?;
    let error = proxy
        .open_udp(
            TargetAddr::Ipv4(Ipv4Addr::LOCALHOST),
            unused.local_addr()?.port(),
        )
        .await
        .err()
        .context("missing policy was accepted")?;
    ensure!(OpenFailure::classify(&error) == OpenFailure::Config);
    ensure!(proxy.connection_snapshot() == ConnectionSnapshot::default());
    ensure!(proxy.h2_pool_snapshot().connections_created == 0);
    proxy.close();
    Ok(())
}

async fn udp_session_matrix(protected: bool, carrier: u8, policy: UdpPolicy) -> Result<()> {
    timeout(Duration::from_secs(20), async {
        let mut fixture = Fixture::start(protected, carrier).await?;
        fixture.client.advanced.udp_policy = Some(policy);
        let mut secrets = InMemoryProfileSecretStore::new();
        let stored =
            StoredClientProfile::store_from_config("udp-policy", &fixture.client, &mut secrets)?;
        let json = serde_json::to_string(&stored)?;
        ensure!(!json.contains(fixture.client.server.secret.expose_secret()));
        let restored: StoredClientProfile = serde_json::from_str(&json)?;
        let restored = restored.to_client_config(&secrets)?;
        ensure!(restored.advanced.udp_policy == Some(policy));
        let connector = ProxyConnector::new(restored)?;
        let target = UdpSocket::bind("127.0.0.1:0").await?;
        socket2::SockRef::from(&target).set_send_buffer_size(131_072)?;
        socket2::SockRef::from(&target).set_recv_buffer_size(131_072)?;
        let address = TargetAddr::Ipv4(Ipv4Addr::LOCALHOST);
        let port = target.local_addr()?.port();
        let mut session = connector.open_udp(address.clone(), port).await?;
        let snapshot = connector.connection_snapshot();
        ensure!(snapshot.last_udp_carrier == Some(session.carrier()));
        ensure!(snapshot.activity.udp_first_reply.is_none());
        let admission = snapshot.activity.udp_admitted.unwrap();
        ensure!(snapshot.udp_h2_reliable + snapshot.udp_h3_native == 1);
        ensure!(
            session.carrier()
                == if carrier == 0 {
                    UdpCarrier::H2Reliable
                } else {
                    UdpCarrier::H3Native
                }
        );
        ensure!(connector.open_udp(address.clone(), port).await.is_err());
        let mut buffer = vec![0; 65_535];
        let mut source = None;
        // Upload continues without any target response. One source socket is
        // retained across all packets; no request/response pairing is assumed.
        for number in 0..8u8 {
            ensure!(session.send(Bytes::from(vec![number]))?);
            let (size, peer) = timeout(Duration::from_secs(3), target.recv_from(&mut buffer))
                .await
                .context("continuous UDP upload not received")??;
            ensure!(size == 1 && buffer[0] == number);
            if let Some(source) = source {
                ensure!(peer == source);
            }
            source = Some(peer);
        }
        let source = source.unwrap();
        target.send_to(b"first", source).await?;
        target.send_to(b"second", source).await?;
        ensure!(session.recv().await?.as_ref() == b"first");
        let first_reply = connector
            .connection_snapshot()
            .activity
            .udp_first_reply
            .unwrap();
        ensure!(first_reply.sequence > admission.sequence);
        ensure!(session.recv().await?.as_ref() == b"second");
        let activity = connector.connection_snapshot().activity;
        ensure!(activity.udp_first_reply == Some(first_reply));
        ensure!(activity.udp_first_delivery.is_none());
        // Target silence neither causes replay nor destroys the admitted path.
        ensure!(
            timeout(Duration::from_millis(80), target.recv_from(&mut buffer))
                .await
                .is_err()
        );
        ensure!(session.send(Bytes::new())?);
        let (size, peer) = timeout(Duration::from_secs(3), target.recv_from(&mut buffer))
            .await
            .context("empty UDP upload not received")??;
        ensure!(size == 0 && peer == source);
        target.send_to(b"", source).await?;
        ensure!(session.recv().await?.is_empty());
        let maximum = session.max_payload();
        ensure!(!session.send(Bytes::from(vec![0; maximum + 1]))?);
        ensure!(session.send(Bytes::from(vec![42; maximum]))?);
        let (size, peer) = timeout(Duration::from_secs(3), target.recv_from(&mut buffer))
            .await
            .context("maximum UDP upload not received")??;
        ensure!(size == maximum && peer == source && buffer[..size].iter().all(|b| *b == 42));
        target.send_to(&buffer[..size], source).await?;
        ensure!(session.recv().await?.as_ref() == &buffer[..size]);
        session.close().await?;
        let next = connector.open_udp(address, port).await?;
        next.close().await?;
        connector.close();
        fixture.server.shutdown().await?;
        Ok::<_, anyhow::Error>(())
    })
    .await
    .context("UDP session matrix timed out")?
}

#[tokio::test]
async fn reliable_udp_sessions_preserve_port_and_independent_duplex() -> Result<()> {
    udp_session_matrix(false, 0, UdpPolicy::AllowReliable).await?;
    udp_session_matrix(true, 0, UdpPolicy::AllowReliable).await
}

#[cfg(feature = "experimental-h3")]
#[tokio::test]
async fn selected_udp_sessions_preserve_native_datagrams() -> Result<()> {
    for policy in [UdpPolicy::NativeRequired, UdpPolicy::AllowReliable] {
        udp_session_matrix(false, 1, policy).await?;
        udp_session_matrix(false, 2, policy).await?;
    }
    Ok(())
}

#[tokio::test]
async fn target_reset_is_a_relay_error_and_releases_the_sdk_slot() -> Result<()> {
    timeout(Duration::from_secs(10), async {
        let fixture = Fixture::start(false, 0).await?;
        let connector = ProxyConnector::new(fixture.client)?;
        let target = TcpListener::bind("127.0.0.1:0").await?;
        let session = connector
            .connect_tcp(
                TargetAddr::Ipv4(Ipv4Addr::LOCALHOST),
                target.local_addr()?.port(),
            )
            .await?;
        let (mut app, local) = tokio::io::duplex(64);
        let reset = async {
            let (mut peer, _) = target.accept().await?;
            peer.read_exact(&mut [0]).await?;
            socket2::SockRef::from(&peer).set_linger(Some(Duration::ZERO))?;
            drop(peer);
            Ok::<_, anyhow::Error>(())
        };
        let application = async {
            app.write_all(b"x").await?;
            let _ = app.read(&mut [0]).await;
            Ok::<_, anyhow::Error>(())
        };
        let relay = async {
            ensure!(
                session.relay(local).await.is_err(),
                "target reset reported successful forwarding"
            );
            Ok::<_, anyhow::Error>(())
        };
        tokio::try_join!(reset, application, relay)?;
        let session = connector
            .connect_tcp(
                TargetAddr::Ipv4(Ipv4Addr::LOCALHOST),
                target.local_addr()?.port(),
            )
            .await?;
        transfer(session, &target, false).await?;
        connector.close();
        fixture.server.shutdown().await?;
        Ok::<_, anyhow::Error>(())
    })
    .await
    .context("SDK reset propagation test timed out")?
}

#[cfg(feature = "experimental-h3")]
#[tokio::test]
async fn native_udp_slow_reader_keeps_replies_on_its_own_stream() -> Result<()> {
    let mut delivered = 0;
    let result = timeout(Duration::from_secs(10), async {
        let mut fixture = Fixture::start(false, 1).await?;
        fixture.client.advanced.max_concurrent_flows = 2;
        fixture.client.advanced.h3_pool_size = Some(1);
        let connector = ProxyConnector::new(fixture.client)?;
        let mut pairs = Vec::new();
        for id in 0..2u8 {
            let target = UdpSocket::bind("127.0.0.1:0").await?;
            let session = connector
                .open_native_udp(
                    TargetAddr::Ipv4(Ipv4Addr::LOCALHOST),
                    target.local_addr()?.port(),
                )
                .await?;
            ensure!(session.send(Bytes::from(vec![id]))?);
            let mut buf = [0; 2];
            let (size, peer) = target.recv_from(&mut buf).await?;
            ensure!(size == 1 && buf[0] == id);
            pairs.push((session, target, peer));
        }
        let stats = connector.connection_snapshot();
        ensure!(stats.h3_connections == 1 && stats.h3_streams_reused == 1);
        // Pace the replies with a second live session. Take turns holding
        // the original and reused stream without relying on a timed sleep.
        for slow in 0..2 {
            let live = 1 - slow;
            for seq in 0..160u8 {
                for i in [slow, live] {
                    let (_, socket, peer) = &pairs[i];
                    socket.send_to(&[i as u8, seq], *peer).await?;
                }
                let data = pairs[live].0.recv().await?;
                ensure!(data.as_ref() == [live as u8, seq]);
            }
            let mut seen = [false; 160];
            for _ in 0..seen.len() {
                let data = pairs[slow].0.recv().await?;
                ensure!(data.len() == 2 && data[0] == slow as u8);
                let seq = data[1] as usize;
                ensure!(seq < seen.len() && !seen[seq], "unexpected UDP sequence");
                seen[seq] = true;
                delivered += 1;
            }
        }
        for (session, _, _) in pairs {
            session.close().await?;
        }
        connector.close();
        fixture.server.shutdown().await?;
        Ok::<_, anyhow::Error>(())
    })
    .await;
    result.with_context(|| format!("received {delivered} of 320 deferred replies"))?
}

#[cfg(feature = "experimental-h3")]
#[tokio::test]
async fn observed_datagrams_survive_pool_shutdown_once() -> Result<()> {
    timeout(Duration::from_secs(12), async {
        let mut fixture = Fixture::start(false, 1).await?;
        fixture.client.advanced.udp_policy = Some(UdpPolicy::NativeRequired);
        let connector = ProxyConnector::new(fixture.client)?;
        let target = UdpSocket::bind("127.0.0.1:0").await?;
        let mut session = connector
            .open_udp(
                TargetAddr::Ipv4(Ipv4Addr::LOCALHOST),
                target.local_addr()?.port(),
            )
            .await?;
        ensure!(session.send(Bytes::from_static(b"ping"))?);
        let mut buf = [0; 16];
        let (n, peer) = target.recv_from(&mut buf).await?;
        ensure!(&buf[..n] == b"ping");
        target.send_to(b"pong", peer).await?;
        ensure!(session.recv().await?.as_ref() == b"pong");
        session.close().await?;
        connector.close();
        // The last requester releases its driver asynchronously.
        let final_stats = timeout(Duration::from_secs(5), async {
            loop {
                let s = connector.connection_snapshot();
                if s.h3_finished_traffic {
                    break s;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .context("completed H3 driver statistics missing")?;
        ensure!(final_stats.h3_datagrams_sent == 1 && final_stats.h3_datagrams_received == 1);
        ensure!(final_stats.socks_udp == SocksUdpSnapshot::default());
        assert_eq!(final_stats, connector.connection_snapshot());
        fixture.server.shutdown().await
    })
    .await
    .context("SDK datagram observation timed out")?
}
