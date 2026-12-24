//! The original service has stopped. Never start a private rotation draft.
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
