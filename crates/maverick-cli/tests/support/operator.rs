use super::*;
use rcgen::{BasicConstraints, CertificateParams, IsCa, Issuer, KeyPair};
use serde_json::{json, Value};
use std::net::TcpListener;
use time::format_description::well_known::Rfc3339;

fn site(dir: &Path) -> Result<()> {
    site_with_issuer(dir, "Original test CA")
}

fn site_with_issuer(dir: &Path, name: &str) -> Result<()> {
    let mut root = CertificateParams::new(Vec::new())?;
    root.distinguished_name
        .push(rcgen::DnType::CommonName, name);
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
    run_with_status(dir, args, if success { 0 } else { 1 }).await
}

async fn run_with_status(dir: &Path, args: &[&str], expected: i32) -> Result<String> {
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
        result.status.code() == Some(expected),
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
        ensure!(!c
            .local
            .http_connect
            .as_ref()
            .is_some_and(|http| http.enabled));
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
        ensure!(recheck.contains("service working directory"));
        ensure!(recheck.contains("Client listener policy: loopback only"));
        ensure!(recheck.contains("handoff directory") && recheck.contains("reissuing this pin"));
        if cfg!(feature = "browser-tls") {
            ensure!(
                recheck.contains("within 30 days")
                    && recheck.contains("21 whole days and 23 hours")
            );
        }
        ensure!(
            recheck.contains("unverified") && !recheck.contains(c.server.secret.expose_secret())
        );
        ensure!(text.contains("--use-starter-port"));
        check_portable_handoff(&dir.join(mode), c).await?;
        run(dir, &options, false).await?;
        ensure!(
            fs::read(&server)? == original,
            "handoff overwrote the original server"
        );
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
async fn prepare_user_preserves_accounts_and_issues_independent_access() -> Result<()> {
    let modes = if cfg!(feature = "experimental-h3") {
        &["h2", "h3", "auto"][..]
    } else {
        &["h2"][..]
    };
    for &mode in modes {
        let temp = TempDir::new()?;
        let dir = temp.path();
        site(dir)?;
        let first = TcpListener::bind("127.0.0.1:0")?;
        let second = TcpListener::bind("127.0.0.1:0")?;
        let address = first.local_addr()?.to_string();
        let socks = first.local_addr()?.port().to_string();
        let http = second.local_addr()?.port().to_string();
        let mut args = prepare(&address, mode).to_vec();
        args.extend(["--socks-port", &socks]);
        if mode != "h3" {
            args.extend(["--http-port", &http]);
        }
        run(dir, &args, true).await?;
        let load = |file: &str| -> Result<Value> {
            Ok(serde_json::from_slice(&fs::read(dir.join(file))?)?)
        };
        let mut base = load(&format!("{mode}/server.yaml"))?;
        let history = SecretString::generate();
        let disabled = SecretString::generate();
        let owner = &mut base["users"][0];
        owner["name"] = json!("synthetic-owner");
        if mode == "h2" {
            owner["max_concurrent_flows"] = json!(3);
            owner["rate_limit"] = json!({"bytes_per_second":8192});
        }
        owner["rotation"] = json!({"previous":[{
            "id":"synthetic-history","secret":history.expose_secret(),
            "not_before":"2000-01-01T00:00:00Z","not_after":"2099-01-01T00:00:00Z"
        }],"next":{"id":"synthetic-plan","not_before":"2099-01-01T00:00:00Z"}});
        // The template must select the actual owner, not the first record.
        base["users"].as_array_mut().unwrap().insert(
            0,
            json!({"id":"synthetic-user","enabled":false,
                "secret":disabled.expose_secret(),"max_concurrent_flows":1}),
        );
        let original = serde_json::to_string(&base)?;
        private_file(&dir.join("before.yaml"), &original)?;
        let scheduled = SecretString::generate();
        let mut previous = load(&format!("{mode}/client/client.yaml"))?;
        previous["auth"]["rotation"] = json!({"auto_switch":true,"next":{
            "id":"synthetic-plan","secret":scheduled.expose_secret(),
            "not_before":"2099-01-01T00:00:00Z"
        }});
        let input = serde_json::to_string(&previous)?;
        let old = format!("{mode}/client/scheduled.yaml");
        private_file(&dir.join(&old), &input)?;
        let owner = &base["users"][1];
        let mut command = [
            "prepare-user",
            "--server",
            "before.yaml",
            "--client",
            &old,
            "--output",
            "new",
        ];
        let output = run(dir, &command, true).await?;
        let mut candidate = load("new/server.yaml")?;
        let added = candidate["users"]
            .as_array_mut()
            .context("missing users")?
            .pop()
            .context("missing new user")?;
        ensure!(candidate == base, "existing service settings changed");
        ensure!(added["name"].is_null() && added["rotation"].is_null());
        for field in ["rate_limit", "max_concurrent_flows"] {
            ensure!(added[field] == owner[field], "wrong inherited limit");
        }
        let new = "new/client/client.yaml";
        let yaml = fs::read_to_string(dir.join(new))?;
        let current: Value = serde_json::from_str(&yaml)?;
        ensure!(current["auth"]["rotation"].is_null());
        let id = added["id"].as_str().context("new ID")?;
        let secret = added["secret"].as_str().context("new secret")?;
        ensure!(
            current["server"]["credential_id"] == id && current["server"]["secret"] == secret,
            "new client and server disagree"
        );
        let listener = &current["local"]["http_connect"];
        ensure!(current["local"]["socks5"]["listen"] == "127.0.0.1:0");
        ensure!((listener["enabled"] == true) == (mode != "h3"));
        ensure!(mode == "h3" || listener["listen"] == "127.0.0.1:0");
        ensure!(
            current["server"]["cert_pin"] == previous["server"]["cert_pin"]
                && current["server"]["cert_pin"].is_string()
                && current["server"]["address"] == address
                && current["advanced"]["auto_h3"] == previous["advanced"]["auto_h3"]
                && current["advanced"]["quiche_h3"] == previous["advanced"]["quiche_h3"]
                && (current["advanced"]["auto_h3"] == true) == (mode == "auto")
                && (current["advanced"]["quiche_h3"] == true) == (mode == "h3")
                && current["advanced"]["udp_policy"] == previous["advanced"]["udp_policy"],
            "handoff changed trust or transport"
        );
        let ca = fs::read(dir.join("ca.pem"))?;
        ensure!(fs::read(dir.join("new/client/server.pem"))? == ca);
        ensure!(fs::read_dir(dir.join("new/client"))?.count() == 2);
        let readme = fs::read_to_string(dir.join("new/README.txt"))?;
        let denied = run(
            dir,
            &["server-check", "-c", "before.yaml", "--client", new],
            false,
        )
        .await?;
        ensure!(denied.contains("no enabled credential in its acceptance window"));
        let pair = [
            "server-check",
            "-c",
            "new/server.yaml",
            "--client",
            &old,
            "--client",
            new,
        ];
        let mut reports = vec![output, denied, readme, run(dir, &pair, true).await?];
        if mode == "h2" {
            // The unchanged input must also be a safe removal of exactly B.
            let removal = [
                "check-retired",
                "--server",
                "before.yaml",
                "--previous-server",
                "new/server.yaml",
                "--removed-user",
                "3",
            ];
            reports.push(run(dir, &removal, true).await?);
            reports.push(run(dir, &command, false).await?);
            command[6] = "site/new";
            reports.push(run(dir, &command, false).await?);
            ensure!(!dir.join("site/new").exists());
            let mut unpinned = previous;
            unpinned["server"]["cert_pin"] = Value::Null;
            private_file(
                &dir.join("h2/client/unpinned.yaml"),
                &serde_json::to_string(&unpinned)?,
            )?;
            command[4] = "h2/client/unpinned.yaml";
            command[6] = "unsafe";
            reports.push(run(dir, &command, false).await?);
            ensure!(!dir.join("unsafe").exists());
        }
        for private in [
            owner["id"].as_str().context("owner ID")?,
            owner["secret"].as_str().context("owner secret")?,
            history.expose_secret(),
            disabled.expose_secret(),
            scheduled.expose_secret(),
            "synthetic-user",
            "synthetic-history",
            "synthetic-plan",
            "synthetic-owner",
        ] {
            ensure!(!yaml.contains(private), "old access in the new handoff");
            ensure!(
                !reports.iter().any(|r| r.contains(private)),
                "old access disclosed"
            );
        }
        for private in [id, secret, &address, dir.to_str().unwrap(), "PRIVATE KEY"] {
            ensure!(
                !reports.iter().any(|r| r.contains(private)),
                "private data disclosed"
            );
        }
        ensure!(
            fs::read_to_string(dir.join("before.yaml"))? == original,
            "server changed"
        );
        ensure!(
            fs::read_to_string(dir.join(&old))? == input,
            "original client changed"
        );
        ensure!(
            fs::read_to_string(dir.join(new))? == yaml,
            "new client overwritten"
        );
        ensure!(fs::read(dir.join(format!("{mode}/client/server.pem")))? == ca);
    }
    Ok(())
}

#[tokio::test]
async fn http_handoff_is_explicit_and_requires_the_private_directory() -> Result<()> {
    let tmp = TempDir::new()?;
    let dir = tmp.path();
    site(dir)?;
    let busy = TcpListener::bind("127.0.0.1:0")?;
    let address = busy.local_addr()?.to_string();
    let port = busy.local_addr()?.port().to_string();
    let mut conflict = prepare(&address, "h2").to_vec();
    conflict.extend(["--http-port", &port, "--socks-port", &port]);
    ensure!(run(dir, &conflict, false).await?.contains("overlap"));
    ensure!(!dir.join("h2").exists());

    for (name, requested) in [("dynamic", "0"), ("fixed", port.as_str())] {
        let mut options = prepare(&address, "h2").to_vec();
        options[18] = name;
        options.extend(["--http-port", requested]);
        let text = run(dir, &options, true).await?;
        ensure!(text.contains("HTTP CONNECT enabled") && !text.contains("--use-starter-port"));
        let root = dir.join(name);
        let path = root.join("client/client.yaml");
        let original = fs::read_to_string(&path)?;
        let c = ClientConfig::from_yaml_str(&original)?;
        let http = c.local.http_connect.context("missing HTTP listener")?;
        ensure!(http.enabled && http.listen == Some(format!("127.0.0.1:{requested}").parse()?));
        ensure!(c.local.socks5.listen.port() == 0);
        let started = cli(
            &root.join("client"),
            &["client", "-c", "client.yaml", "--control-stdio"],
            None,
        )
        .await?;
        let states: Vec<_> = serde_json::Deserializer::from_slice(&started.stdout)
            .into_iter::<Value>()
            .collect::<Result<_, _>>()?;
        if name == "dynamic" {
            ensure!(started.status.success() && states.len() == 2);
            ensure!(states[0]["state"] == "listening" && states[1]["state"] == "stopped");
            let listeners = &states[0]["listeners"];
            ensure!(listeners["socks"] != listeners["http"]);
            for key in ["socks", "http"] {
                let addr: std::net::SocketAddr = serde_json::from_value(listeners[key].clone())?;
                ensure!(addr.ip().is_loopback() && addr.port() != 0);
            }
        } else {
            // The original fixed port is still held. Do not pick a substitute.
            ensure!(!started.status.success() && states.len() == 1);
            ensure!(states[0]["state"] == "error" && states[0]["reason"] == "address_in_use");
        }
        run(
            &root,
            &["doctor", "-c", "client/client.yaml", "--relative-to-config"],
            true,
        )
        .await?;
        let refusal = run(
            &root,
            &[
                "config-uri",
                "export",
                "--portable",
                "--client",
                "client/client.yaml",
                "--relative-to-config",
                "--use-starter-port",
                "--credential-file",
                "bad.key",
                "--output",
                "bad.uri",
            ],
            false,
        )
        .await?;
        ensure!(refusal.contains("customized local"));
        ensure!(!root.join("bad.key").exists() && !root.join("bad.uri").exists());
        ensure!(fs::read_to_string(path)? == original);
    }
    Ok(())
}

// The handoff starts on an OS-assigned port. V2 always imports 1080.
// No listener is opened while checking the operator's export decision.
async fn check_portable_handoff(dir: &Path, mut expected: ClientConfig) -> Result<()> {
    let path = dir.join("client/client.yaml");
    let original = fs::read(&path)?;
    let mut args = vec![
        "config-uri",
        "export",
        "--client",
        "client/client.yaml",
        "--portable",
        "--credential-file",
        "new.credential",
        "--output",
        "new.uri",
    ];
    let unchanged = || !dir.join("new.credential").exists() && !dir.join("new.uri").exists();
    // No CA in the working directory. Do not try the other base implicitly.
    ensure!(run(dir, &args, false).await?.contains("CA file") && unchanged());
    args.push("--relative-to-config");
    let refusal = run(dir, &args, false).await?;
    ensure!(
        refusal.contains("--use-starter-port")
            && refusal.contains("1080")
            && !refusal.contains(expected.server.secret.expose_secret())
            && !refusal.contains(&expected.server.credential_id)
            && unchanged()
    );
    args.push("--use-starter-port");
    ensure!(run(dir, &args, true).await?.is_empty());
    let link = fs::read(dir.join("new.uri"))?;
    let text = std::str::from_utf8(&link)?;
    ensure!(
        text.starts_with("maverick://profile/v2?")
            && !text.contains(expected.server.secret.expose_secret())
            && !text.contains("server.pem")
    );
    expected.local.socks5.listen.set_port(1080);
    expected.server.ca_cert = Some("client/server.pem".into());
    let mut readers = vec![(None, "imported.yaml")];
    if let Some(prior) = std::env::var_os("MAVERICK_BASELINE_CLI") {
        readers.push((Some(prior), "previous-import.yaml"));
    }
    for (prior, file) in readers {
        let args = [
            "config-uri",
            "import",
            "--uri",
            "-",
            "--credential-file",
            "new.credential",
            "--ca-cert",
            "client/server.pem",
            "--output",
            file,
        ];
        let imported = match prior {
            Some(binary) => run_cli(&binary, dir, &args, Some(&link), None).await?,
            None => cli(dir, &args, Some(&link)).await?,
        };
        ensure!(imported.status.success() && fs::read(&path)? == original);
        let actual = ClientConfig::from_yaml_str(&fs::read_to_string(dir.join(file))?)
            .map_err(|_| anyhow::anyhow!("invalid imported client"))?;
        ensure!(expected.server.secret == actual.server.secret);
        ensure!(serde_json::to_value(&expected)? == serde_json::to_value(actual)?);
    }
    Ok(())
}

#[cfg(unix)]
#[tokio::test]
async fn offline_checks_fail_cleanly_when_the_report_reader_closes() -> Result<()> {
    let temp = TempDir::new()?;
    let dir = temp.path();
    site(dir)?;
    let busy = TcpListener::bind("127.0.0.1:0")?;
    run(dir, &prepare(&busy.local_addr()?.to_string(), "h2"), true).await?;
    let server = "h2/server.yaml";
    let client = "h2/client/client.yaml";
    private_file(
        &dir.join("old.yaml"),
        &client_yaml(&SecretString::generate()),
    )?;

    for args in [
        &["check-config", "--kind", "server", "-c", server][..],
        &[
            "check-config",
            "--kind",
            "client",
            "-c",
            client,
            "--privacy",
            "--explain",
        ],
        &["check-pair", "--server", server, "--client", client],
        &[
            "server-check",
            "-c",
            server,
            "--client",
            client,
            "--client",
            client,
        ],
        &["check-retired", "--server", server, "--client", "old.yaml"],
        &["pin-cert", "--cert", "cert.pem"],
        &["key-inventory", "--kind", "client", "-c", client],
        &["rotate-credential", "--server", server, "--dry-run"],
    ] {
        // A bad fixture would also exit with 1. First prove it can succeed.
        ensure!(
            cli(dir, args, None).await?.status.success(),
            "{} setup",
            args[0]
        );
        let stopped = closed_consumer(dir, args, Stdio::null()).await?;
        ensure!(
            stopped.status.code() == Some(1),
            "{} lost its reader",
            args[0]
        );
        let report = std::str::from_utf8(&stopped.stderr)?;
        ensure!(!report.contains("panicked") && !report.contains("mv1_"));
    }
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
    // Paths inside the server document follow the service directory.
    // The handoff still resolves its CA beside the nested client file.
    let mut relative = baseline.clone();
    relative["tls"] = json!({"cert_path":"cert.pem","key_path":"private-test-key.pem"});
    relative["fallback"]["static_dir"] = "site".into();
    let relative_path = "h2/relative.yaml";
    private_file(&dir.join(relative_path), &serde_json::to_string(&relative)?)?;
    let mut nested = preflight;
    nested[2] = relative_path;
    run(dir, &nested, true).await?;
    ensure!(run(
        &dir.join("h2"),
        &[
            "server-check",
            "-c",
            "relative.yaml",
            "--client",
            "client/client.yaml"
        ],
        false,
    )
    .await?
    .contains("TLS files"));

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
    let mut special: Value = serde_json::from_slice(&fs::read(dir.join(preflight[4]))?)?;
    special["advanced"]["allow_non_loopback_listeners"] = true.into();
    private_file(&dir.join("h2/client/special.yaml"), &special.to_string())?;
    let mut operator_only = preflight;
    operator_only[4] = "h2/client/special.yaml";
    let warning = run(dir, &operator_only, true).await?;
    ensure!(warning.contains("operator-only") && warning.contains("will reject this handoff"));
    let rejected = run(
        dir,
        &["doctor", "-c", operator_only[4], "--relative-to-config"],
        false,
    )
    .await?;
    ensure!(rejected.contains("listener_scope"));
    busy.set_nonblocking(true)?;
    ensure!(matches!(busy.accept(),Err(e) if e.kind()==std::io::ErrorKind::WouldBlock));
    check_scheduled_switch(dir, changed).await?;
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
async fn renewal_checks_every_supplied_handoff_even_after_a_failure() -> Result<()> {
    let temp = TempDir::new()?;
    let dir = temp.path();
    let renewed = dir.join("renewed");
    fs::create_dir(&renewed)?;
    let busy = TcpListener::bind("127.0.0.1:0")?;
    let address = busy.local_addr()?.to_string();
    site(dir)?;
    site_with_issuer(&renewed, "Replacement test CA")?;
    for root in [dir, renewed.as_path()] {
        run(root, &prepare(&address, "h2"), true).await?;
    }
    let load =
        |path: &str| -> Result<Value> { Ok(serde_json::from_slice(&fs::read(dir.join(path))?)?) };
    let mut server = load("h2/server.yaml")?;
    server["tls"] = load("renewed/h2/server.yaml")?["tls"].clone();
    private_file(&dir.join("staged.yaml"), &server.to_string())?;
    let mut client = load("h2/client/client.yaml")?;
    let staged = renewed.join("h2/client");
    // Keep the credentials constant. Independently vary the trust anchor
    // beside each client and the pin for a new leaf with the same name.
    private_file(&staged.join("old-pin.yaml"), &client.to_string())?;
    let mut scheduled = client.clone();
    scheduled["auth"]["rotation"] = json!({"auto_switch":true,"next":{
        "id":"synthetic-user","secret":SecretString::generate().expose_secret(),
        "not_before":"2099-12-10T01:00:00Z"
    }});
    private_file(&staged.join("due.yaml"), &scheduled.to_string())?;
    client["server"]["cert_pin"] =
        load("renewed/h2/client/client.yaml")?["server"]["cert_pin"].clone();
    private_file(&dir.join("h2/client/old-root.yaml"), &client.to_string())?;
    private_file(&staged.join("valid.yaml"), &client.to_string())?;
    client["server"]["cert_pin"] = Value::Null;
    private_file(&staged.join("unpinned.yaml"), &client.to_string())?;
    let valid = [
        "server-check",
        "-c",
        "staged.yaml",
        "--at",
        "2099-12-10T01:00:00Z",
        "--client",
        "renewed/h2/client/valid.yaml",
        "--client",
        "renewed/h2/client/unpinned.yaml",
    ];
    let result = run(dir, &valid, true).await?;
    ensure!(
        result.contains("Handoff 1 passed offline") && result.contains("Handoff 2 passed offline")
    );
    ensure!(result.contains("leaf pin: matches") && result.contains("no pin configured"));
    if cfg!(feature = "browser-tls") {
        ensure!(result.contains("within 30 days"));
    }
    let mut mixed = valid[..5].to_vec();
    mixed.extend([
        "--client",
        "h2/client/client.yaml",
        "--client",
        "renewed/h2/client/old-pin.yaml",
        "--client",
        "h2/client/old-root.yaml",
        "--client",
        "missing.yaml",
        "--client",
        "renewed/h2/client/due.yaml",
    ]);
    mixed.extend_from_slice(&valid[5..]);
    let result = run(dir, &mixed, false).await?;
    ensure!(result.matches("leaf pin: differs").count() == 3);
    ensure!(result.contains("Custom CA configured: true"));
    ensure!(result.contains("Handoff 2 failed: staged origin leaf pin mismatch"));
    ensure!(result
        .contains("Handoff 3 failed: staged origin certificate chain is untrusted or incomplete"));
    ensure!(result.contains("Handoff 4 failed: client check failed (local_io)"));
    ensure!(result.contains("Handoff 5 failed: configuration pair mismatch"));
    ensure!(result.contains("Client next credential: selected for new logins."));
    ensure!(
        result.contains("Handoff 7 passed offline")
            && result.contains("5 of 7 supplied handoffs failed")
    );
    ensure!(!result.contains("Server preflight passed offline"));
    for marker in [
        SecretString::PREFIX,
        "sha256/",
        "old-root.yaml",
        "missing.yaml",
    ] {
        ensure!(!result.contains(marker), "private batch output");
    }

    // Outer and inner pins intentionally disagree. The origin files
    // can establish only the latter, even when the outer pin matches.
    server["advanced"]["end_to_end"] = json!(true);
    private_file(&dir.join("protected.yaml"), &server.to_string())?;
    let mut protected = load("renewed/h2/client/valid.yaml")?;
    let old_pin = load("renewed/h2/client/old-pin.yaml")?["server"]["cert_pin"].clone();
    let fresh_pin = protected["server"]["cert_pin"].clone();
    protected["advanced"]["end_to_end"] = json!({
        "server_name":"localhost",
        "ca_cert":protected["server"]["ca_cert"],
        "cert_pin":fresh_pin
    });
    protected["server"]["cert_pin"] = old_pin.clone();
    private_file(&staged.join("inner-valid.yaml"), &protected.to_string())?;
    protected["advanced"]["end_to_end"]["cert_pin"] = old_pin;
    protected["server"]["cert_pin"] = fresh_pin;
    private_file(&staged.join("inner-old-pin.yaml"), &protected.to_string())?;
    let protected_check = [
        "server-check",
        "-c",
        "protected.yaml",
        "--at",
        "2099-12-10T01:00:00Z",
        "--client",
        "renewed/h2/client/inner-valid.yaml",
        "--client",
        "renewed/h2/client/inner-old-pin.yaml",
    ];
    let status = run(dir, &protected_check, false).await?;
    ensure!(status.contains("Handoff 1 passed offline"));
    ensure!(status.contains("Handoff 2 failed: staged origin leaf pin mismatch"));
    ensure!(
        status.contains("Protected origin leaf pin: matches")
            && status.contains("Protected origin leaf pin: differs")
    );
    ensure!(
        status.contains("Outer intermediary TLS remains unverified") && !status.contains("sha256/")
    );
    Ok(())
}

#[tokio::test]
async fn lost_handoff_removal_preserves_others_and_checks_shared_material() -> Result<()> {
    let temp = TempDir::new()?;
    let dir = temp.path();
    let user = |id: &str| {
        json!({
            "id":id, "secret":SecretString::generate().expose_secret(),
            "max_concurrent_flows":3, "rate_limit":{"bytes_per_second":8192},
            "rotation":{"previous":[{
                "id":format!("{id}-old"), "secret":SecretString::generate().expose_secret(),
                "not_before":"2000-01-01T00:00:00Z", "not_after":"2001-01-01T00:00:00Z"
            }],"next":{"id":format!("{id}-next"),"not_before":"2099-01-01T00:00:00Z"}}
        })
    };
    let original = json!({
        "version":1,"listen":"127.0.0.1:0",
        "tls":{"cert_path":"missing.pem","key_path":"private-test-key.pem"},
        "maverick":{"tunnel_path":"/private-tunnel"},
        "fallback":{"type":"static","static_dir":"missing"},
        "users":[user("survivor"), user("synthetic-user"), user("also-kept")]
    });
    let before = dir.join("before.yaml");
    let after = dir.join("after.yaml");
    private_file(&before, &original.to_string())?;
    let mut safe = original.clone();
    safe["users"].as_array_mut().unwrap().remove(1);
    private_file(&after, &safe.to_string())?;
    let args = [
        "check-retired",
        "--server",
        "after.yaml",
        "--previous-server",
        "before.yaml",
        "--removed-user",
        "2",
    ];
    let message = run(dir, &args, true).await?;
    ensure!(message.contains("User entry 2 absent") && message.contains("remain unverified"));
    // Clap rejects zero or a missing index before the actual comparison.
    for (index, expected) in [("0", 2), ("1", 1), ("4", 1)] {
        let mut wrong = args;
        wrong[6] = index;
        run_with_status(dir, &wrong, expected).await?;
    }
    run_with_status(dir, &args[..5], 2).await?;
    let mut both = args.to_vec();
    both.extend(["--client", "missing.yaml"]);
    ensure!(cli(dir, &both, None).await?.status.code() == Some(2));
    let client_and_index = [
        "check-retired",
        "--server",
        "after.yaml",
        "--client",
        "missing.yaml",
        "--removed-user",
        "2",
    ];
    ensure!(cli(dir, &client_and_index, None).await?.status.code() == Some(2));
    for (path, value) in [
        (
            "/users/0/secret",
            json!(SecretString::generate().expose_secret()),
        ),
        (
            "/users/1/rotation/previous/0/secret",
            json!(SecretString::generate().expose_secret()),
        ),
        ("/users/1/max_concurrent_flows", json!(4)),
        ("/users/0/rate_limit/bytes_per_second", json!(4096)),
        ("/maverick/tunnel_path", json!("/changed")),
        ("/users", original["users"].clone()),
    ] {
        let mut changed = safe.clone();
        *changed.pointer_mut(path).context("missing test field")? = value;
        fs::write(&after, serde_json::to_vec(&changed)?)?;
        ensure!(run(dir, &args, false)
            .await?
            .contains("expected only the selected user"));
    }
    let expected = serde_json::to_vec(&safe)?;
    fs::write(&after, &expected)?;
    for (path, value, issue) in [
        (
            "/secret",
            safe["users"][0]["rotation"]["previous"][0]["secret"].clone(),
            "credential remains",
        ),
        (
            "/rotation/previous/0/secret",
            safe["users"][1]["secret"].clone(),
            "credential remains",
        ),
        ("/rotation/next/id", json!("survivor"), "identifier remains"),
        (
            "/rotation/next/id",
            json!("also-kept-next"),
            "identifier remains",
        ),
    ] {
        let mut shared = original.clone();
        *shared["users"][1]
            .pointer_mut(path)
            .context("missing old field")? = value;
        fs::write(&before, serde_json::to_vec(&shared)?)?;
        let report = run(dir, &args, false).await?;
        ensure!(
            report.contains(issue)
                && !report.contains("survivor")
                && !report.contains(SecretString::PREFIX)
        );
    }
    ensure!(
        fs::read(after)? == expected && fs::read_dir(dir)?.count() == 2,
        "the read-only check changed the test inputs"
    );
    Ok(())
}

#[tokio::test]
async fn removing_the_last_enabled_user_keeps_recovery_separate() -> Result<()> {
    let temp = TempDir::new()?;
    let dir = temp.path();
    site(dir)?;
    let occupied = TcpListener::bind("127.0.0.1:0")?;
    let address = occupied.local_addr()?.to_string();
    let mut options = prepare(&address, "h2");
    run(dir, &options, true).await?;
    let load =
        |name: &str| -> Result<Value> { Ok(serde_json::from_slice(&fs::read(dir.join(name))?)?) };
    let original = load("h2/server.yaml")?;
    let mut candidate = original.clone();
    candidate["users"] = json!([]);
    private_file(&dir.join("empty.yaml"), &candidate.to_string())?;
    let mut compare = [
        "check-retired",
        "--server",
        "empty.yaml",
        "--previous-server",
        "h2/server.yaml",
        "--removed-user",
        "1",
    ];
    ensure!(run(dir, &compare, false)
        .await?
        .contains("server configuration rejected"));

    // Disabled records still count when checking for exposed material.
    let disabled = json!({"id":"inactive", "enabled":false,
        "secret":SecretString::generate().expose_secret(),"max_concurrent_flows":3});
    let mut before = original.clone();
    before["users"] = json!([original["users"][0], disabled]);
    candidate["users"] = json!([disabled]);
    private_file(&dir.join("before.yaml"), &before.to_string())?;
    private_file(&dir.join("inactive.yaml"), &candidate.to_string())?;
    compare[2] = "inactive.yaml";
    compare[4] = "before.yaml";
    let status = run(dir, &compare, true).await?;
    ensure!(status.contains("User entry 1 absent"));
    ensure!(status.contains("No enabled users remain. Keep the service stopped"));
    ensure!(run(dir, &["server-check", "-c", "inactive.yaml"], false)
        .await?
        .contains("no enabled users"));

    // Use an independent grant, preserving the rest of the server file.
    options[18] = "fresh";
    run(dir, &options, true).await?;
    let fresh = load("fresh/server.yaml")?;
    candidate["users"] = json!([disabled, fresh["users"][0]]);
    private_file(&dir.join("restored.yaml"), &candidate.to_string())?;
    compare[2] = "restored.yaml";
    ensure!(run(dir, &compare, false)
        .await?
        .contains("expected only the selected user"));
    run(
        dir,
        &[
            "server-check",
            "-c",
            "restored.yaml",
            "--client",
            "fresh/client/client.yaml",
        ],
        true,
    )
    .await?;
    // Only the test harness has a copy of the missing handoff.
    run(
        dir,
        &[
            "check-retired",
            "--server",
            "restored.yaml",
            "--client",
            "h2/client/client.yaml",
        ],
        true,
    )
    .await?;
    ensure!(load("before.yaml")? == before && load("h2/server.yaml")? == original);
    ensure!(
        load("restored.yaml")? == candidate && load("inactive.yaml")?["users"] == json!([disabled])
    );
    Ok(())
}

#[tokio::test]
async fn retirement_checks_every_stored_secret_without_service_files() -> Result<()> {
    let temp = TempDir::new()?;
    let dir = temp.path();
    let old = SecretString::generate();
    let next = SecretString::generate();
    let replacement = SecretString::generate();
    let input = format!(
        "{}auth:\n  rotation:\n    next:\n      id: planned\n      secret: '{}'\n      not_before: '2099-01-01T00:00:00Z'\n",
        client_yaml(&old),
        next.expose_secret()
    );
    let client = dir.join("old.yaml");
    let server = dir.join("candidate.yaml");
    private_file(&client, &input)?;
    private_file(&server, "")?;
    let args = [
        "check-retired",
        "--server",
        "candidate.yaml",
        "--client",
        "old.yaml",
    ];
    let active = json!({"id":"synthetic-user","secret":replacement.expose_secret()});
    let mut candidate = json!({
        "version":1,"listen":"127.0.0.1:0",
        "tls":{"cert_path":"missing.pem","key_path":"private-test-key.pem"},
        "maverick":{"tunnel_path":"/private-tunnel"},
        "fallback":{"type":"static","static_dir":"missing"},
        "users":[active]
    });
    let previous = |secret: &SecretString, start, end| {
        json!({
            "id":"history","secret":secret.expose_secret(),
            "not_before":start,"not_after":end
        })
    };
    for (extra, expected) in [
        (
            json!({"id":"other","secret":old.expose_secret()}),
            &["current client secret in enabled current"][..],
        ),
        (
            json!({"id":"other","enabled":false,"secret":next.expose_secret()}),
            &["scheduled client secret in disabled current"][..],
        ),
        (
            json!({"id":"other","secret":replacement.expose_secret(),"rotation":{"previous":[
                previous(&old, "2000-01-01T00:00:00Z", "2000-01-02T00:00:00Z")
            ]}}),
            &["current client secret in enabled previous"][..],
        ),
        (
            json!({"id":"other","enabled":false,"secret":replacement.expose_secret(),"rotation":{"previous":[
                previous(&next, "2099-01-01T00:00:00Z", "2099-01-02T00:00:00Z")
            ]}}),
            &["scheduled client secret in disabled previous"][..],
        ),
        (
            json!({"id":"other","secret":replacement.expose_secret(),"rotation":{"next":{
                "id":"planned","not_before":"2099-01-01T00:00:00Z"
            }}}),
            &[][..],
        ),
        (
            json!({"id":"other","secret":old.expose_secret(),"rotation":{"previous":[
                previous(&next, "2000-01-01T00:00:00Z", "2000-01-02T00:00:00Z")
            ]}}),
            &[
                "current client secret in enabled current",
                "scheduled client secret in enabled previous",
            ][..],
        ),
    ] {
        candidate["users"] = json!([active, extra]);
        let original = candidate.to_string();
        fs::write(&server, &original)?;
        let absent = expected.is_empty();
        let message = run(dir, &args, absent).await?;
        let categories: Vec<_> = message
            .lines()
            .filter_map(|line| line.strip_prefix("Retained ")?.strip_suffix(" server slot"))
            .collect();
        ensure!(categories == expected, "retirement category mismatch");
        if absent {
            ensure!(
                message.contains("absent from the configured server credential slots")
                    && message.contains("Running access unverified")
            );
        } else {
            ensure!(message.contains("material remains"));
        }
        for marker in [
            SecretString::PREFIX,
            "sha256/",
            "old.yaml",
            "candidate.yaml",
            "planned",
            "history",
        ] {
            ensure!(
                !message.contains(marker),
                "retirement result disclosed private data"
            );
        }
        ensure!(fs::read_to_string(&server)? == original && fs::read_to_string(&client)? == input);
    }
    fs::write(&client, "bad input")?;
    ensure!(run(dir, &args, false)
        .await?
        .contains("old client rejected"));
    ensure!(fs::read_dir(dir)?.count() == 2);
    Ok(())
}

async fn check_scheduled_switch(dir: &Path, mut changed: Value) -> Result<()> {
    // A staged next identifier never grants access on its own. The
    // corresponding client can switch at that instant and still be denied.
    let cutover = "2070-01-02T00:00:00Z";
    let mut scheduled: Value =
        serde_json::from_slice(&fs::read(dir.join("h2/client/client.yaml"))?)?;
    let secret = SecretString::generate();
    scheduled["auth"]["rotation"] = json!({
        "auto_switch":true, "next":{"id":"synthetic-user","secret":secret.expose_secret(),"not_before":cutover}
    });
    private_file(
        &dir.join("h2/client/scheduled.yaml"),
        &serde_json::to_string(&scheduled)?,
    )?;
    changed["users"][0]["rotation"] = json!({"next":{"id":"synthetic-user","not_before":cutover}});
    private_file(&dir.join("pending.yaml"), &serde_json::to_string(&changed)?)?;
    for (at, allowed, counts, selection) in [
        (
            "2070-01-01T23:59:59Z",
            true,
            "scheduled=1 due=0",
            "scheduled",
        ),
        (
            cutover,
            false,
            "scheduled=0 due=1",
            "selected for new logins",
        ),
    ] {
        let text = run(
            dir,
            &[
                "server-check",
                "-c",
                "pending.yaml",
                "--client",
                "h2/client/scheduled.yaml",
                "--at",
                at,
            ],
            allowed,
        )
        .await?;
        ensure!(
            text.contains(counts)
                && text.contains(&format!("Client next credential: {selection}."))
        );
        ensure!(!text.contains(secret.expose_secret()));
    }
    scheduled["auth"]["rotation"]["auto_switch"] = false.into();
    fs::write(
        dir.join("h2/client/scheduled.yaml"),
        serde_json::to_vec(&scheduled)?,
    )?;
    let manual = run(
        dir,
        &[
            "server-check",
            "-c",
            "pending.yaml",
            "--client",
            "h2/client/scheduled.yaml",
            "--at",
            cutover,
        ],
        true,
    )
    .await?;
    ensure!(
        manual.contains("automatic switch disabled") && !manual.contains(secret.expose_secret())
    );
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
    let fractional = from.replace_nanosecond(100_000_000)?.format(&Rfc3339)?;
    args[8] = &fractional;
    ensure!(run(dir, &args, false).await?.contains("whole-second"));
    ensure!(!dir.join("update").exists());
    args[8] = &start;
    args[10] = &start;
    run(dir, &args, false).await?;
    ensure!(!dir.join("update").exists());
    args[10] = "2100-01-01T00:00:01Z";
    ensure!(run(dir, &args, false).await?.contains("expired"));
    ensure!(!dir.join("update").exists());
    #[cfg(feature = "browser-tls")]
    {
        // The trusted leaf lasts until 2100. A second offered certificate
        // expires inside the window and may be ignored during path building.
        let mut extra = CertificateParams::new(Vec::new())?;
        extra.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
        extra
            .distinguished_name
            .push(rcgen::DnType::CommonName, "Additional test issuer");
        extra.not_after = rcgen::date_time_ymd(2090, 1, 1);
        let chain = fs::read_to_string(dir.join("cert.pem"))?
            + "\n"
            + &extra.self_signed(&KeyPair::generate()?)?.pem();
        private_file(&dir.join("offered.pem"), &chain)?;
        let mut staged = base.clone();
        staged["tls"]["cert_path"] = "offered.pem".into();
        private_file(&dir.join("offered.yaml"), &serde_json::to_string(&staged)?)?;
        let mut offer = args;
        offer[2] = "offered.yaml";
        offer[8] = "2089-12-31T23:59:59Z";
        offer[10] = "2090-01-01T00:00:01Z";
        let result = run(dir, &offer, false).await?;
        ensure!(
            result.contains("Checking the replacement at the exclusive end")
                && result.contains("check certificate dates")
        );
        ensure!(!dir.join("update").exists());
    }
    args[10] = &end;
    let output = run(dir, &args, true).await?;
    let update = dir.join("update");
    let transition: Value = serde_json::from_slice(&fs::read(update.join("overlap.yaml"))?)?;
    let retirement: Value = serde_json::from_slice(&fs::read(update.join("retired.yaml"))?)?;
    // Older hand-edited files can contain a positive interval with no login second.
    let mut hand_edited = transition.clone();
    let previous = &mut hand_edited["users"][0]["rotation"]["previous"][0];
    previous["not_before"] = fractional.as_str().into();
    previous["not_after"] = from
        .replace_nanosecond(900_000_000)?
        .format(&Rfc3339)?
        .into();
    private_file(
        &dir.join("short.yaml"),
        &serde_json::to_string(&hand_edited)?,
    )?;
    let inside = from.replace_nanosecond(500_000_000)?.format(&Rfc3339)?;
    let mut check = [
        "server-check",
        "-c",
        "short.yaml",
        "--at",
        &inside,
        "--client",
        "update/client/client.yaml",
    ];
    let report = run(dir, &check, true).await?;
    ensure!(report.contains("previous credentials with no valid login second: 1."));
    check[6] = "h2/client/client.yaml";
    let denied = run(dir, &check, false).await?;
    ensure!(denied.contains("no enabled credential in its acceptance window"));
    for file in [&base, &transition, &retirement] {
        ensure!(file["users"][1] == other, "rotation changed another user");
        for user in file["users"].as_array().unwrap() {
            ensure!(!output.contains(user["secret"].as_str().unwrap()));
            ensure!(!output.contains(user["id"].as_str().unwrap()));
        }
    }
    ensure!(
        base["users"][0]["secret"] != retirement["users"][0]["secret"],
        "replacement reused the original"
    );
    ensure!(
        transition["users"][0]["secret"] == retirement["users"][0]["secret"],
        "replacement changed at retirement"
    );
    ensure!(
        transition["users"][0]["rotation"]["previous"][0]["secret"] == base["users"][0]["secret"],
        "overlap did not retain the previous key"
    );
    ensure!(retirement["users"][0].get("rotation").is_none());
    ensure!(
        fs::read_to_string(&old)? == original
            && fs::read(dir.join("h2/client/client.yaml"))? == client
    );
    ensure!(update.join("RECOVERY.txt").is_file());
    for (server, absent) in [
        ("update/overlap.yaml", false),
        ("update/retired.yaml", true),
    ] {
        run(
            dir,
            &[
                "check-retired",
                "--server",
                server,
                "--client",
                "h2/client/client.yaml",
            ],
            absent,
        )
        .await?;
    }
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
    let mut immediate = args[..7].to_vec();
    immediate[6] = "emergency";
    run(dir, &immediate, false).await?;
    immediate.push("--no-overlap");
    let mut conflicting = immediate.clone();
    conflicting.extend(["--not-before", &start, "--not-after", &end]);
    run_with_status(dir, &conflicting, 2).await?;
    let emergency = dir.join("emergency");
    ensure!(!emergency.exists());
    // Distinct user IDs may share one secret. Replacing just one ID
    // would leave the exposed value in the proposed service file.
    for previous in [false, true] {
        let mut duplicate = base.clone();
        let shared = &base["users"][0]["secret"];
        if previous {
            duplicate["users"][1]["rotation"] = json!({"previous":[{
                "id":"synthetic-previous", "secret":shared,
                "not_before":start, "not_after":end
            }]});
        } else {
            duplicate["users"][1]["secret"] = shared.clone();
        }
        let name = if previous {
            "shared-old.yaml"
        } else {
            "shared.yaml"
        };
        private_file(&dir.join(name), &serde_json::to_string(&duplicate)?)?;
        let mut request = immediate.clone();
        request[2] = name;
        let refusal = run(dir, &request, false).await?;
        ensure!(
            refusal.contains("also used by another account")
                && refusal.contains("docs/OPERATOR.md")
                && !refusal.contains(shared.as_str().unwrap())
                && !emergency.exists(),
            "incomplete emergency retirement"
        );
    }
    let text = run(dir, &immediate, true).await?;
    ensure!(text.contains("Nothing deployed or revoked"));
    ensure!(!emergency.join("overlap.yaml").exists());
    let retired: Value = serde_json::from_slice(&fs::read(emergency.join("retired.yaml"))?)?;
    ensure!(retired["users"][1] == other && retired["users"][0].get("rotation").is_none());
    let old_secret = base["users"][0]["secret"].as_str().unwrap();
    let new_secret = retired["users"][0]["secret"].as_str().unwrap();
    ensure!(old_secret != new_secret && !text.contains(old_secret) && !text.contains(new_secret));
    let instructions = fs::read_to_string(emergency.join("RECOVERY.txt"))?;
    ensure!(instructions.contains("Never restore") && !instructions.contains(new_secret));
    for name in ["retired.yaml", "client/client.yaml", "RECOVERY.txt"] {
        ensure!(!fs::read_to_string(emergency.join(name))?.contains(old_secret));
    }
    ensure!(
        fs::read_to_string(&old)? == original
            && fs::read(dir.join("h2/client/client.yaml"))? == client
    );
    args[2] = "update/overlap.yaml";
    args[4] = "update/client/client.yaml";
    args[6] = "other";
    ensure!(run(dir, &args, false).await?.contains("existing rotation"));
    let mut conflict = args[..7].to_vec();
    conflict.push("--no-overlap");
    ensure!(run(dir, &conflict, false)
        .await?
        .contains("existing rotation"));
    ensure!(!dir.join("other").exists());

    // A hand-edited client can still carry both secrets after the switch.
    // An expired plan is not a usable starting point for the next rotation.
    let mut scheduled: Value = serde_json::from_slice(&client)?;
    let new = &retirement["users"][0];
    scheduled["auth"]["rotation"] = json!({
        "auto_switch": true,
        "next": {"id":new["id"], "secret":new["secret"], "not_before":start}
    });
    let staged = "h2/client/scheduled.yaml";
    private_file(&dir.join(staged), &serde_json::to_string(&scheduled)?)?;
    let retired = "update/retired.yaml";
    run(
        dir,
        &[
            "server-check",
            "-c",
            retired,
            "--client",
            staged,
            "--at",
            &end,
        ],
        true,
    )
    .await?;
    let second_end = (from + time::Duration::hours(6)).format(&Rfc3339)?;
    args[2] = retired;
    args[4] = staged;
    args[8] = &end;
    args[10] = &second_end;
    ensure!(run(dir, &args, false).await?.contains("existing rotation"));
    ensure!(!dir.join("other").exists());

    scheduled["server"]["credential_id"] = new["id"].clone();
    scheduled["server"]["secret"] = new["secret"].clone();
    scheduled["auth"]
        .as_object_mut()
        .context("missing auth")?
        .remove("rotation");
    let active = "h2/client/active.yaml";
    private_file(&dir.join(active), &serde_json::to_string(&scheduled)?)?;
    args[4] = active;
    run(dir, &args, true).await?;
    for old in ["h2/client/client.yaml", active] {
        run(
            dir,
            &[
                "check-retired",
                "--server",
                "other/retired.yaml",
                "--client",
                old,
            ],
            true,
        )
        .await?;
    }
    run(
        dir,
        &[
            "server-check",
            "-c",
            "other/retired.yaml",
            "--client",
            "other/client/client.yaml",
            "--at",
            &second_end,
        ],
        true,
    )
    .await?;
    let twice: Value = serde_json::from_slice(&fs::read(dir.join("other/retired.yaml"))?)?;
    ensure!(twice["users"][1] == other && twice["users"][0].get("rotation").is_none());
    ensure!(fs::read(dir.join("h2/client/client.yaml"))? == client);
    Ok(())
}
