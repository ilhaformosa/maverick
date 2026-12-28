use super::*;
use serde_json::Value;

async fn doctor(dir: &Path, args: &[&str], reason: Option<&str>) -> Result<Value> {
    let mut command = vec!["doctor", "--json"];
    command.extend_from_slice(args);
    let output = cli(dir, &command, None).await?;
    ensure!(
        output.status.success() == reason.is_none(),
        "doctor returned an unexpected status for {reason:?}"
    );
    let result: Value = serde_json::from_slice(&output.stdout)?;
    ensure!(
        result["ok"] == reason.is_none() && result["reason"].as_str() == reason,
        "unexpected outcome when checking {reason:?}"
    );
    ensure!(result["remote"] == "unverified" && result["system_routing_changed"] == false);
    ensure!(result["compiled_h3"] == cfg!(feature = "experimental-h3"));
    for bytes in [output.stdout, output.stderr] {
        let text = String::from_utf8(bytes)?;
        for private in [
            "private-test-user",
            "scheduled-private-id",
            "private-tunnel",
            "test-client.yaml",
            "private-key",
            SecretString::PREFIX,
        ] {
            ensure!(
                !text.contains(private),
                "sensitive material in doctor output"
            );
        }
        if !args.contains(&"--private-preview") {
            ensure!(!text.contains("private.example.invalid") && !text.contains("127.0.0.1"));
            ensure!(!text.contains("credential_schedule") && !text.contains("next_at"));
        }
    }
    Ok(result)
}

#[tokio::test]
async fn practice_and_offline_check_keep_separate_claims() -> Result<()> {
    let tmp = TempDir::new()?;
    let d = tmp.path();
    let practice = doctor(d, &[], None).await?;
    ensure!(practice["check"] == "loopback" && practice.get("configured").is_none());
    let paths = practice["paths"]
        .as_array()
        .context("missing local results")?;
    ensure!(
        paths.len()
            == if cfg!(feature = "experimental-h3") {
                19
            } else {
                7
            }
    );
    for route in ["h2", "h3", "auto"] {
        if route != "h2" && !cfg!(feature = "experimental-h3") {
            continue;
        }
        let passed: Vec<_> = paths
            .iter()
            .filter(|p| p["route"] == route && p["ok"] == true)
            .filter_map(|p| p["path"].as_str())
            .collect();
        let mut expected = vec![
            "login_rejected",
            "socks_tcp",
            "sdk_udp",
            "socks_udp",
            "http_connect",
        ];
        if route == "h2" {
            expected.push("dns");
        }
        expected.push("shutdown");
        ensure!(passed == expected);
    }
    ensure!(fs::read_dir(d)?.next().is_none());
    let input = client_yaml(&SecretString::generate());
    private_file(&d.join("test-client.yaml"), &input)?;
    let args = ["-c", "test-client.yaml"];
    let checked = doctor(d, &args, None).await?;
    ensure!(checked["check"] == "configuration" && checked["port_availability"] == "unverified");
    ensure!(checked.get("private").is_none() && checked["staged"] == false);
    let preview = doctor(d, &["-c", "test-client.yaml", "--private-preview"], None).await?;
    ensure!(preview["private"]["name"] == "private.example.invalid");
    let plain = cli(d, &["doctor", "-c", "test-client.yaml"], None).await?;
    let text = std::str::from_utf8(&plain.stdout)?;
    ensure!(plain.status.success() && text.contains("offline") && text.contains("unverified"));
    ensure!(!text.contains("private.example") && !text.contains(SecretString::PREFIX));
    let mut variants = vec![
        ("config", format!("{input}unsupported-key: private-key\n")),
        ("config", format!("{input}version: 1\n")),
        ("config", format!("{input}advanced:\n  connect_timeout_ms: 05000\n")),
        ("config", format!("{input}advanced:\n  connect_timeout_ms: 30\n  connect_timeout_ms: 50\n")),
        ("credential", input.replace(SecretString::PREFIX,"invalid-")),
        ("credential", input.lines().filter(|line| !line.starts_with("  secret:")).collect::<Vec<_>>().join("\n")),
        ("credential", input.replace("  credential_id: private-test-user\n", "")),
        ("credential", format!("{input}auth:\n  rotation:\n    auto_switch: true\n")),
        ("credential", format!("{input}auth:\n  rotation:\n    next:\n      id: scheduled-private-id\n      not_before: '2031-01-01T00:00:00Z'\n")),
        ("credential", format!("{input}auth:\n  rotation:\n    next:\n      secret: '{}'\n      not_before: '2031-01-01T00:00:00Z'\n", SecretString::generate().expose_secret())),
        ("config", input.replace("  server_name: private.example.invalid\n", "")),
        ("endpoint", input.replace("invalid:443","invalid:0")),
        ("endpoint", input.replace("invalid:443","invalid")),
        ("endpoint", input.replace("server_name: private.example.invalid","server_name: bad..example")),
        ("endpoint", format!("{input}advanced:\n  end_to_end:\n    server_name: bad..origin\n    cert_pin: sha256/AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA\n")),
        ("listener_scope", format!("{input}advanced:\n  allow_non_loopback_listeners: true\n")),
        ("listener_overlap", input.replace("127.0.0.1:0'\n", "127.0.0.1:1081'\n  http_connect:\n    enabled: true\n    listen: '127.0.0.1:1081'\n")),
        ("outer_ca", format!("{input}  ca_cert: absent.pem\n")),
    ];
    if !cfg!(feature = "experimental-h3") {
        variants.push((
            "unsupported",
            format!("{input}advanced:\n  auto_h3: true\n"),
        ));
    }
    for (reason, yaml) in variants {
        fs::write(d.join("test-client.yaml"), yaml)?;
        doctor(
            d,
            &["-c", "test-client.yaml", "--stage", "unused"],
            Some(reason),
        )
        .await?;
        ensure!(!d.join("unused").exists());
        if reason == "endpoint" {
            let message = "client endpoint or certificate name is invalid";
            let mut check = vec!["check-config", "--kind", "client", "-c", "test-client.yaml"];
            expect_check_error(d, &check, message).await?;
            check.extend(["--explain", "--check-local"]);
            expect_check_error(d, &check, message).await?;
            expect_check_error(d, &["client", "-c", "test-client.yaml"], message).await?;
        }
        if matches!(reason, "unsupported" | "endpoint") {
            let control = cli(
                d,
                &["client", "-c", "test-client.yaml", "--control-stdio"],
                None,
            )
            .await?;
            let event: Value = serde_json::from_slice(&control.stdout)?;
            let expected = if reason == "endpoint" {
                "config"
            } else {
                reason
            };
            ensure!(!control.status.success() && event["reason"] == expected);
        }
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(
            d.join("test-client.yaml"),
            fs::Permissions::from_mode(0o644),
        )?;
        doctor(d, &args, Some("permission")).await?;
    }
    Ok(())
}

#[tokio::test]
async fn local_review_explains_a_new_authentication_without_identifiers() -> Result<()> {
    let tmp = TempDir::new()?;
    let d = tmp.path();
    let input = client_yaml(&SecretString::generate());
    let path = d.join("test-client.yaml");
    let args = ["-c", "test-client.yaml", "--private-preview"];
    private_file(&path, &input)?;
    let plain = doctor(d, &args, None).await?;
    let schedule = &plain["private"]["credential_schedule"];
    ensure!(schedule["next_at"].is_null() && schedule["using_next"] == false);
    let next = SecretString::generate();
    for (automatic, when, expected) in [
        (false, "2000-01-01T00:00:00Z", false),
        (true, "2000-01-01T02:00:00+02:00", true),
        (true, "2000-01-01T02:00:00.999+02:00", true),
        (false, "2000-01-01T00:00:00.900Z", false),
        (true, "2099-01-01T00:00:00Z", false),
    ] {
        let yaml = format!(
            "{input}\nauth:\n  rotation:\n    auto_switch: {automatic}\n    next_credential_id: test-upcoming-id\n    next:\n      id: test-upcoming-id\n      secret: '{}'\n      not_before: '{when}'\n",
            next.expose_secret()
        );
        fs::write(&path, &yaml)?;
        let preview = doctor(d, &args, None).await?;
        let s = &preview["private"]["credential_schedule"];
        ensure!(s["automatic"] == automatic && s["using_next"] == expected);
        ensure!(s["next_referenced"] == true && s["checked_at"].is_i64());
        ensure!(
            s["next_at"]
                == if when.starts_with("2000") {
                    946_684_800_i64
                } else {
                    4_070_908_800_i64
                }
        );
        ensure!(!preview.to_string().contains("test-upcoming-id"));
        doctor(d, &args[..2], None).await?;
    }
    Ok(())
}

#[tokio::test]
async fn copy_preserves_rotation_keeps_trust_and_never_overwrites() -> Result<()> {
    let tmp = TempDir::new()?;
    let d = tmp.path();
    let active = SecretString::generate();
    let next = SecretString::generate();
    let mut yaml = client_yaml(&active);
    yaml.push_str(&format!("  ca_cert: issuer.pem\nauth:\n  rotation:\n    active_epoch: '2026062901'\n    next_credential_id: rotated\n    next:\n      id: rotated\n      secret: '{}'\n      not_before: '2026-07-01T00:00:00Z'\n",next.expose_secret()));
    private_file(&d.join("test-client.yaml"), &yaml)?;
    let cert = rcgen::generate_simple_self_signed(vec!["localhost".into()])?
        .cert
        .pem();
    let source = d.join("issuer.pem");
    let args = ["-c", "test-client.yaml", "--stage", "first"];
    for rejected in ["invalid".to_owned(), format!("{cert}\nprivate-key\n")] {
        fs::write(&source, rejected)?;
        doctor(d, &args, Some("outer_ca")).await?;
        ensure!(!d.join("first").exists());
    }
    fs::write(&source, &cert)?;
    let saved = doctor(d, &args, None).await?;
    ensure!(saved["trust"]["outer_ca"] == true && saved["staged"] == true);
    let first = d.join("first");
    let yaml_path = first.join("client.yaml");
    let restored = ClientConfig::from_yaml_str(&fs::read_to_string(&yaml_path)?)?;
    ensure!(
        restored.server.secret == active && restored.auth.rotation.next.unwrap().secret == next
    );
    ensure!(restored.server.ca_cert.as_deref() == Some(Path::new("server.pem")));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        for p in [&first, &yaml_path, &first.join("server.pem")] {
            ensure!(p.metadata()?.permissions().mode() & 0o077 == 0);
        }
    }
    let before = fs::read(&yaml_path)?;
    fs::write(
        d.join("test-client.yaml"),
        client_yaml(&SecretString::generate()),
    )?;
    doctor(d, &args, Some("conflict")).await?;
    doctor(d, &["-c", "test-client.yaml", "--stage", "second"], None).await?;
    fs::write(&source, "replaced")?;
    ensure!(
        fs::read(yaml_path)? == before && fs::read_to_string(first.join("server.pem"))? == cert
    );
    doctor(&first, &["-c", "client.yaml"], None).await?;
    Ok(())
}

#[cfg(unix)]
#[tokio::test]
async fn private_session_uses_only_the_inherited_channel() -> Result<()> {
    use std::os::{fd::OwnedFd, unix::net::UnixStream};
    use tokio::io::AsyncReadExt;
    let tmp = TempDir::new()?;
    let dir = tmp.path();
    let file = dir.join("test-client.yaml");
    let input = client_yaml(&SecretString::generate());
    private_file(&file, &input)?;
    let args = [
        "-c",
        "test-client.yaml",
        "--private-preview",
        "--session-preview",
        "--stage",
        "unavailable",
    ];
    doctor(dir, &args, Some("session")).await?;
    ensure!(!dir.join("unavailable/client.yaml").exists());

    let (parent, child) = UnixStream::pair()?;
    parent.set_nonblocking(true)?;
    parent.shutdown(std::net::Shutdown::Write)?;
    let mut socket = tokio::net::UnixStream::from_std(parent)?;
    let mut frame = Vec::new();
    let mut command = Command::new(
        std::env::var_os("MAVERICK_CANDIDATE_CLI")
            .unwrap_or_else(|| env!("CARGO_BIN_EXE_maverick").into()),
    );
    let pending = command
        .current_dir(dir)
        .kill_on_drop(true)
        .args(["doctor", "--json"])
        .args(&args[..5])
        .arg("checked")
        .stdin(Stdio::from(OwnedFd::from(child)))
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    drop(command);
    let (result, _) = timeout(Duration::from_secs(10), async {
        tokio::try_join!(pending.wait_with_output(), socket.read_to_end(&mut frame))
    })
    .await??;
    ensure!(result.status.success() && result.stderr.is_empty());
    ensure!(serde_json::from_slice::<Value>(&result.stdout)?["session_frame"] == 1);
    ensure!(!String::from_utf8(result.stdout)?.contains(SecretString::PREFIX));
    ensure!(fs::read_dir(dir.join("checked"))?.next().is_none());
    ensure!(frame.len() == input.len() + 8 && frame[8..] == *input.as_bytes());

    // There must be no fallback to a file when a parent's startup data
    // is incomplete. Follow a complete document by a normal status request.
    let start = ["client", "--control-stdio", "--session-config"];
    let rejected = cli(dir, &start, Some(&frame[..frame.len() - 1])).await?;
    ensure!(!rejected.status.success());
    ensure!(serde_json::from_slice::<Value>(&rejected.stdout)?["state"] == "error");
    frame.push(b'\n');
    let out = cli(&dir.join("checked"), &start, Some(&frame)).await?;
    ensure!(out.status.success() && out.stderr.is_empty());
    let text = String::from_utf8(out.stdout)?;
    ensure!(!text.contains(SecretString::PREFIX) && !text.contains("private-test-user"));
    let events = text
        .lines()
        .map(serde_json::from_str::<Value>)
        .collect::<Result<Vec<_>, _>>()?;
    ensure!(
        events.len() == 3
            && events[0]["state"] == "listening"
            && events[1]["state"] == "listening"
            && events[2]["state"] == "stopped"
    );
    for invalid in [
        &["client", "--session-config"][..],
        &[
            "client",
            "--session-config",
            "--control-stdio",
            "-c",
            "test-client.yaml",
        ],
        &[
            "doctor",
            "-c",
            "test-client.yaml",
            "--stage",
            "bad",
            "--session-preview",
        ],
    ] {
        ensure!(cli(dir, invalid, None).await?.status.code() == Some(2));
    }
    ensure!(fs::read_to_string(file)? == input);
    Ok(())
}

#[tokio::test]
async fn ordinary_quiet_client_announces_only_actual_loopback_listeners() -> Result<()> {
    let tmp = TempDir::new()?;
    let dir = tmp.path();
    let yaml = client_yaml(&SecretString::generate()).replace(
        "127.0.0.1:0'\n",
        "127.0.0.1:0'\n  http_connect:\n    enabled: true\n    listen: '127.0.0.1:0'\n  dns:\n    enabled: true\n    listen: '127.0.0.1:0'\n",
    );
    private_file(
        &dir.join("client.yaml"),
        &format!("{yaml}log:\n  level: warn\n"),
    )?;
    for quiet_env in [false, true] {
        announced_ports(dir, &["client", "-c", "client.yaml"], quiet_env).await?;
    }
    Ok(())
}

async fn announced_ports(dir: &Path, args: &[&str], quiet_env: bool) -> Result<Vec<u16>> {
    use tokio::io::{AsyncBufReadExt, BufReader};
    let binary = std::env::var_os("MAVERICK_CANDIDATE_CLI")
        .unwrap_or_else(|| env!("CARGO_BIN_EXE_maverick").into());
    let mut program = Command::new(&binary);
    if quiet_env {
        program.env("RUST_LOG", "off");
    } else {
        program.env_remove("RUST_LOG");
    }
    let mut child = program
        .args(args)
        .current_dir(dir)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()?;
    let mut lines = BufReader::new(child.stdout.take().context("missing client output")?).lines();
    let result = timeout(Duration::from_secs(10), async {
        let mut ports = Vec::new();
        for label in ["SOCKS5 client", "DNS relay", "HTTP CONNECT client"] {
            let line = lines
                .next_line()
                .await?
                .context("client exited before readiness")?;
            ensure!(line.contains(label) && line.contains("listening"));
            ensure!(!line.contains("private") && !line.contains(SecretString::PREFIX));
            let (_, suffix) = line
                .split_once("127.0.0.1:")
                .context("missing local address")?;
            let digits: String = suffix.chars().take_while(char::is_ascii_digit).collect();
            let port = digits.parse::<u16>()?;
            ensure!(port != 0);
            let addr = ("127.0.0.1", port);
            let busy = if label == "DNS relay" {
                std::net::UdpSocket::bind(addr).err()
            } else {
                std::net::TcpListener::bind(addr).err()
            };
            ensure!(
                busy.is_some_and(|e| e.kind() == std::io::ErrorKind::AddrInUse),
                "announced listener was not bound"
            );
            ports.push(port);
        }
        ensure!(ports[0] != ports[2]);
        Ok::<_, anyhow::Error>(ports)
    })
    .await
    .context("missing listener announcement")??;
    #[cfg(unix)]
    {
        use rustix::process::{kill_process, Pid, Signal};
        let id = child.id().context("client stopped before shutdown")?;
        kill_process(
            Pid::from_raw(id.try_into()?).context("missing PID")?,
            Signal::INT,
        )?;
        ensure!(timeout(Duration::from_secs(10), child.wait())
            .await??
            .success());
    }
    #[cfg(not(unix))]
    child.kill().await?;
    Ok(result)
}

#[tokio::test]
async fn temporary_ports_apply_to_one_run_with_or_without_a_controller() -> Result<()> {
    use std::net::{SocketAddr, TcpListener, UdpSocket};
    let tmp = TempDir::new()?;
    let d = tmp.path();
    let socks = TcpListener::bind("127.0.0.1:0")?;
    let http = TcpListener::bind("127.0.0.1:0")?;
    let dns = UdpSocket::bind("127.0.0.1:0")?;
    let source = client_yaml(&SecretString::generate());
    let input = source.replace(
        "127.0.0.1:0'\n",
        &format!("{}'\n  http_connect:\n    enabled: true\n    listen: '{}'\n  dns:\n    enabled: true\n    listen: '{}'\n", socks.local_addr()?, http.local_addr()?, dns.local_addr()?),
    );
    let file = d.join("test-client.yaml");
    private_file(&file, &input)?;
    let plain = ["client", "-c", "test-client.yaml", "--control-stdio"];
    let mut temporary = plain.to_vec();
    temporary.push("--ephemeral-ports");
    let mut unmanaged = plain[..3].to_vec();
    unmanaged.push("--ephemeral-ports");
    ensure!(!cli(d, &plain[..3], None).await?.status.success());
    let ports = announced_ports(d, &unmanaged, true).await?;
    for (port, reserved) in
        ports
            .iter()
            .zip([socks.local_addr()?, dns.local_addr()?, http.local_addr()?])
    {
        ensure!(*port != reserved.port());
    }
    // The startup lines must name sockets that released their ports on stop.
    let _socks = TcpListener::bind(("127.0.0.1", ports[0]))?;
    let _dns = UdpSocket::bind(("127.0.0.1", ports[1]))?;
    let _http = TcpListener::bind(("127.0.0.1", ports[2]))?;
    ensure!(fs::read(&file)? == input.as_bytes() && fs::read_dir(d)?.count() == 1);
    ensure!(!cli(d, &plain[..3], None).await?.status.success());

    for args in [&plain[..], &temporary[..], &plain[..]] {
        let output = cli(d, args, None).await?;
        let records: Vec<_> = serde_json::Deserializer::from_slice(&output.stdout)
            .into_iter::<Value>()
            .collect::<Result<_, _>>()?;
        if args == plain {
            ensure!(!output.status.success() && records.len() == 1);
            ensure!(records[0]["state"] == "error" && records[0]["reason"] == "address_in_use");
            continue;
        }
        ensure!(output.status.success() && records.len() == 2);
        ensure!(records[0]["state"] == "listening" && records[1]["state"] == "stopped");
        for (key, reserved) in [
            ("socks", socks.local_addr()?),
            ("http", http.local_addr()?),
            ("dns", dns.local_addr()?),
        ] {
            let actual: SocketAddr = serde_json::from_value(records[0]["listeners"][key].clone())?;
            ensure!(actual.ip() == reserved.ip() && actual.port() != 0 && actual != reserved);
        }
        ensure!(records[0]["report"]["configured"]["local_dns_relay"] == true);
        ensure!(
            fs::read(&file)? == input.as_bytes(),
            "changed original file"
        );
    }
    for invalid in [
        input.replace(
            &http.local_addr()?.to_string(),
            &socks.local_addr()?.to_string(),
        ),
        format!("{input}advanced:\n  allow_non_loopback_listeners: true\n"),
    ] {
        fs::write(&file, invalid)?;
        let ordinary = cli(d, &unmanaged, None).await?;
        ensure!(!ordinary.status.success() && ordinary.stdout.is_empty());
        let output = cli(d, &temporary, None).await?;
        ensure!(!output.status.success());
        let result: Value = serde_json::from_slice(&output.stdout)?;
        ensure!(result["state"] == "error");
    }
    Ok(())
}

#[tokio::test]
async fn only_requested_private_review_displays_configured_certificate_pins() -> Result<()> {
    let work = TempDir::new()?;
    let dir = work.path();
    let file = dir.join("test-client.yaml");
    let mut original = client_yaml(&SecretString::generate());
    // Distinct synthetic public pins for two certificate roles.
    let outer = format!("sha256/{}", "A".repeat(43));
    let origin = format!("sha256/{}A", "B".repeat(42));
    original.push_str(&format!(
        "  cert_pin: {outer}\nadvanced:\n  end_to_end:\n    server_name: origin.invalid\n    cert_pin: {origin}\n"
    ));
    private_file(&file, &original)?;
    let mut args = vec!["-c", "test-client.yaml"];
    for private in [false, true] {
        if private {
            args.push("--private-preview");
        }
        let output = doctor(dir, &args, None).await?.to_string();
        ensure!(!output.contains(&outer) && !output.contains(&origin));
    }
    args.push("--show-certificate-pins");
    let preview = doctor(dir, &args, None).await?;
    ensure!(preview["private"]["server_pin"] == outer);
    ensure!(preview["private"]["origin_pin"] == origin);
    ensure!(preview["trust"]["outer_pin"] == true && preview["trust"]["origin_pin"] == true);
    let denied = cli(
        dir,
        &[
            "doctor",
            "--json",
            "-c",
            "test-client.yaml",
            "--show-certificate-pins",
        ],
        None,
    )
    .await?;
    ensure!(!denied.status.success() && denied.stdout.is_empty());
    Ok(())
}

#[tokio::test]
async fn compare_private_copies_and_override_only_local_ports() -> Result<()> {
    let temp = TempDir::new()?;
    let dir = temp.path();
    let source = dir.join("source");
    fs::create_dir(&source)?;
    let path = source.join("test-client.yaml");
    let ca = || -> Result<String> {
        Ok(
            rcgen::generate_simple_self_signed(vec!["localhost".into()])?
                .cert
                .pem(),
        )
    };
    let original = client_yaml(&SecretString::generate()) + "  ca_cert: issuer.pem\n";
    private_file(&path, &original)?;
    fs::write(source.join("issuer.pem"), ca()?)?;
    let cfg = ["-c", "source/test-client.yaml"];
    doctor(dir, &cfg, Some("outer_ca")).await?;
    let args = [
        "-c",
        "source/test-client.yaml",
        "--relative-to-config",
        "--private-preview",
    ];
    let report = cli(
        dir,
        &[
            "doctor",
            "-c",
            "source/test-client.yaml",
            "--relative-to-config",
        ],
        None,
    )
    .await?;
    ensure!(report.status.success());
    ensure!(String::from_utf8(report.stdout)?.contains("client -c FILE --relative-to-config"));
    let mut old = args.to_vec();
    old.extend(["--stage", "old"]);
    let first = doctor(dir, &old, None).await?;
    ensure!(
        first["trust"]["roots"]
            == if cfg!(feature = "browser-tls") {
                "paths_and_custom"
            } else {
                "custom_only"
            }
    );
    let previous = dir.join("old/client.yaml");
    let previous_bytes = fs::read(&previous)?;
    let mut options = args.to_vec();
    options.extend(["--compare-with", "old/client.yaml"]);
    let same = doctor(dir, &options, None).await?;
    ensure!(same["private"]["changes"] == serde_json::json!([]));
    let next = client_yaml(&SecretString::generate()) + "  ca_cert: issuer.pem\n";
    fs::write(&path, &next)?;
    fs::write(source.join("issuer.pem"), ca()?)?;
    let reserved = std::net::TcpListener::bind("127.0.0.1:0")?;
    let port = reserved.local_addr()?.port().to_string();
    options.extend(["--stage", "new", "--socks-port", &port]);
    let mut disabled = options.clone();
    disabled.extend(["--http-port", &port]);
    doctor(dir, &disabled, Some("listener_disabled")).await?;
    ensure!(!dir.join("new").exists());
    let checked = doctor(dir, &options, None).await?;
    ensure!(
        checked["private"]["changes"]
            == serde_json::json!(["server_ca", "credential", "listeners"])
    );
    ensure!(checked["private"]["listeners"]["socks"] == reserved.local_addr()?.to_string());
    let moved = ClientConfig::from_yaml_str(&fs::read_to_string(dir.join("new/client.yaml"))?)?;
    ensure!(moved.local.socks5.listen == reserved.local_addr()?);
    ensure!(moved.server.secret == ClientConfig::from_yaml_str(&next)?.server.secret);
    ensure!(fs::read(previous)? == previous_bytes && fs::read_to_string(&path)? == next);
    let missing = [
        "-c",
        "old/client.yaml",
        "--relative-to-config",
        "--private-preview",
        "--compare-with",
        "missing",
        "--stage",
        "unused",
    ];
    doctor(dir, &missing, Some("comparison")).await?;
    ensure!(!dir.join("unused").exists());
    Ok(())
}
