use super::native_udp::{packet, socks_udp};
use super::*;
use tokio::net::UdpSocket;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn public_generated_h3_configs_relay_and_cleanup() -> Result<()> {
    generated_pair_relays("--quiche-h3").await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn public_generated_auto_configs_relay_and_cleanup() -> Result<()> {
    generated_pair_relays("--auto-h3").await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn direct_and_protected_h2_profiles_relay_after_import() -> Result<()> {
    generated_pair_relays("--h2").await?;
    generated_pair_relays("--relay").await
}

async fn generated_pair_relays(flag: &str) -> Result<()> {
    let auto = flag == "--auto-h3";
    let protected = flag == "--relay";
    let fixed_h3 = flag == "--quiche-h3";
    let h3 = auto || fixed_h3;
    timeout(Duration::from_secs(90), async {
        let fixture = Fixture::new()?;
        let dir = fixture.directory.path();
        let mut args = vec!["gen-config", flag];
        if protected {
            args.extend([
                "--origin-name",
                "localhost",
                "--origin-cert",
                "cert.pem",
                "--origin-ca",
                "ca.pem",
            ]);
        }
        let output = Command::new(tested_cli())
            .args(args)
            .current_dir(fixture.directory.path())
            .output()
            .context("run public config generator")?;
        ensure!(
            output.status.success(),
            "config generator failed with status {:?}",
            output.status.code()
        );

        // Use the generated pair, including its carrier and shared credentials.
        // Change only local test endpoints, TLS files, egress and observation.
        let server_path = fixture.directory.path().join("server.generated.yaml");
        let server_config = std::fs::read_to_string(&server_path)?
            .replacen("listen: \"0.0.0.0:443\"", "listen: \"127.0.0.1:0\"", 1)
            .replacen("./certs/fullchain.pem", "cert.pem", 1)
            .replacen("./certs/privkey.pem", "key.pem", 1)
            .replacen("allow_loopback: false", "allow_loopback: true", 1)
            .replacen(
                "metrics:\n  enabled: false\n  listen: \"127.0.0.1:19090\"",
                "metrics:\n  enabled: true\n  listen: \"127.0.0.1:0\"",
                1,
            );
        let parsed_server = maverick_core::ServerConfig::from_yaml_str(&server_config)?;
        ensure!(
            parsed_server.advanced.quiche_h3 == fixed_h3
                && parsed_server.advanced.dual_h2_h3 == auto
                && parsed_server.advanced.end_to_end == protected,
            "generator selected the wrong server policy"
        );
        let loopback: SocketAddr = "127.0.0.1:0".parse()?;
        ensure!(
            parsed_server.listen == loopback
                && parsed_server
                    .metrics
                    .as_ref()
                    .is_some_and(|metrics| metrics.enabled && metrics.listen == loopback),
            "generated server test listeners must use ephemeral loopback ports"
        );
        std::fs::write(&server_path, server_config)?;
        let mut server = Cli::start(fixture.directory.path(), "server", "server.generated.yaml")?;
        let address = server
            .ready(if auto {
                DUAL_SERVER_READY
            } else if fixed_h3 {
                SERVER_READY
            } else {
                H2_SERVER_READY
            })
            .await?;
        let metrics = server.ready(METRICS_READY).await?;

        let client_path = fixture.directory.path().join("client.generated.yaml");
        let client_config = std::fs::read_to_string(&client_path)?
            .replacen("example.com:443", &address.to_string(), 1)
            .replacen(
                "server_name: \"example.com\"",
                "server_name: \"localhost\"",
                1,
            )
            .replacen("ca_cert: null", "ca_cert: \"ca.pem\"", 1);
        std::fs::write(&client_path, client_config)?;
        let profile = Command::new(tested_cli())
            .current_dir(dir)
            .args([
                "config-uri",
                "export",
                "--portable",
                "--client",
                "client.generated.yaml",
                "--credential-file",
                "handoff.key",
                "--output",
                "handoff.uri",
            ])
            .output()?;
        ensure!(
            profile.status.success() && profile.stdout.is_empty(),
            "export failed"
        );
        let mut args = vec![
            "config-uri",
            "import",
            "--uri",
            "-",
            "--credential-file",
            "handoff.key",
            "--ca-cert",
            "ca.pem",
            "--output",
            "imported.yaml",
        ];
        if protected {
            args.extend(["--origin-ca", "ca.pem"]);
        }
        let imported = Command::new(tested_cli())
            .current_dir(dir)
            .args(args)
            .stdin(std::fs::File::open(dir.join("handoff.uri"))?)
            .output()?;
        ensure!(imported.status.success(), "import failed");
        // Only listener settings change after the transfer.
        let client_path = dir.join("imported.yaml");
        let client_config = std::fs::read_to_string(&client_path)?
            .replacen("127.0.0.1:1080", "127.0.0.1:0", 1)
            .replacen("127.0.0.1:18080", "127.0.0.1:0", 1)
            .replacen(
                "http_connect:\n    enabled: false",
                "http_connect:\n    enabled: true",
                1,
            );
        let parsed_client = maverick_core::ClientConfig::from_yaml_str(&client_config)?;
        ensure!(
            parsed_client.advanced.quiche_h3 == fixed_h3
                && parsed_client.advanced.auto_h3 == auto
                && parsed_client.advanced.end_to_end.is_some() == protected,
            "imported client selected the wrong policy"
        );
        ensure!(
            parsed_client.server.address == address.to_string()
                && parsed_client.local.socks5.listen == loopback
                && parsed_client
                    .local
                    .http_connect
                    .as_ref()
                    .is_some_and(|http| http.enabled && http.listen == Some(loopback)),
            "generated client test endpoints must use the loopback fixture"
        );
        std::fs::write(&client_path, client_config)?;
        let mut flags = vec!["--report", "stats.json"];
        let input = if protected {
            // The service directory holds different files with both of the
            // staged names. Only the handoff directory has the right issuer.
            let staged = Command::new(tested_cli())
                .current_dir(dir)
                .args(["doctor", "-c", "imported.yaml", "--stage", "handoff"])
                .output()?;
            ensure!(staged.status.success());
            for name in ["server.pem", "origin.pem"] {
                ensure!(dir.join("handoff").join(name).is_file());
                std::fs::copy(dir.join("wrong-ca.pem"), dir.join(name))?;
            }
            flags.push("--relative-to-config");
            "handoff/client.yaml"
        } else {
            "imported.yaml"
        };
        let mut client = Cli::spawn(dir, "client", input, &flags, None)?;
        let socks = client.ready(SOCKS_READY).await?;
        let http = client.ready(HTTP_READY).await?;
        if h3 {
            pooled_flows(socks, http, metrics)
                .await
                .context("public H3 config forwarding")?;
        } else {
            super::resilience::healthy_pair(socks, http).await?;
        }
        let (control, app) = socks_udp(socks).await?;
        let target = UdpSocket::bind("127.0.0.1:0").await?;
        let address = target.local_addr()?;
        app.send(&packet(address, b"one")).await?;
        let mut data = [0; 128];
        let (n, peer) = target.recv_from(&mut data).await?;
        ensure!(&data[..n] == b"one");
        for reply in [b"first".as_slice(), b"second"] {
            target.send_to(reply, peer).await?;
            let n = app.recv(&mut data).await?;
            ensure!(data[..n] == packet(address, reply));
        }
        drop(control);
        if protected {
            soak::wait_for_idle(metrics, Some(2)).await?;
        } else if h3 {
            soak::wait_for_idle(metrics, Some(0)).await?;
        } else {
            soak::wait_for_drained(metrics, h3).await?;
        }
        client.stop("-TERM").await?;
        soak::wait_for_drained(metrics, true).await?;
        let stats: serde_json::Value =
            serde_json::from_slice(&std::fs::read(dir.join("stats.json"))?)?;
        ensure!(stats["tcp"]["last_admitted_carrier"] == if h3 { "h3" } else { "h2" });
        ensure!(
            stats["udp"]["last_session_carrier"] == if h3 { "h3_native" } else { "h2_reliable" }
        );
        ensure!(stats["udp"]["target_replies"] == 2);
        if h3 {
            ensure!(stats["h3_pool"]["connections_created"] == 1);
            ensure!(stats["h3_pool"]["streams_reused"] == 4);
        }
        Ok::<_, anyhow::Error>(())
    })
    .await
    .context("generated config test timed out")?
}
