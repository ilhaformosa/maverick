//! Isolated user revocation drills. Never start a private rotation draft.
use super::*;
use serde_json::{json, Value};
use time::format_description::well_known::Rfc3339;

pub(super) async fn check(original: &Path, service: &Value, client: &Value) -> Result<()> {
    let temp = TempDir::new()?;
    let dir = temp.path();
    private_file(dir, "server.pem", fs::read(original.join("ca.pem"))?)?;
    let save = |path: &str, value: &Value| private_file(dir, path, serde_json::to_vec(value)?);
    let load =
        |path: &str| -> Result<Value> { Ok(serde_json::from_slice(&fs::read(dir.join(path))?)?) };
    let first = service["users"][0].clone();
    let mut second = first.clone();
    second["id"] = json!("second-user");
    second["max_concurrent_flows"] = json!(8);
    let other = json!({
        "id":"unaffected", "secret":SecretString::generate().expose_secret(),
        "max_concurrent_flows":4, "rate_limit":{"bytes_per_second":8192}
    });
    let owner = json!({"id":"history-owner","secret":SecretString::generate().expose_secret()});
    let mut history = owner.clone();
    let now = time::OffsetDateTime::now_utc().replace_nanosecond(0)?;
    history["rotation"] = json!({"previous":[{
        "id":"old-slot","secret":first["secret"],
        "not_before":(now - time::Duration::hours(1)).format(&Rfc3339)?,
        "not_after":(now + time::Duration::hours(1)).format(&Rfc3339)?
    }]});
    let mut affected = service.clone();
    affected["listen"] = json!("127.0.0.1:0");
    affected["users"] = json!([other, history, first, second]);
    save("original.yaml", &affected)?;
    for (path, id) in [
        ("a.yaml", first["id"].clone()),
        ("b.yaml", second["id"].clone()),
        ("previous.yaml", json!("old-slot")),
    ] {
        let mut handoff = client.clone();
        handoff["server"]["credential_id"] = id;
        save(path, &handoff)?;
        let check = packaged_command(
            dir,
            &["server-check", "-c", "original.yaml", "--client", path],
        )
        .await?;
        ensure!(
            check.status.success(),
            "expected exposed access before replacement"
        );
    }

    for old in ["a.yaml", "b.yaml"] {
        let refusal = packaged_command(
            dir,
            &[
                "rotate-credential",
                "--server",
                "original.yaml",
                "--client",
                old,
                "--prepare",
                "blocked",
                "--no-overlap",
            ],
        )
        .await?;
        ensure!(!refusal.status.success() && !dir.join("blocked").exists());
        ensure!(String::from_utf8_lossy(&refusal.stderr).contains("also used by another account"));
    }

    // Exclude every affected slot. Reintroduce exactly one active record
    // at a time in a private input for the existing one-account command.
    let mut safe = affected.clone();
    safe["users"] = json!([other, owner]);
    for (user, old, replacement) in [(&first, "a.yaml", "one"), (&second, "b.yaml", "two")] {
        let draft = format!("{replacement}.yaml");
        let mut input = safe;
        input["users"].as_array_mut().unwrap().push(user.clone());
        save(&draft, &input)?;
        let result = packaged_command(
            dir,
            &[
                "rotate-credential",
                "--server",
                &draft,
                "--client",
                old,
                "--prepare",
                replacement,
                "--no-overlap",
            ],
        )
        .await?;
        ensure!(result.status.success(), "isolated replacement failed");
        ensure!(!dir.join(replacement).join("overlap.yaml").exists());
        safe = load(&format!("{replacement}/retired.yaml"))?;
    }
    ensure!(
        load("original.yaml")? == affected,
        "original service file changed"
    );
    ensure!(safe["users"].as_array().unwrap().len() == 4);
    ensure!(
        safe["users"][0] == other && safe["users"][1] == owner,
        "unexpected user change"
    );
    ensure!(safe["users"][3]["max_concurrent_flows"] == 8);
    ensure!(
        safe["users"][2]["secret"] != safe["users"][3]["secret"],
        "expected independent replacements"
    );
    ensure!(
        safe["users"]
            .as_array()
            .unwrap()
            .iter()
            .all(|user| user["secret"] != first["secret"] && user.get("rotation").is_none()),
        "old credential or schedule retained"
    );
    save("server.yaml", &safe)?;
    let mut unaffected = client.clone();
    unaffected["server"]["credential_id"] = other["id"].clone();
    unaffected["server"]["secret"] = other["secret"].clone();
    save("unaffected.yaml", &unaffected)?;
    let clients = [
        ("a.yaml", false),
        ("b.yaml", false),
        ("previous.yaml", false),
        ("one/client/client.yaml", true),
        ("two/client/client.yaml", true),
        ("unaffected.yaml", true),
    ];
    for (path, accepted) in clients {
        let check = packaged_command(
            dir,
            &["server-check", "-c", "server.yaml", "--client", path],
        )
        .await?;
        ensure!(check.status.success() == accepted, "wrong offline result");
        if !accepted {
            ensure!(String::from_utf8_lossy(&check.stdout)
                .contains("selected credential: no enabled credential in its acceptance window"));
        }
    }
    // Start only the final candidate. Redirect the test copies to its
    // assigned loopback port. Retain the certificate and verify live
    // authentication rejections separately from successful TCP and UDP.
    let mut live = Cli::start(dir, "server", "server.yaml")?;
    let address = live.ready(H2_SERVER_READY).await?;
    let metrics = live.ready(METRICS_READY).await?;
    for (i, (path, accepted)) in clients.into_iter().enumerate() {
        let mut profile = load(path)?;
        profile["server"]["address"] = json!(address);
        let name = format!("live-{i}.yaml");
        save(&name, &profile)?;
        let report = format!("status-{i}.json");
        check_with_program(
            &tested_cli(),
            dir,
            &name,
            metrics,
            "active",
            if accepted { "active" } else { "none" },
            Some(Cutover {
                expected_auto: false,
                pin_matches: true,
                report: &report,
            }),
        )
        .await
        .context("live emergency verification")?;
    }
    live.stop("-TERM").await
}

pub(super) async fn lost_device(original: &Path, service: &Value, client: &Value) -> Result<()> {
    let temp = TempDir::new()?;
    let dir = temp.path();
    private_file(dir, "server.pem", fs::read(original.join("ca.pem"))?)?;
    let save = |path: &str, value: &Value| private_file(dir, path, serde_json::to_vec(value)?);
    let mut safe = service.clone();
    safe["listen"] = json!("127.0.0.1:0");
    safe["users"][0]["max_concurrent_flows"] = json!(2);
    safe["users"][0]["rate_limit"] = json!({"bytes_per_second":8192});
    let issue = async |name: &str| -> Result<Value> {
        let generated = packaged_command(dir, &["gen-user", "--output", name]).await?;
        ensure!(generated.status.success() && generated.stdout.is_empty());
        serde_saphyr::from_str(&fs::read_to_string(dir.join(name))?)
            .map_err(|_| anyhow::anyhow!("invalid generated user"))
    };
    let mut second = issue("new-user.yaml").await?;
    ensure!(
        second["secret"] != safe["users"][0]["secret"],
        "shared credential"
    );
    let past = "2000-01-01T00:00:00Z";
    let previous = json!({"id":"earlier","secret":SecretString::generate().expose_secret(),
        "not_before":past,"not_after":"2100-01-01T00:00:00Z"});
    second["rotation"] = json!({"previous":[previous],"next":{"id":"planned","not_before":past}});
    let mut before = safe.clone();
    before["users"].as_array_mut().unwrap().push(second.clone());
    save("before.yaml", &before)?;

    let handoff = |key: &Value| {
        let mut profile = client.clone();
        profile["server"]["credential_id"] = key["id"].clone();
        profile["server"]["secret"] = key["secret"].clone();
        profile
    };
    let lost = handoff(&second);
    let earlier = handoff(&previous);
    let mut planned = lost.clone();
    planned["auth"]["rotation"] = json!({"auto_switch":true,"next":{
        "id":"planned","secret":SecretString::generate().expose_secret(),"not_before":past
    }});

    // The client files live separately. Stop the service with both users
    // active, then verify the proposed removal using only server files.
    {
        let devices = TempDir::new()?;
        private_file(
            devices.path(),
            "server.pem",
            fs::read(dir.join("server.pem"))?,
        )?;
        let mut live = Cli::start(dir, "server", "before.yaml")?;
        let address = live.ready(H2_SERVER_READY).await?;
        let metrics = live.ready(METRICS_READY).await?;
        let target = TcpListener::bind("127.0.0.1:0").await?;
        let mut held = Vec::new();
        for (i, profile) in [client, client, &lost, &earlier].into_iter().enumerate() {
            let mut current = profile.clone();
            current["server"]["address"] = json!(address);
            let file = format!("device-{i}.yaml");
            private_file(devices.path(), &file, serde_json::to_vec(&current)?)?;
            let mut cli = Cli::start(devices.path(), "client", &file)?;
            let socks = cli.ready(SOCKS_READY).await?;
            cli.ready(HTTP_READY).await?;
            let (mut local, code) = socks_connect(socks, target.local_addr()?).await?;
            ensure!(code == 0, "expected independent access");
            let (mut peer, _) = target.accept().await?;
            local.write_u8(i as u8).await?;
            ensure!(peer.read_u8().await? == i as u8);
            peer.write_u8(10 + i as u8).await?;
            ensure!(local.read_u8().await? == 10 + i as u8);
            if i == 1 {
                ensure!(socks_connect(socks, target.local_addr()?).await?.1 != 0);
            }
            held.push((cli, local, peer));
        }
        let counts = soak::metrics(metrics).await?;
        ensure!(counts["active_flows"] == 4 && counts["flow_limit_rejections"] == 1);
        live.stop("-TERM").await?;
        for (mut cli, mut local, mut peer) in held {
            for endpoint in [&mut local, &mut peer] {
                ensure!(timeout(Duration::from_secs(3), endpoint.read(&mut [0])).await?? == 0);
            }
            cli.stop("-INT").await?;
        }
    }
    save("server.yaml", &safe)?;
    let checked = packaged_command(
        dir,
        &[
            "check-retired",
            "--server",
            "server.yaml",
            "--previous-server",
            "before.yaml",
            "--removed-user",
            "2",
        ],
    )
    .await?;
    ensure!(
        checked.status.success(),
        "lost device removal did not verify"
    );

    // Keep the removed profiles in the test harness only. Recreate the
    // lost device's attempts after the operator has passed the file check.
    let programs = [
        (Some(tested_cli()), false),
        (std::env::var_os("MAVERICK_BASELINE_CLI"), false),
        (Some(tested_cli()), true),
    ];
    for (index, (program, reissue)) in programs.into_iter().enumerate() {
        let Some(program) = program else { continue };
        let mut attempts = vec![
            ("lost", &lost, "active", "none"),
            ("previous", &earlier, "active", "none"),
            ("scheduled", &planned, "next", "none"),
            ("kept", client, "active", "active"),
        ];
        // Enroll the replacement only after checking removal and rollback.
        // Recheck the rejected devices against the expanded service too.
        let replacement;
        if reissue {
            let fresh = issue("replacement.yaml").await?;
            ensure!(fresh["id"] != second["id"] && fresh["secret"] != second["secret"]);
            replacement = handoff(&fresh);
            let mut restored = safe.clone();
            restored["users"].as_array_mut().unwrap().push(fresh);
            fs::write(dir.join("server.yaml"), serde_json::to_vec(&restored)?)?;
            attempts.push(("replacement", &replacement, "active", "active"));
        }
        let mut live = Cli::spawn_binary(&program, dir, "server", "server.yaml", &[], None)?;
        let address = live.ready(H2_SERVER_READY).await?;
        let metrics = live.ready(METRICS_READY).await?;
        for (label, profile, slot, grant) in attempts {
            let mut attempt = profile.clone();
            attempt["server"]["address"] = json!(address);
            let name = format!("{index}-{label}.yaml");
            save(&name, &attempt)?;
            let report = format!("{index}-{label}.json");
            check_with_program(
                &tested_cli(),
                dir,
                &name,
                metrics,
                slot,
                grant,
                Some(Cutover {
                    expected_auto: false,
                    pin_matches: true,
                    report: &report,
                }),
            )
            .await
            .with_context(|| format!("user removal {index}/{label}"))?;
        }
        live.stop("-TERM").await?;
    }
    Ok(())
}
