use super::*;
use rcgen::{BasicConstraints, CertificateParams, IsCa, Issuer, KeyPair};
use serde_json::{json, Value};
use std::net::TcpListener;
use time::format_description::well_known::Rfc3339;

fn site(dir: &Path) -> Result<()> {
    let mut root = CertificateParams::new(Vec::new())?;
    root.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    let key = KeyPair::generate()?;
    private_file(&dir.join("ca.pem"), &root.self_signed(&key)?.pem())?;
    let issuer = Issuer::from_params(&root, key);
    let key = KeyPair::generate()?;
    let mut leaf = CertificateParams::new(vec!["localhost".into()])?;
    leaf.not_after = rcgen::date_time_ymd(2100, 1, 1);
    private_file(&dir.join("cert.pem"), &leaf.signed_by(&key, &issuer)?.pem())?;
    private_file(&dir.join("private-test-key.pem"), &key.serialize_pem())?;
    fs::create_dir(dir.join("site"))?;
    private_file(&dir.join("site/index.html"), "Welcome")
}

async fn run(dir: &Path, args: &[&str], success: bool) -> Result<String> {
    let result = cli(dir, args, None).await?;
    let text = format!(
        "{}{}",
        String::from_utf8(result.stdout)?,
        String::from_utf8(result.stderr)?
    );
    for forbidden in [
        "PRIVATE KEY",
        "private-test-key.pem",
        "localhost",
        "127.0.0.1",
        "synthetic-user",
        dir.to_str().unwrap(),
    ] {
        ensure!(!text.contains(forbidden), "operator printed private data");
    }
    ensure!(
        result.status.success() == success,
        "unexpected {} result, status {}",
        args[0],
        result.status
    );
    Ok(text)
}

fn prepare<'a>(address: &'a str, mode: &'a str) -> [&'a str; 19] {
    [
        "prepare-pair",
        "--address",
        address,
        "--name",
        "localhost",
        "--listen",
        address,
        "--cert",
        "cert.pem",
        "--key",
        "private-test-key.pem",
        "--ca-cert",
        "ca.pem",
        "--public-dir",
        "site",
        "--transport",
        mode,
        "--output",
        mode,
    ]
}

#[tokio::test]
async fn prepared_handoff_uses_only_public_roots_and_never_binds() -> Result<()> {
    let temp = TempDir::new()?;
    let dir = temp.path();
    site(dir)?;
    let busy = TcpListener::bind("127.0.0.1:0")?;
    let address = busy.local_addr()?.to_string();
    let modes = if cfg!(feature = "experimental-h3") {
        &["h2", "h3", "auto"][..]
    } else {
        &["h2"][..]
    };
    for mode in modes {
        let mut options = prepare(&address, mode);
        let text = run(dir, &options, true).await?;
        let server = dir.join(mode).join("server.yaml");
        let handoff = dir.join(mode).join("client");
        let client = handoff.join("client.yaml");
        let original = fs::read(&server)?;
        let c = ClientConfig::from_yaml_str(&fs::read_to_string(&client)?)?;
        ensure!(c.server.cert_pin.is_some() && c.local.socks5.listen.port() == 0);
        ensure!(c.advanced.quiche_h3 == (*mode == "h3") && c.advanced.auto_h3 == (*mode == "auto"));
        ensure!(c.server.address == address && !text.contains(c.server.secret.expose_secret()));
        ensure!(!text.contains(&c.server.credential_id));
        ensure!(fs::read_dir(&handoff)?.count() == 2);
        ensure!(fs::read(handoff.join("server.pem"))? == fs::read(dir.join("ca.pem"))?);
        let recheck = run(
            dir,
            &[
                "server-check",
                "-c",
                &format!("{mode}/server.yaml"),
                "--client",
                &format!("{mode}/client/client.yaml"),
                "--at",
                "2099-12-10T01:00:00Z",
            ],
            true,
        )
        .await?;
        if cfg!(feature = "browser-tls") {
            ensure!(recheck.contains("within 30 days"));
        }
        ensure!(
            recheck.contains("unverified") && !recheck.contains(c.server.secret.expose_secret())
        );
        run(dir, &options, false).await?;
        ensure!(fs::read(&server)? == original);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            for path in [dir.join(mode), handoff, client, server] {
                ensure!(fs::metadata(path)?.permissions().mode() & 0o077 == 0);
            }
        }
        options[18] = "site/handoff";
        ensure!(run(dir, &options, false)
            .await?
            .contains("outside the public"));
        ensure!(!dir.join("site/handoff").exists());
    }
    let mut bad = prepare(&address, "h2");
    bad[18] = "broken";
    bad[4] = "wrong.invalid";
    ensure!(run(dir, &bad, false).await?.contains("name mismatch"));
    bad[4] = "localhost";
    fs::write(dir.join("site/index.html"), "")?;
    ensure!(run(dir, &bad, false).await?.contains("fallback"));
    fs::write(dir.join("site/index.html"), "Welcome")?;
    let new_key = KeyPair::generate()?;
    fs::write(dir.join("private-test-key.pem"), new_key.serialize_pem())?;
    ensure!(run(dir, &bad, false).await?.contains("matching server TLS"));
    ensure!(!dir.join("broken").exists());
    Ok(())
}

#[tokio::test]
async fn preflight_catches_access_policy_and_pair_failures() -> Result<()> {
    let temp = TempDir::new()?;
    let dir = temp.path();
    site(dir)?;
    let busy = TcpListener::bind("127.0.0.1:0")?;
    let address = busy.local_addr()?.to_string();
    run(dir, &prepare(&address, "h2"), true).await?;
    let alone = run(
        dir,
        &["server-check", "-c", "h2/server.yaml"],
        cfg!(feature = "browser-tls"),
    )
    .await?;
    ensure!(alone.contains("unverified"));
    let preflight = [
        "server-check",
        "-c",
        "check.yaml",
        "--client",
        "h2/client/client.yaml",
    ];
    let baseline: Value = serde_json::from_slice(&fs::read(dir.join("h2/server.yaml"))?)?;
    let file = dir.join("check.yaml");
    private_file(&file, "")?;
    for (pointer, value, message) in [
        ("/users/0/enabled", json!(false), "no enabled users"),
        (
            "/users/0/id",
            json!("synthetic-user"),
            "configuration pair mismatch",
        ),
        (
            "/users/0/secret",
            json!(SecretString::generate().expose_secret()),
            "secret mismatch",
        ),
        (
            "/fallback",
            json!({"type":"reverse_proxy","upstream":"ftp://localhost"}),
            "fallback",
        ),
        ("/version", json!(99), "configuration rejected"),
    ] {
        let mut changed = baseline.clone();
        *changed
            .pointer_mut(pointer)
            .context("fixture field missing")? = value;
        fs::write(&file, serde_json::to_vec(&changed)?)?;
        let result = run(dir, &preflight, false).await?;
        ensure!(
            result.contains(message),
            "missing failure category {message}"
        );
        ensure!(!result.contains(changed["users"][0]["secret"].as_str().unwrap()));
    }
    let mut changed = baseline.clone();
    changed["metrics"] = json!({"enabled":true,"listen":address});
    fs::write(&file, serde_json::to_vec(&changed)?)?;
    ensure!(run(dir, &preflight, false)
        .await?
        .contains("overlap on TCP"));
    changed = baseline;
    changed["fallback"] = json!({"type":"reverse_proxy","upstream":format!("http://{address}")});
    changed["advanced"]["egress"]["allow_private"] = true.into();
    fs::write(&file, serde_json::to_vec(&changed)?)?;
    let info = run(dir, &preflight, true).await?;
    ensure!(info.contains("No upstream connection") && info.contains("private=true"));
    busy.set_nonblocking(true)?;
    ensure!(matches!(busy.accept(),Err(e) if e.kind()==std::io::ErrorKind::WouldBlock));
    let mut expired = preflight.to_vec();
    expired.extend(["--at", "2100-01-01T00:00:01Z"]);
    ensure!(run(dir, &expired, false).await?.contains("expired"));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        for file in [dir.join("private-test-key.pem"), file] {
            fs::set_permissions(&file, fs::Permissions::from_mode(0o644))?;
            run(dir, &preflight, false).await?;
            fs::set_permissions(file, fs::Permissions::from_mode(0o600))?;
        }
    }
    Ok(())
}

#[tokio::test]
async fn independent_rotation_preserves_other_users_and_existing_policy() -> Result<()> {
    let temp = TempDir::new()?;
    let dir = temp.path();
    site(dir)?;
    let busy = TcpListener::bind("127.0.0.1:0")?;
    run(dir, &prepare(&busy.local_addr()?.to_string(), "h2"), true).await?;
    let mut base: Value = serde_json::from_slice(&fs::read(dir.join("h2/server.yaml"))?)?;
    let other = json!({"id":"synthetic-user","secret":SecretString::generate().expose_secret(),"rate_limit":{"bytes_per_second":8192}});
    base["users"].as_array_mut().unwrap().push(other.clone());
    let original = serde_json::to_string_pretty(&base)?;
    let old = dir.join("before.yaml");
    private_file(&old, &original)?;
    let client = fs::read(dir.join("h2/client/client.yaml"))?;
    let from = time::OffsetDateTime::now_utc().replace_nanosecond(0)?;
    let end = (from + time::Duration::hours(3)).format(&Rfc3339)?;
    let start = from.format(&Rfc3339)?;
    let mut args = [
        "rotate-credential",
        "--server",
        "before.yaml",
        "--client",
        "h2/client/client.yaml",
        "--prepare",
        "update",
        "--not-before",
        &start,
        "--not-after",
        &end,
    ];
    args[10] = &start;
    run(dir, &args, false).await?;
    ensure!(!dir.join("update").exists());
    args[10] = &end;
    let output = run(dir, &args, true).await?;
    let update = dir.join("update");
    let transition: Value = serde_json::from_slice(&fs::read(update.join("overlap.yaml"))?)?;
    let retirement: Value = serde_json::from_slice(&fs::read(update.join("retired.yaml"))?)?;
    for file in [&base, &transition, &retirement] {
        ensure!(file["users"][1] == other);
        for user in file["users"].as_array().unwrap() {
            ensure!(!output.contains(user["secret"].as_str().unwrap()));
            ensure!(!output.contains(user["id"].as_str().unwrap()));
        }
    }
    ensure!(base["users"][0]["secret"] != retirement["users"][0]["secret"]);
    ensure!(transition["users"][0]["secret"] == retirement["users"][0]["secret"]);
    ensure!(
        transition["users"][0]["rotation"]["previous"][0]["secret"] == base["users"][0]["secret"]
    );
    ensure!(retirement["users"][0].get("rotation").is_none());
    ensure!(
        fs::read_to_string(&old)? == original
            && fs::read(dir.join("h2/client/client.yaml"))? == client
    );
    ensure!(update.join("RECOVERY.txt").is_file());
    for (server, client, at, ok) in [
        ("before.yaml", "h2/client/client.yaml", &start, true),
        ("before.yaml", "update/client/client.yaml", &start, false),
        ("update/overlap.yaml", "h2/client/client.yaml", &start, true),
        ("update/overlap.yaml", "h2/client/client.yaml", &end, false),
        (
            "update/overlap.yaml",
            "update/client/client.yaml",
            &end,
            true,
        ),
        (
            "update/retired.yaml",
            "h2/client/client.yaml",
            &start,
            false,
        ),
        (
            "update/retired.yaml",
            "update/client/client.yaml",
            &end,
            true,
        ),
    ] {
        run(
            dir,
            &["server-check", "-c", server, "--client", client, "--at", at],
            ok,
        )
        .await?;
    }
    run(dir, &args, false).await?;
    args[2] = "update/overlap.yaml";
    args[4] = "update/client/client.yaml";
    args[6] = "other";
    ensure!(run(dir, &args, false).await?.contains("existing rotation"));
    ensure!(!dir.join("other").exists());
    Ok(())
}
