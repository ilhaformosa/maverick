use maverick_quiche_tls_auth::{proxy, smoke};

#[tokio::test]
async fn transport_starts_and_stops() -> anyhow::Result<()> {
    let connection = proxy::connect(smoke::PATH, smoke::MAX_FRAME).await?;
    connection.transport.shutdown().await
}

#[tokio::test]
async fn sparse_frames_resume_after_a_full_body_and_keep_the_reverse_path() -> anyhow::Result<()> {
    use maverick_core::{Frame, FrameType};
    use maverick_quiche_tls_auth::smoke::MAX_FRAME;
    use std::time::Duration;

    tokio::time::timeout(Duration::from_secs(5), async {
        let mut pair = proxy::connect(smoke::PATH, MAX_FRAME).await?;
        // Receipt in the other direction gates each send. A later frame
        // cannot rescue a receiver waiting for a missing DATA event.
        for (i, n) in [1, MAX_FRAME, 3, 16_384, MAX_FRAME, 7]
            .into_iter()
            .enumerate()
        {
            let frame = Frame::new(FrameType::TcpData, 0, 1, vec![i as u8; n]);
            pair.client.send(frame.clone(), false, MAX_FRAME).await?;
            assert!(pair.server.read(MAX_FRAME).await?.as_ref() == Some(&frame));
            pair.server.send(frame.clone(), false, MAX_FRAME).await?;
            assert!(pair.client.read(MAX_FRAME).await?.as_ref() == Some(&frame));
        }
        let fin = Frame::new(FrameType::TcpFin, 0, 1, Vec::new());
        pair.client.send(fin.clone(), true, MAX_FRAME).await?;
        assert_eq!(pair.server.read(MAX_FRAME).await?.as_ref(), Some(&fin));
        assert!(pair.server.read(MAX_FRAME).await?.is_none());
        let last = Frame::new(FrameType::TcpData, 0, 1, vec![3; MAX_FRAME]);
        pair.server.send(last.clone(), false, MAX_FRAME).await?;
        pair.server.send(fin.clone(), true, MAX_FRAME).await?;
        assert!(pair.client.read(MAX_FRAME).await? == Some(last));
        assert_eq!(pair.client.read(MAX_FRAME).await?, Some(fin));
        assert!(pair.client.read(MAX_FRAME).await?.is_none());
        pair.transport.shutdown().await
    })
    .await?
}

#[tokio::test]
async fn socks_tcp_auth_v1_large_half_close() -> anyhow::Result<()> {
    assert_eq!(smoke::run(false).await?, smoke::PAYLOAD_SIZE);
    Ok(())
}

#[tokio::test]
async fn socks_tcp_auth_v2_large_half_close() -> anyhow::Result<()> {
    assert_eq!(smoke::run(true).await?, smoke::PAYLOAD_SIZE);
    Ok(())
}

async fn rejected_before_origin(kind: &str) -> anyhow::Result<()> {
    use anyhow::ensure;
    use maverick_core::config::SecretString;
    use std::time::Duration;
    use tokio::net::{TcpListener, TcpStream};
    tokio::time::timeout(Duration::from_secs(10), async {
        let peer = match kind {
            "priority_wrong_secret" => proxy::PeerInput::ClientPriority,
            "push_wrong_secret" => proxy::PeerInput::ClientPushControls,
            _ => proxy::PeerInput::None,
        };
        let connection =
            proxy::connect_with_peer_input(smoke::PATH, smoke::MAX_FRAME, peer).await?;
        let (mut client, mut config) = smoke::configs(&connection, true)?;
        match kind {
            "wrong_secret" | "priority_wrong_secret" | "push_wrong_secret" => {
                client.server.secret = SecretString::generate()
            }
            "unknown_user" => client.server.credential_id = "unknown-test-user".into(),
            "disabled_user" => config.users[0].enabled = false,
            "epoch" => client.auth.rotation.active_epoch = Some("202608".into()),
            "binding" => {
                client.auth.channel_binding.enabled = false;
                client.auth.channel_binding.require = false;
            }
            "egress" => config.advanced.egress.allow_loopback = false,
            _ => unreachable!(),
        }
        let server = maverick_server::h3::Server::new(config)?;
        let origin = TcpListener::bind("127.0.0.1:0").await?;
        let target = origin.local_addr()?;
        let socks = TcpListener::bind("127.0.0.1:0").await?;
        let socks_addr = socks.local_addr()?;
        let server_task = tokio::spawn(async move {
            server
                .serve(
                    connection.server,
                    connection.client_addr,
                    smoke::PATH,
                    connection.server_binding,
                )
                .await
        });
        let client_task = tokio::spawn(async move {
            let (stream, _) = socks.accept().await?;
            maverick_client::h3::proxy_socks_connection(
                stream,
                &client,
                connection.client,
                connection.client_binding,
            )
            .await
        });
        let mut stream = TcpStream::connect(socks_addr).await?;
        ensure!(
            smoke::socks_connect(&mut stream, target).await? != 0,
            "rejected request opened SOCKS flow"
        );
        ensure!(
            client_task.await?.is_err(),
            "client accepted invalid session"
        );
        server_task.await??;
        ensure!(
            tokio::time::timeout(Duration::from_millis(20), origin.accept())
                .await
                .is_err(),
            "rejected request reached target"
        );
        connection.transport.shutdown().await?;
        Ok::<_, anyhow::Error>(())
    })
    .await?
}

#[tokio::test]
async fn wrong_secret_cannot_open_target() -> anyhow::Result<()> {
    rejected_before_origin("wrong_secret").await
}
#[tokio::test]
async fn unknown_user_cannot_open_target() -> anyhow::Result<()> {
    rejected_before_origin("unknown_user").await
}
#[tokio::test]
async fn disabled_user_cannot_open_target() -> anyhow::Result<()> {
    rejected_before_origin("disabled_user").await
}
#[tokio::test]
async fn unaccepted_epoch_cannot_open_target() -> anyhow::Result<()> {
    rejected_before_origin("epoch").await
}
#[tokio::test]
async fn required_binding_cannot_be_omitted() -> anyhow::Result<()> {
    rejected_before_origin("binding").await
}
#[tokio::test]
async fn egress_policy_blocks_target() -> anyhow::Result<()> {
    rejected_before_origin("egress").await
}

#[tokio::test]
async fn repeated_hello_uses_server_replay_cache() -> anyhow::Result<()> {
    use maverick_core::{auth::ClientHello, Frame, FrameType};
    use std::time::Duration;
    tokio::time::timeout(Duration::from_secs(10), async {
        let first = proxy::connect(smoke::PATH, smoke::MAX_FRAME).await?;
        let (client, mut config) = smoke::configs(&first, false)?;
        // Disable optional binding only in this test, so a second TLS connection
        // reaches the replay cache with exactly the same authenticated Hello.
        config.auth.channel_binding.require = false;
        config.auth.channel_binding.enabled = false;
        let server = maverick_server::h3::Server::new(config)?;
        let hello = ClientHello::try_new_with_channel_binding(
            client.server.credential_id.clone(),
            &client.server.secret,
            smoke::PATH,
            client.mode,
            0,
            None,
        )?
        .encode();
        for (connection, accepted) in [
            (first, true),
            (proxy::connect(smoke::PATH, smoke::MAX_FRAME).await?, false),
        ] {
            let server = server.clone();
            let mut channel = connection.client;
            let task = tokio::spawn(async move {
                server
                    .serve(
                        connection.server,
                        connection.client_addr,
                        smoke::PATH,
                        connection.server_binding,
                    )
                    .await
            });
            channel
                .send(
                    Frame::new(FrameType::ClientHello, 0, 0, hello.clone()),
                    false,
                    smoke::MAX_FRAME,
                )
                .await?;
            let reply = channel.read(smoke::MAX_FRAME).await;
            if accepted {
                assert_eq!(reply?.unwrap().frame_type, FrameType::ServerHello);
                channel
                    .send(
                        Frame::new(FrameType::CloseFlow, 0, 1, bytes::Bytes::new()),
                        true,
                        smoke::MAX_FRAME,
                    )
                    .await?;
                assert_eq!(
                    channel.read(smoke::MAX_FRAME).await?.unwrap().frame_type,
                    FrameType::Error
                );
                assert!(channel.read(smoke::MAX_FRAME).await?.is_none());
            } else {
                assert!(reply.is_err(), "repeated authenticated Hello accepted");
            }
            task.await??;
            connection.transport.shutdown().await?;
        }
        Ok::<_, anyhow::Error>(())
    })
    .await?
}

#[tokio::test]
async fn concurrent_flow_limit_is_shared_across_h3_connections() -> anyhow::Result<()> {
    use maverick_core::{
        frame::{ErrorCode, OpenTcpPayload, TargetAddr},
        Frame, FrameType,
    };
    use std::{net::Ipv4Addr, time::Duration};
    use tokio::{io::AsyncWriteExt, net::TcpListener};
    tokio::time::timeout(Duration::from_secs(10), async {
        let first = proxy::connect(smoke::PATH, smoke::MAX_FRAME).await?;
        let (client, mut config) = smoke::configs(&first, true)?;
        config.users[0].max_concurrent_flows = Some(1);
        let server = maverick_server::h3::Server::new(config)?;
        let origin = TcpListener::bind("127.0.0.1:0").await?;
        let payload = OpenTcpPayload::new(
            TargetAddr::Ipv4(Ipv4Addr::LOCALHOST),
            origin.local_addr()?.port(),
        )
        .encode()?;
        let first_server = server.clone();
        let first_task = tokio::spawn(async move {
            first_server
                .serve(
                    first.server,
                    first.client_addr,
                    smoke::PATH,
                    first.server_binding,
                )
                .await
        });
        let mut first_tunnel =
            maverick_client::h3::open(&client, first.client, first.client_binding).await?;
        first_tunnel
            .send_frame(Frame::new(FrameType::OpenTcp, 0, 1, payload.clone()), false)
            .await?;
        assert_eq!(
            first_tunnel.read_next_frame().await?.unwrap().frame_type,
            FrameType::WindowUpdate
        );
        let (mut target, _) = origin.accept().await?;
        let second = proxy::connect(smoke::PATH, smoke::MAX_FRAME).await?;
        let second_task = tokio::spawn(async move {
            server
                .serve(
                    second.server,
                    second.client_addr,
                    smoke::PATH,
                    second.server_binding,
                )
                .await
        });
        let mut second_tunnel =
            maverick_client::h3::open(&client, second.client, second.client_binding).await?;
        second_tunnel
            .send_frame(Frame::new(FrameType::OpenTcp, 0, 1, payload), false)
            .await?;
        let rejection = second_tunnel.read_next_frame().await?.unwrap();
        assert_eq!(rejection.frame_type, FrameType::Error);
        assert_eq!(
            ErrorCode::decode(&rejection.payload)?,
            ErrorCode::FlowLimitExceeded
        );
        second_tunnel
            .send_frame(
                Frame::new(FrameType::CloseFlow, 0, 1, bytes::Bytes::new()),
                true,
            )
            .await?;
        assert!(second_tunnel.read_next_frame().await?.is_none());
        second_task.await??;
        assert!(
            tokio::time::timeout(Duration::from_millis(20), origin.accept())
                .await
                .is_err()
        );
        first_tunnel
            .send_frame(
                Frame::new(FrameType::TcpFin, 0, 1, bytes::Bytes::new()),
                true,
            )
            .await?;
        target.shutdown().await?;
        assert_eq!(
            first_tunnel.read_next_frame().await?.unwrap().frame_type,
            FrameType::TcpFin
        );
        assert!(first_tunnel.read_next_frame().await?.is_none());
        first_task.await??;
        first.transport.shutdown().await?;
        second.transport.shutdown().await?;
        Ok::<_, anyhow::Error>(())
    })
    .await?
}

#[tokio::test]
async fn server_half_close_preserves_remaining_upload() -> anyhow::Result<()> {
    for v2 in [false, true] {
        assert_eq!(
            smoke::run_with_mode(v2, smoke::TransferMode::ServerFirst).await?,
            smoke::PAYLOAD_SIZE
        );
    }
    Ok(())
}

#[tokio::test]
async fn transport_loss_after_response_eof_ends_silent_local_upload() -> anyhow::Result<()> {
    use anyhow::Context;
    use maverick_core::h3_channel::FrameChannel;
    use std::time::Duration;
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::{TcpListener, TcpStream},
        sync::{mpsc, oneshot},
    };
    tokio::time::timeout(Duration::from_secs(10), async {
        let connection = proxy::connect(smoke::PATH, smoke::MAX_FRAME).await?;
        let (client, config) = smoke::configs(&connection, true)?;
        let server = maverick_server::h3::Server::new(config)?;
        let origin = TcpListener::bind("127.0.0.1:0").await?;
        let target_addr = origin.local_addr()?;
        let socks = TcpListener::bind("127.0.0.1:0").await?;
        let socks_addr = socks.local_addr()?;
        let FrameChannel {
            outbound,
            mut inbound,
            datagrams,
        } = connection.client;
        let (forward, forwarded) = mpsc::channel(1);
        let (consumed, response_eof) = oneshot::channel();
        let forward_task = tokio::spawn(async move {
            let mut consumed = Some(consumed);
            while let Some(frame) = inbound.recv().await {
                let eof = matches!(&frame, Ok(None));
                forward
                    .send(frame)
                    .await
                    .map_err(|_| anyhow::anyhow!("client frame receiver closed"))?;
                if eof {
                    // Local TCP EOF precedes consumption of HTTP EOF. Wait for
                    // this real transport event to leave the one-frame queue.
                    drop(
                        forward
                            .reserve()
                            .await
                            .context("client did not consume HTTP EOF")?,
                    );
                    if let Some(consumed) = consumed.take() {
                        let _ = consumed.send(());
                    }
                }
            }
            Ok::<_, anyhow::Error>(())
        });
        let server_task = tokio::spawn(async move {
            server
                .serve(
                    connection.server,
                    connection.client_addr,
                    smoke::PATH,
                    connection.server_binding,
                )
                .await
        });
        let client_task = tokio::spawn(async move {
            let (local, _) = socks.accept().await?;
            maverick_client::h3::proxy_socks_connection(
                local,
                &client,
                FrameChannel {
                    outbound,
                    inbound: forwarded,
                    datagrams,
                },
                connection.client_binding,
            )
            .await
        });
        let mut app = TcpStream::connect(socks_addr).await?;
        assert_eq!(smoke::socks_connect(&mut app, target_addr).await?, 0);
        let (mut target, _) = origin.accept().await?;
        target.shutdown().await?;
        assert_eq!(app.read(&mut [0]).await?, 0);
        response_eof.await.context("missing consumed HTTP EOF")?;
        // The local application's upload side remains open and silent.
        connection.transport.shutdown().await?;
        let error = client_task
            .await?
            .expect_err("disconnected client relay must terminate");
        assert!(
            !error.to_string().contains("H3 relay idle timeout"),
            "client retained its local connection until the idle timeout"
        );
        assert!(server_task.await?.is_err());
        forward_task.await??;
        Ok::<_, anyhow::Error>(())
    })
    .await?
}

#[tokio::test]
async fn simultaneous_large_upload_and_download() -> anyhow::Result<()> {
    for v2 in [false, true] {
        assert_eq!(
            smoke::run_with_mode(v2, smoke::TransferMode::Simultaneous).await?,
            smoke::PAYLOAD_SIZE
        );
    }
    Ok(())
}

#[tokio::test]
async fn active_download_survives_longer_than_idle_timeout() -> anyhow::Result<()> {
    assert_eq!(
        smoke::run_with_mode(true, smoke::TransferMode::SlowDownload).await?,
        smoke::PAYLOAD_SIZE
    );
    Ok(())
}

#[tokio::test]
async fn goaway_preserves_the_accepted_tcp_flow() -> anyhow::Result<()> {
    assert_eq!(
        smoke::run_with_mode(true, smoke::TransferMode::GoAway).await?,
        smoke::PAYLOAD_SIZE
    );
    Ok(())
}

#[tokio::test]
async fn goaway_rejecting_current_request_is_reported() -> anyhow::Result<()> {
    use std::time::Duration;
    tokio::time::timeout(Duration::from_secs(3), async {
        let mut connection =
            proxy::connect_with_server_goaway(smoke::PATH, smoke::MAX_FRAME, 0).await?;
        assert!(connection.client.read(smoke::MAX_FRAME).await.is_err());
        let result = connection.transport.shutdown().await.unwrap_err();
        assert!(result.to_string().contains("GOAWAY"));
        Ok::<_, anyhow::Error>(())
    })
    .await?
}

#[tokio::test]
async fn transport_disconnect_releases_target_and_flow_slot() -> anyhow::Result<()> {
    use maverick_core::{
        frame::{OpenTcpPayload, TargetAddr},
        Frame, FrameType,
    };
    use std::{net::Ipv4Addr, time::Duration};
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::TcpListener,
    };
    tokio::time::timeout(Duration::from_secs(10), async {
        let first = proxy::connect(smoke::PATH, smoke::MAX_FRAME).await?;
        let (client, mut config) = smoke::configs(&first, true)?;
        config.users[0].max_concurrent_flows = Some(1);
        let server = maverick_server::h3::Server::new(config)?;
        let origin = TcpListener::bind("127.0.0.1:0").await?;
        let payload = OpenTcpPayload::new(
            TargetAddr::Ipv4(Ipv4Addr::LOCALHOST),
            origin.local_addr()?.port(),
        )
        .encode()?;
        // Reuse the same one-slot server after both kinds of transport loss.
        let mut first = Some(first);
        for (upload_fin, disconnect) in [(false, true), (true, true), (true, false)] {
            let connection = match first.take() {
                Some(connection) => connection,
                None => proxy::connect(smoke::PATH, smoke::MAX_FRAME).await?,
            };
            let server = server.clone();
            let task = tokio::spawn(async move {
                server
                    .serve(
                        connection.server,
                        connection.client_addr,
                        smoke::PATH,
                        connection.server_binding,
                    )
                    .await
            });
            let mut tunnel =
                maverick_client::h3::open(&client, connection.client, connection.client_binding)
                    .await?;
            tunnel
                .send_frame(Frame::new(FrameType::OpenTcp, 0, 1, payload.clone()), false)
                .await?;
            assert_eq!(
                tunnel.read_next_frame().await?.unwrap().frame_type,
                FrameType::WindowUpdate
            );
            let (mut target, _) = origin.accept().await?;
            if upload_fin {
                tunnel
                    .send_frame(
                        Frame::new(FrameType::TcpFin, 0, 1, bytes::Bytes::new()),
                        true,
                    )
                    .await?;
                // This proves upload FIN was consumed, not that the whole
                // target socket was released. Its response direction stays open.
                assert_eq!(target.read(&mut [0]).await?, 0);
            }
            if disconnect {
                connection.transport.shutdown().await?;
                let error = task.await?.expect_err("disconnected flow must terminate");
                assert!(
                    !error.to_string().contains("H3 relay idle timeout"),
                    "disconnected flow retained its slot until the idle timeout"
                );
                assert!(tunnel.read_next_frame().await.is_err());
                if !upload_fin {
                    let mut received = Vec::new();
                    target.read_to_end(&mut received).await?;
                    assert!(received.is_empty());
                }
            } else {
                target.shutdown().await?;
                assert_eq!(
                    tunnel.read_next_frame().await?.unwrap().frame_type,
                    FrameType::TcpFin
                );
                assert!(tunnel.read_next_frame().await?.is_none());
                task.await??;
                connection.transport.shutdown().await?;
            }
        }
        Ok::<_, anyhow::Error>(())
    })
    .await?
}

#[tokio::test]
async fn request_priority_does_not_abort_authenticated_flow() -> anyhow::Result<()> {
    assert_eq!(
        smoke::run_with_peer_input(true, proxy::PeerInput::ClientPriority).await?,
        smoke::PAYLOAD_SIZE
    );
    Ok(())
}

#[tokio::test]
async fn unused_push_metadata_does_not_change_authenticated_flow() -> anyhow::Result<()> {
    for peer in [
        proxy::PeerInput::ClientPushControls,
        proxy::PeerInput::ServerPushPromise,
    ] {
        assert_eq!(
            smoke::run_with_peer_input(true, peer).await?,
            smoke::PAYLOAD_SIZE
        );
    }
    Ok(())
}

#[tokio::test]
async fn peer_controls_do_not_bypass_authentication() -> anyhow::Result<()> {
    rejected_before_origin("priority_wrong_secret").await?;
    rejected_before_origin("push_wrong_secret").await
}

#[tokio::test]
async fn control_metadata_is_not_delivered_as_maverick_data() -> anyhow::Result<()> {
    use maverick_core::{Frame, FrameType};
    use std::time::Duration;
    for peer in [
        proxy::PeerInput::ClientPriority,
        proxy::PeerInput::ClientPushControls,
        proxy::PeerInput::ServerPushPromise,
    ] {
        let mut connection =
            proxy::connect_with_peer_input(smoke::PATH, smoke::MAX_FRAME, peer).await?;
        let (sender, receiver) = if matches!(peer, proxy::PeerInput::ServerPushPromise) {
            (&connection.server, &mut connection.client)
        } else {
            (&connection.client, &mut connection.server)
        };
        // No authentication or application bytes have been sent. Consuming
        // control metadata must neither create nor complete a Maverick frame.
        assert!(
            tokio::time::timeout(Duration::from_millis(30), receiver.read(smoke::MAX_FRAME))
                .await
                .is_err()
        );
        let frame = Frame::new(
            FrameType::TcpData,
            0,
            1,
            bytes::Bytes::from_static(b"explicit-data-only"),
        );
        sender.send(frame.clone(), true, smoke::MAX_FRAME).await?;
        assert_eq!(
            tokio::time::timeout(Duration::from_secs(2), receiver.read(smoke::MAX_FRAME)).await??,
            Some(frame)
        );
        assert!(
            tokio::time::timeout(Duration::from_secs(2), receiver.read(smoke::MAX_FRAME))
                .await??
                .is_none()
        );
        connection.transport.shutdown().await?;
    }
    Ok(())
}
