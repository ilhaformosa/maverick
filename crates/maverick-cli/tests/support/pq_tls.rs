use super::*;

async fn echo_flow(socks: SocketAddr) -> Result<()> {
    let target = TcpListener::bind("127.0.0.1:0").await?;
    let address = target.local_addr()?;
    timeout(Duration::from_secs(10), async {
        tokio::try_join!(
            async { echo(target.accept().await?.0).await },
            exchange(socks, address, false, b"pq loopback")
        )?;
        Ok::<_, anyhow::Error>(())
    })
    .await?
}

#[tokio::test]
async fn pq_tls_reports_direct_groups_and_auto_fallback() -> Result<()> {
    for (h3, automatic, leg) in [
        (false, false, "outer_h2"),
        (true, false, "outer_h3"),
        (false, true, "outer_h2"),
    ] {
        let f = Fixture::for_transport(h3, 4)?;
        let dir = f.directory.path();
        f.server_config(false)?;
        let mut server = Cli::start(dir, "server", "server.yaml")?;
        let addr = server
            .ready(if h3 { SERVER_READY } else { H2_SERVER_READY })
            .await?;
        f.client_config("client.yaml", addr, false, Fault::None)?;
        if automatic {
            let file = dir.join("client.yaml");
            let yaml = std::fs::read_to_string(&file)?.replace("quiche_h3: false", "auto_h3: true");
            std::fs::write(file, yaml)?;
        }
        let (events, mut recv) = mpsc::unbounded_channel();
        let mut client = Cli::spawn(
            dir,
            "client",
            "client.yaml",
            &["--diagnose-tls"],
            Some(events),
        )?;
        let socks = client.ready(SOCKS_READY).await?;
        client.ready(HTTP_READY).await?;
        echo_flow(socks).await?;
        let event = timeout(Duration::from_secs(3), recv.recv())
            .await?
            .context("missing TLS observation")?;
        ensure!(
            event == format!("{leg} version=tls13 group=x25519_mlkem768 kind=full"),
            "unexpected TLS observation: {event}"
        );
    }
    Ok(())
}
