//! Test peer for the Mac revision lifecycle. The Menu test owns the private
//! working directory and starts the actual client with its reviewed document.
use super::*;
use serde_json::{json, Value};
use std::fs;
use tokio::net::UdpSocket;

#[tokio::test]
#[ignore = "started by the isolated Mac credential test"]
async fn revision_peer() -> Result<()> {
    ensure!(std::env::var("MAVERICK_REVISION_PEER")? == "1");
    let fixture = Fixture::for_transport(false, 8)?;
    let dir = fixture.directory.path();
    fixture.server_config_with_metrics(false)?;
    let server_input = fs::read_to_string(dir.join("server.yaml"))?;
    let mut config = maverick_core::ServerConfig::from_yaml_str(&server_input)?;
    config.tls.cert_path = dir.join("cert.pem");
    config.tls.key_path = dir.join("key.pem");
    // A successful exchange with the wrong revision must fail the test.
    // Each peer accepts just one slot and reports its own admissions.
    let original = maverick_server::start_server(config.clone()).await?;
    let secret = SecretString::generate();
    config.users[0].id = "replacement".into();
    config.users[0].secret = secret.clone();
    let replacement = maverick_server::start_server(config).await?;
    let result = timeout(
        Duration::from_secs(40),
        drive(&fixture, &original, &replacement, &secret),
    )
    .await;
    let rejections = original.rejected_client_hellos() + replacement.rejected_client_hellos();
    let (first, second) = tokio::join!(original.shutdown(), replacement.shutdown());
    first?;
    second?;
    result.context("Mac revision peer timed out")??;
    ensure!(rejections == 0, "unexpected authentication fallback");
    Ok(())
}

async fn drive(
    fixture: &Fixture,
    original: &maverick_server::ServerHandle,
    replacement: &maverick_server::ServerHandle,
    secret: &SecretString,
) -> Result<()> {
    let metrics = [
        original
            .metrics_addr
            .context("original metrics unavailable")?,
        replacement
            .metrics_addr
            .context("update metrics unavailable")?,
    ];
    let dir = fixture.directory.path();
    let root = Path::new(".");
    fixture.client_config("base.yaml", original.local_addr, false, Fault::None)?;
    let source = fs::read_to_string(dir.join("base.yaml"))?;
    let mut client: Value = serde_saphyr::from_str(&source)?;
    client["advanced"]["udp_policy"] = json!("allow_reliable");
    // Only the active slot is accepted in the original. The new client
    // must use its scheduled slot. The unused credentials have no account.
    client["auth"]["rotation"]["auto_switch"] = json!(true);
    client["auth"]["rotation"]["next"] = json!({
        "id": "not-yet-active", "secret": SecretString::generate().expose_secret(),
        "not_before": "2100-01-01T00:00:00Z"
    });
    private_file(root, "original.yaml", serde_json::to_vec(&client)?)?;
    client["server"]["address"] = json!(replacement.local_addr);
    client["server"]["credential_id"] = json!("retired");
    client["server"]["secret"] = json!(SecretString::generate().expose_secret());
    client["auth"]["rotation"]["next"] = json!({
        "id": "replacement", "secret": secret.expose_secret(),
        "not_before": "2000-01-01T00:00:00Z"
    });
    private_file(root, "update.yaml", serde_json::to_vec(&client)?)?;
    private_file(root, "ca.pem", fs::read(dir.join("ca.pem"))?)?;
    private_file(root, "ready", [])?;

    for (phase, expected) in [
        ("original", [2, 0]),
        ("update", [2, 2]),
        ("rollback", [4, 2]),
    ] {
        let port_file = root.join(format!("{phase}.port"));
        while !port_file.try_exists()? {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        let port: u16 = fs::read_to_string(port_file)?.parse()?;
        ensure!(port != 0);
        let socks = SocketAddr::from(([127, 0, 0, 1], port));
        let payload = phase.as_bytes();
        let tcp = TcpListener::bind("127.0.0.1:0").await?;
        tokio::try_join!(
            async { echo(tcp.accept().await?.0).await },
            exchange(socks, tcp.local_addr()?, false, payload)
        )?;
        let (_control, app) = native_udp::socks_udp(socks).await?;
        let target = UdpSocket::bind("127.0.0.1:0").await?;
        let wire = native_udp::packet(target.local_addr()?, payload);
        app.send(&wire).await?;
        let mut buf = [0; 128];
        let (n, peer) = target.recv_from(&mut buf).await?;
        ensure!(&buf[..n] == payload, "wrong revision request");
        target.send_to(payload, peer).await?;
        let n = app.recv(&mut buf).await?;
        ensure!(buf[..n] == wire, "wrong revision reply");
        // One successful TCP and one UDP authentication per launch.
        for (addr, count) in metrics.into_iter().zip(expected) {
            ensure!(
                soak::metrics(addr).await?["authenticated_sessions"] == count,
                "wrong peer or unexpected admissions during {phase}"
            );
        }
        private_file(root, &format!("{phase}.passed"), [])?;
    }
    Ok(())
}
