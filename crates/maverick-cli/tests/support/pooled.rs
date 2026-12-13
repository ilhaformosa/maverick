//! Loopback evidence for independent requests on the same HTTP/3 connection.
use super::*;
use maverick_core::config::MetricsConfig;
use std::net::Ipv4Addr;

pub(super) async fn server(f: &Fixture, flows: u32) -> Result<maverick_server::ServerHandle> {
    let mut config = selection::server_config(f)?;
    config.advanced.max_concurrent_connections = 1;
    config.advanced.max_concurrent_connections_per_source = 1;
    config.advanced.pre_auth_max_concurrent = 1;
    config.maverick.max_concurrent_flows_per_user = flows;
    config.metrics = Some(MetricsConfig {
        enabled: true,
        listen: "127.0.0.1:0".parse()?,
    });
    maverick_server::start_server(config).await
}

async fn connect(proxy: SocketAddr) -> Result<(TcpStream, TcpStream)> {
    let target = TcpListener::bind("127.0.0.1:0").await?;
    let (local, status) = socks_connect(proxy, target.local_addr()?).await?;
    ensure!(status == 0, "pooled stream rejected");
    Ok((local, target.accept().await?.0))
}

async fn check_pair((local, remote): &mut (TcpStream, TcpStream), byte: u8) -> Result<()> {
    local.write_u8(byte).await?;
    ensure!(remote.read_u8().await? == byte);
    remote.write_u8(!byte).await?;
    ensure!(local.read_u8().await? == !byte);
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn independent_tcp_targets_limits_and_idle_retirement() -> Result<()> {
    timeout(Duration::from_secs(30), async {
        for auto in [false, true] {
            let fixture = Fixture::new()?;
            let server = server(&fixture, 2).await?;
            let metrics = server.metrics_addr.context("metrics unavailable")?;
            let mut config = selection::client_config(&fixture, server.local_addr, Fault::None, 0)?;
            config.advanced.h3_pool_size = Some(1);
            config.advanced.quiche_h3 = !auto;
            config.advanced.auto_h3 = auto;
            let client = maverick_client::start_client(config).await?;
            let proxy = client.local_addr;
            let mut first = connect(proxy).await?;
            let mut second = connect(proxy).await?;
            first.0.write_u8(19).await?;
            second.0.write_u8(29).await?;
            ensure!(second.1.read_u8().await? == 29 && first.1.read_u8().await? == 19);

            let blocked = TcpListener::bind("127.0.0.1:0").await?;
            let (_, status) = socks_connect(proxy, blocked.local_addr()?).await?;
            ensure!(status != 0, "per-user flow limit was bypassed");
            ensure!(timeout(Duration::from_millis(60), blocked.accept())
                .await
                .is_err());
            let state = soak::metrics(metrics).await?;
            ensure!(state["active_connections"] == 1 && state["active_pre_auth"] == 0);
            ensure!(state["active_flows"] == 2 && state["authenticated_sessions"] == 3);
            ensure!(state["flow_limit_rejections"] == 1 && state["tcp_flows"] == 2);
            check_pair(&mut first, 71).await?;

            // Cancel a large download after half-closing its upload.
            second.0.shutdown().await?;
            ensure!(second.1.read(&mut [0]).await? == 0);
            second.1.write_all(&[3; 8192]).await?;
            second.0.read_u8().await?;
            drop(second.0);
            timeout(Duration::from_secs(3), async {
                while second.1.write_all(&[7; 16384]).await.is_ok() {}
                while soak::metrics(metrics).await?["active_flows"] != 1 {
                    tokio::time::sleep(Duration::from_millis(10)).await;
                }
                Ok::<_, anyhow::Error>(())
            })
            .await
            .context("cancellation retained the second stream")??;
            check_pair(&mut first, 91).await?;
            upload_after_target_fin(proxy).await?;
            check_pair(&mut first, 101).await?;
            let before_idle = client.connection_snapshot();
            ensure!(before_idle.h3_connections == 1 && before_idle.h3_streams_reused == 3);
            ensure!(before_idle.tcp_h2 == 0 && before_idle.h3_idle_replacements == 0);
            tokio::try_join!(transfer(first.0, 30, 40), transfer(first.1, 40, 30))?;
            soak::wait_for_drained(metrics, true).await?;
            let mut reopened = connect(proxy).await?;
            check_pair(&mut reopened, 105).await?;
            ensure!(client.connection_snapshot().h3_connections == 2);
            drop(reopened);
            client.shutdown().await?;
            server.shutdown().await?;
        }
        Ok::<_, anyhow::Error>(())
    })
    .await
    .context("pooled TCP test timed out")?
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn replay_and_auth_timeout_on_siblings_leave_the_first_target_live() -> Result<()> {
    use maverick_client::transport::{self, TunnelRequestSender};
    use maverick_core::{
        auth::{ClientHelloV2, ClientHelloV2Params, FEATURE_TLS_CHANNEL_BINDING},
        frame::{Frame, FrameType, OpenTcpPayload, TargetAddr, DEFAULT_MAX_FRAME_SIZE as MAX},
    };
    timeout(Duration::from_secs(15), async {
        let fixture = Fixture::new()?;
        let server = server(&fixture, 3).await?;
        let metrics = server.metrics_addr.context("metrics unavailable")?;
        let config = selection::client_config(&fixture, server.local_addr, Fault::None, 0)?;
        let TunnelRequestSender::H3(mut first) = transport::connect(&config).await? else {
            bail!("expected H3");
        };
        let requester = first.requester.take().context("missing shared connection")?;
        let hello = ClientHelloV2::new_with_channel_binding(ClientHelloV2Params {
            credential_hint: config.server.credential_id.as_bytes().to_vec(),
            secret: &config.server.secret,
            auth_epoch: maverick_core::config::parse_auth_epoch(
                config.auth.rotation.active_epoch.as_deref().context("missing epoch")?)?,
            tunnel_path: &config.server.tunnel_path,
            mode: config.mode,
            feature_flags: FEATURE_TLS_CHANNEL_BINDING,
            rotation_flags: 0,
            channel_binding: Some(first.binding),
        })?;
        let frame = Frame::new(FrameType::ClientHello, 0, 0, hello.encode()?);
        first.channel.send(frame.clone(), false, MAX).await?;
        ensure!(matches!(first.channel.read(MAX).await?, Some(f) if f.frame_type == FrameType::ServerHello));
        let target = TcpListener::bind("127.0.0.1:0").await?;
        let open = OpenTcpPayload::new(TargetAddr::Ipv4(Ipv4Addr::LOCALHOST), target.local_addr()?.port());
        first.channel.send(Frame::new(FrameType::OpenTcp, 0, 1, open.encode()?), false, MAX).await?;
        ensure!(matches!(first.channel.read(MAX).await?, Some(f) if f.frame_type == FrameType::WindowUpdate));
        let mut peer = target.accept().await?.0;

        let mut replay = requester.open().await?.context("missing replay channel")?;
        replay.channel.send(frame, false, MAX).await?;
        ensure!(!matches!(replay.channel.read(MAX).await, Ok(Some(_))), "replayed hello was accepted");
        let mut stalled = requester.open().await?.context("missing timeout channel")?;
        ensure!(!matches!(stalled.channel.read(MAX).await, Ok(Some(_))), "silent stream was admitted");
        let fresh = requester.open().await?.context("missing fresh channel")?;
        let _new = maverick_client::h3::open(&config, fresh.channel, fresh.binding).await?;
        peer.write_all(b"still active").await?;
        let data = first.channel.read(MAX).await?.context("first stream was closed")?;
        ensure!(data.frame_type == FrameType::TcpData && data.payload == b"still active"[..]);
        let state = soak::metrics(metrics).await?;
        ensure!(state["authenticated_sessions"] == 2 && state["unauthenticated_rejections"] == 2);
        ensure!(state["active_pre_auth"] == 0 && state["active_connections"] == 1);
        server.shutdown().await
    }).await.context("per-request authentication test timed out")?
}
