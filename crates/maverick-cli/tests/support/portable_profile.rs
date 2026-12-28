use super::*;

fn generated_cases() -> Vec<Vec<&'static str>> {
    let mut cases = vec![
        vec!["--h2"],
        vec![
            "--relay",
            "--origin-name",
            "localhost",
            "--origin-cert",
            "origin.pem",
        ],
        vec![
            "--relay",
            "--origin-name",
            "localhost",
            "--origin-cert",
            "origin.pem",
            "--origin-ca",
            "origin.pem",
        ],
    ];
    if cfg!(feature = "experimental-h3") {
        cases.extend([
            vec![],
            vec!["--auto-h3", "--udp-policy", "native_required"],
            vec!["--quiche-h3"],
            vec!["--quiche-h3", "--udp-policy", "allow_reliable"],
        ]);
    }
    cases
}

#[tokio::test]
#[ignore = "provide the previous trusted full CLI with MAVERICK_BASELINE_CLI"]
async fn starter_settings_match_full_templates() -> Result<()> {
    let previous = std::env::var_os("MAVERICK_BASELINE_CLI").context("missing baseline CLI")?;
    let cert = rcgen::generate_simple_self_signed(vec!["localhost".into()])?
        .cert
        .pem();
    for flags in generated_cases() {
        let mut args = vec!["gen-config"];
        args.extend(flags);
        let mut original = None;
        for old in [true, false] {
            let dir = TempDir::new()?;
            fs::write(dir.path().join("origin.pem"), &cert)?;
            let output = if old {
                run_cli(&previous, dir.path(), &args, None, None).await?
            } else {
                cli(dir.path(), &args, None).await?
            };
            ensure!(output.status.success(), "template generation failed");
            let read = |name| fs::read_to_string(dir.path().join(name));
            let client = ClientConfig::from_yaml_str(&read("client.generated.yaml")?)
                .map_err(|_| anyhow::anyhow!("client template rejected"))?;
            let server = ServerConfig::from_yaml_str(&read("server.generated.yaml")?)
                .map_err(|_| anyhow::anyhow!("server template rejected"))?;
            ensure!(client.server.secret == server.users[0].secret);
            // Serialized secrets are always redacted. Compare settings without
            // printing either configuration, including on a failed assertion.
            let settings = serde_json::to_value((client, server))?;
            if old {
                original = Some(settings);
            } else {
                ensure!(
                    original.as_ref() == Some(&settings),
                    "starter changed effective settings"
                );
            }
        }
    }
    Ok(())
}

async fn generate(flags: &[&str]) -> Result<TempDir> {
    let dir = TempDir::new()?;
    let cert = rcgen::generate_simple_self_signed(vec!["localhost".into()])?
        .cert
        .pem();
    fs::write(dir.path().join("origin.pem"), cert)?;
    let mut args = vec!["gen-config"];
    args.extend_from_slice(flags);
    ensure!(cli(dir.path(), &args, None).await?.status.success());
    Ok(dir)
}

async fn export(dir: &Path, file: &str) -> Result<Vec<u8>> {
    let result = cli(
        dir,
        &[
            "config-uri",
            "export",
            "--portable",
            "--client",
            "client.generated.yaml",
            "--credential-file",
            file,
        ],
        None,
    )
    .await?;
    ensure!(result.status.success(), "portable export failed");
    ensure!(result.stdout.starts_with(b"maverick://profile/v2?"));
    ensure!(result.stderr.is_empty());
    Ok(result.stdout)
}

async fn import(dir: &Path, link: &[u8], extra: &[&str]) -> Result<Output> {
    let mut args = vec!["config-uri", "import", "--uri", "-"];
    args.extend_from_slice(extra);
    cli(dir, &args, Some(link)).await
}

#[tokio::test]
async fn different_credentials_at_the_same_address_cannot_be_mixed() -> Result<()> {
    let first = generate(&["--h2"]).await?;
    let second = generate(&["--h2"]).await?;
    let original = export(first.path(), "old.credential").await?;
    let replacement = export(second.path(), "new.credential").await?;
    let args = [
        "--credential-file",
        "old.credential",
        "--output",
        "new.yaml",
    ];
    let wrong = import(first.path(), &replacement, &args).await?;
    ensure!(
        !wrong.status.success(),
        "the previous credential matched a new export"
    );
    ensure!(!first.path().join("new.yaml").exists());
    ensure!(import(first.path(), &original, &args)
        .await?
        .status
        .success());
    Ok(())
}

fn client(dir: &Path, name: &str) -> Result<ClientConfig> {
    ClientConfig::from_yaml_str(&fs::read_to_string(dir.join(name))?)
        .map_err(|_| anyhow::anyhow!("invalid test client"))
}

#[tokio::test]
async fn all_starters_round_trip_through_private_files_and_secret_free_links() -> Result<()> {
    for flags in generated_cases() {
        let tmp = generate(&flags).await?;
        let dir = tmp.path();
        let original = client(dir, "client.generated.yaml")?;
        let link = export(dir, "pair.key").await?;
        let text = std::str::from_utf8(&link)?;
        ensure!(
            !text.contains("secret=") && !text.contains(original.server.secret.expose_secret())
        );
        ensure!(!text.contains("origin.pem") && !text.contains("127.0.0.1"));
        let preview = import(dir, &link, &["--dry-run"]).await?;
        ensure!(preview.status.success());
        for private in [
            "example.com",
            "u_example",
            "localhost",
            original.server.secret.expose_secret(),
        ] {
            ensure!(!String::from_utf8_lossy(&preview.stdout).contains(private));
        }
        let mut args = vec!["--credential-file", "pair.key", "--output", "imported.yaml"];
        if flags.contains(&"--origin-ca") {
            let fail = import(dir, &link, &args).await?;
            ensure!(!fail.status.success() && !dir.join("imported.yaml").exists());
            args.extend(["--origin-ca", "origin.pem"]);
        }
        args.push("--dry-run");
        ensure!(import(dir, &link, &args).await?.status.success());
        ensure!(!dir.join("imported.yaml").exists());
        args.pop();
        let written = import(dir, &link, &args).await?;
        ensure!(written.status.success(), "valid private pair was rejected");
        ensure!(
            std::str::from_utf8(&written.stdout)?.contains("Relative CA paths")
                == flags.contains(&"--origin-ca"),
            "unexpected guidance about CA locations"
        );
        let restored = client(dir, "imported.yaml")?;
        ensure!(original.server.secret == restored.server.secret);
        ensure!(serde_json::to_value(original)? == serde_json::to_value(restored)?);
        let staged = cli(
            dir,
            &[
                "doctor",
                "-c",
                "imported.yaml",
                "--stage",
                "revision",
                "--json",
            ],
            None,
        )
        .await?;
        ensure!(
            staged.status.success(),
            "could not stage an imported starter"
        );
        let staged_dir = dir.join("revision");
        let checked = cli(
            &staged_dir,
            &["doctor", "-c", "client.yaml", "--json"],
            None,
        )
        .await?;
        ensure!(checked.status.success());
        let pair = cli(
            dir,
            &[
                "check-pair",
                "--client",
                "imported.yaml",
                "--server",
                "server.generated.yaml",
            ],
            None,
        )
        .await?;
        ensure!(
            pair.status.success(),
            "restored policy does not match its server"
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            for file in ["pair.key", "imported.yaml"] {
                ensure!(dir.join(file).metadata()?.permissions().mode() & 0o077 == 0);
            }
        }
        let again = import(dir, &link, &args).await?;
        ensure!(!again.status.success());
        let qr = cli(
            dir,
            &[
                "config-uri",
                "export",
                "--portable",
                "--client",
                "client.generated.yaml",
                "--qr",
                "--credential-file",
                "qr.key",
            ],
            None,
        )
        .await?;
        let rendered = std::str::from_utf8(&qr.stdout)?;
        ensure!(
            qr.status.success()
                && rendered.contains('█')
                && !rendered.contains("maverick://")
                && !rendered.contains(SecretString::PREFIX)
                && dir.join("qr.key").is_file()
        );
    }
    Ok(())
}

#[tokio::test]
async fn portable_requires_matching_ca_and_preserves_strict_tls_policy() -> Result<()> {
    let tmp = generate(&["--h2"]).await?;
    let dir = tmp.path();
    let pin = cli(dir, &["pin-cert", "--cert", "origin.pem"], None).await?;
    ensure!(pin.status.success());
    let source = dir.join("client.generated.yaml");
    let yaml = fs::read_to_string(&source)?.replace("ca_cert: null","ca_cert: origin.pem")
        .replace("cert_pin: null", &format!("cert_pin: '{}'", std::str::from_utf8(&pin.stdout)?.trim()))
        .replace("advanced:\n","auth:\n  channel_binding:\n    require: true\nadvanced:\n  tls_key_exchange: require_hybrid\n");
    fs::write(source, yaml)?;
    let link = export(dir, "pair.key").await?;
    let args = [
        "--credential-file",
        "pair.key",
        "--output",
        "imported.yaml",
        "--ca-cert",
        "copy.pem",
    ];
    fs::write(dir.join("copy.pem"), "different")?;
    ensure!(!import(dir, &link, &args).await?.status.success());
    ensure!(!dir.join("imported.yaml").exists());
    fs::copy(dir.join("origin.pem"), dir.join("copy.pem"))?;
    ensure!(import(dir, &link, &args).await?.status.success());
    let restored = client(dir, "imported.yaml")?;
    ensure!(restored.server.ca_cert.as_deref() == Some(Path::new("copy.pem")));
    ensure!(restored.server.cert_pin.is_some() && restored.auth.channel_binding.require);
    ensure!(!restored.advanced.tls_key_exchange.is_preferred());
    Ok(())
}

#[tokio::test]
async fn portable_rejects_an_invalid_endpoint_before_writing_either_handoff() -> Result<()> {
    use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
    use sha2::{Digest, Sha256};

    let tmp = generate(&["--h2"]).await?;
    let dir = tmp.path();
    let path = dir.join("client.generated.yaml");
    let yaml = fs::read_to_string(&path)?;
    let link = String::from_utf8(export(dir, "good.key").await?)?;
    let config = client(dir, "client.generated.yaml")?;
    let bad = yaml.replace("example.com:443", "example.com:0");
    ensure!(bad != yaml);
    fs::write(&path, bad)?;
    expect_check_error(
        dir,
        &[
            "check-pair",
            "--client",
            "client.generated.yaml",
            "--server",
            "server.generated.yaml",
        ],
        "client endpoint or certificate name is invalid",
    )
    .await?;
    let failed = cli(
        dir,
        &[
            "config-uri",
            "export",
            "--portable",
            "--client",
            "client.generated.yaml",
            "--credential-file",
            "bad.key",
            "--output",
            "bad.uri",
        ],
        None,
    )
    .await?;
    ensure!(!failed.status.success() && failed.stdout.is_empty());
    ensure!(!dir.join("bad.key").exists() && !dir.join("bad.uri").exists());
    ensure!(String::from_utf8(failed.stderr)?.contains("endpoint"));

    // Older senders could encode a syntactically valid link with port zero.
    let old = link.trim().replace("example.com%3A443", "example.com%3A0");
    ensure!(old != link.trim());
    let digest = URL_SAFE_NO_PAD.encode(Sha256::digest(old.as_bytes()));
    private_file(
        &dir.join("old.key"),
        &format!(
            "sha256/{digest}\n{}\n",
            config.server.secret.expose_secret()
        ),
    )?;
    let preview = import(dir, old.as_bytes(), &["--dry-run"]).await?;
    ensure!(preview.status.success() && String::from_utf8(preview.stdout)?.contains("unverified"));
    let mut args = vec!["--credential-file", "old.key", "--output", "client.yaml"];
    let plain = import(dir, old.as_bytes(), &args).await?;
    ensure!(!plain.status.success() && plain.stdout.is_empty());
    args.push("--json");
    let structured = import(dir, old.as_bytes(), &args).await?;
    let report: serde_json::Value = serde_json::from_slice(&structured.stdout)?;
    ensure!(!structured.status.success() && report["reason"] == "endpoint");
    ensure!(report["written"] == false && report["paired"] == false);
    ensure!(!dir.join("client.yaml").exists());
    for bytes in [plain.stderr, structured.stdout, structured.stderr] {
        let text = std::str::from_utf8(&bytes)?;
        ensure!(!text.contains(SecretString::PREFIX) && !text.contains("example.com"));
    }
    Ok(())
}

#[tokio::test]
async fn portable_rejects_invalid_ca_even_with_a_matching_digest() -> Result<()> {
    use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
    use sha2::{Digest, Sha256};

    let hash = |input: &[u8]| URL_SAFE_NO_PAD.encode(Sha256::digest(input));
    for origin in [false, true] {
        let tmp = if origin {
            generate(&[
                "--relay",
                "--origin-name",
                "localhost",
                "--origin-cert",
                "origin.pem",
                "--origin-ca",
                "origin.pem",
            ])
            .await?
        } else {
            generate(&["--h2"]).await?
        };
        let dir = tmp.path();
        let source = dir.join("client.generated.yaml");
        if !origin {
            let yaml = fs::read_to_string(&source)?.replace("ca_cert: null", "ca_cert: origin.pem");
            fs::write(&source, yaml)?;
        }
        let link = String::from_utf8(export(dir, "valid.key").await?)?;
        let path = dir.join("origin.pem");
        let valid = fs::read_to_string(&path)?;
        let invalid = if origin {
            format!("{valid}\nprivate-sentinel\n")
        } else {
            "-----BEGIN CERTIFICATE-----\nYWJj\n-----END CERTIFICATE-----\n".into()
        };
        fs::write(&path, &invalid)?;
        let failed = cli(
            dir,
            &[
                "config-uri",
                "export",
                "--portable",
                "--client",
                "client.generated.yaml",
                "--credential-file",
                "bad.key",
                "--output",
                "bad.uri",
            ],
            None,
        )
        .await?;
        ensure!(!failed.status.success() && failed.stdout.is_empty());
        ensure!(!dir.join("bad.key").exists() && !dir.join("bad.uri").exists());
        ensure!(String::from_utf8(failed.stderr)?.contains("public PEM certificates only"));

        // Model a v2 sender that checked only the bytes of the supplied file.
        let old = link
            .trim()
            .replace(&hash(valid.as_bytes()), &hash(invalid.as_bytes()));
        ensure!(old != link.trim());
        let config = client(dir, "client.generated.yaml")?;
        private_file(
            &dir.join("old.key"),
            &format!(
                "sha256/{}\n{}\n",
                hash(old.as_bytes()),
                config.server.secret.expose_secret()
            ),
        )?;
        let (flag, reason) = if origin {
            ("--origin-ca", "origin_ca_mismatch")
        } else {
            ("--ca-cert", "server_ca_mismatch")
        };
        let mut args = vec![
            "--credential-file",
            "old.key",
            flag,
            "origin.pem",
            "--output",
            "client.yaml",
        ];
        let plain = import(dir, old.as_bytes(), &args).await?;
        ensure!(!plain.status.success() && plain.stdout.is_empty());
        args.push("--json");
        let structured = import(dir, old.as_bytes(), &args).await?;
        let report: serde_json::Value = serde_json::from_slice(&structured.stdout)?;
        ensure!(!structured.status.success() && report["reason"] == reason);
        ensure!(report["written"] == false && report["paired"] == false);
        ensure!(!dir.join("client.yaml").exists());
        for output in [plain.stderr, structured.stderr, structured.stdout] {
            let text = std::str::from_utf8(&output)?;
            for marker in [
                SecretString::PREFIX,
                "origin.pem",
                "private-sentinel",
                "sha256/",
            ] {
                ensure!(!text.contains(marker));
            }
        }
    }
    Ok(())
}

#[tokio::test]
async fn portable_rejects_changed_or_ambiguous_profiles_and_unsafe_output() -> Result<()> {
    let tmp = generate(&["--h2"]).await?;
    let dir = tmp.path();
    let args = [
        "config-uri",
        "export",
        "--portable",
        "--client",
        "client.generated.yaml",
    ];
    let run = async |extra: &[&str]| -> Result<Output> {
        cli(dir, &[args.as_slice(), extra].concat(), None).await
    };
    let generated = run(&["--credential-file", "pair.key", "--output", "pair.uri"]).await?;
    ensure!(
        generated.status.success() && generated.stdout.is_empty() && generated.stderr.is_empty()
    );
    let link = fs::read_to_string(dir.join("pair.uri"))?;
    let link = link.trim();
    let with_files = ["--credential-file", "pair.key", "--output", "new.yaml"];
    ensure!(!import(dir, link.as_bytes(), &["--output", "new.yaml"])
        .await?
        .status
        .success());
    let changed = link.replace("example.com", "changed.invalid");
    for bad in [
        changed,
        format!("{link}&secret=private-sentinel"),
        format!("{link}&carrier=h3"),
        format!("{link}&%63arrier=h3"),
        format!("{link}&%75dp=allow_reliable"),
        format!("{link}&%73ecret=private-sentinel"),
        format!("{link}&ca_cert=private-sentinel"),
        format!("{link}&origin_name=private-sentinel"),
        format!("{link}#private-sentinel"),
        format!("{link}\n{link}"),
        link.replace("carrier=h2", "carrier=protected_h2"),
        link.replace("mode=auto", "mode=%FE"),
        link.replace("mode=auto", "mode=%00"),
        link.replace("mode=auto", "mode=%g0"),
        link.replace("udp=allow_reliable", "udp=native_required"),
        format!("{link}&{}", "x".repeat(16384)),
    ] {
        let result = import(dir, bad.as_bytes(), &with_files).await?;
        ensure!(
            !result.status.success() && result.stdout.is_empty() && !dir.join("new.yaml").exists()
        );
        for s in [
            "example.com",
            "private-sentinel",
            "changed.invalid",
            "maverick://",
        ] {
            ensure!(!String::from_utf8_lossy(&result.stderr).contains(s));
        }
    }
    let before = fs::read(dir.join("pair.key"))?;
    for extra in [
        vec!["--include-secret"],
        vec!["--qr", "--include-secret"],
        vec!["--output", "pair.uri", "--credential-file", "new.key"],
        vec!["--output", "new.key", "--credential-file", "new.key"],
        vec!["--credential-file", "pair.key"],
    ] {
        let result = run(&extra).await?;
        ensure!(!result.status.success() && result.stdout.is_empty());
        ensure!(!dir.join("new.key").exists() && fs::read(dir.join("pair.key"))? == before);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(dir.join("pair.key"), fs::Permissions::from_mode(0o640))?;
        ensure!(!import(dir, link.as_bytes(), &with_files)
            .await?
            .status
            .success());
        ensure!(!dir.join("new.yaml").exists());
    }
    let source = dir.join("client.generated.yaml");
    let starter = fs::read_to_string(&source)?;
    for flag in ["--use-starter-port", "--relative-to-config"] {
        let invalid = cli(
            dir,
            &[
                "config-uri",
                "export",
                "--client",
                "client.generated.yaml",
                flag,
            ],
            None,
        )
        .await?;
        ensure!(!invalid.status.success() && invalid.stdout.is_empty());
    }
    let changed_port = starter.replace("127.0.0.1:1080", "127.0.0.1:0");
    let allow = ["--use-starter-port", "--credential-file", "new.key"];
    for changed in [
        changed_port.replace("127.0.0.1:18080", "127.0.0.1:0"),
        changed_port.replace("max_concurrent_flows: 256", "max_concurrent_flows: 64"),
    ] {
        fs::write(&source, changed)?;
        let result = run(&allow).await?;
        ensure!(
            !result.status.success() && result.stdout.is_empty() && !dir.join("new.key").exists()
        );
        let message = String::from_utf8(result.stderr)?;
        ensure!(message.contains("customized") && !message.contains("127.0.0.1"));
    }
    let custom = starter.replace("max_concurrent_flows: 256", "max_concurrent_flows: 64");
    fs::write(source, custom)?;
    let result = run(&["--credential-file", "new.key"]).await?;
    ensure!(!result.status.success() && result.stdout.is_empty() && !dir.join("new.key").exists());
    let message = String::from_utf8(result.stderr)?;
    ensure!(message.contains("customized advanced") && message.contains("private YAML"));
    ensure!(!message.contains("example.com") && !message.contains(SecretString::PREFIX));
    Ok(())
}

#[tokio::test]
async fn structured_import_lists_only_required_files_and_safe_reasons() -> Result<()> {
    let tmp = generate(&["--h2"]).await?;
    let dir = tmp.path();
    let source = dir.join("client.generated.yaml");
    fs::write(
        &source,
        fs::read_to_string(&source)?.replace("ca_cert: null", "ca_cert: origin.pem"),
    )?;
    let link = export(dir, "credential").await?;
    export(dir, "other").await?;
    fs::write(dir.join("wrong.pem"), "wrong")?;
    let mut cases = vec![
        (vec![], None),
        (vec!["--credential-file", "other"], Some("pair")),
        (
            vec!["--credential-file", "credential"],
            Some("server_ca_missing"),
        ),
        (
            vec!["--credential-file", "credential", "--ca-cert", "wrong.pem"],
            Some("server_ca_mismatch"),
        ),
        (
            vec![
                "--credential-file",
                "credential",
                "--ca-cert",
                "origin.pem",
                "--output",
                "copy.yaml",
            ],
            None,
        ),
        (
            vec![
                "--credential-file",
                "credential",
                "--ca-cert",
                "origin.pem",
                "--output",
                "copy.yaml",
            ],
            Some("save"),
        ),
    ];
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::write(dir.join("public"), "invalid")?;
        fs::set_permissions(dir.join("public"), fs::Permissions::from_mode(0o644))?;
        cases.push((vec!["--credential-file", "public"], Some("permission")));
    }
    for (mut args, reason) in cases {
        args.push("--json");
        let output = import(dir, &link, &args).await?;
        let result: serde_json::Value = serde_json::from_slice(&output.stdout)?;
        ensure!(output.status.success() == reason.is_none() && result["ok"] == reason.is_none());
        ensure!(result["reason"].as_str() == reason && result["remote"] == "unverified");
        ensure!(result["outer_ca"] == true && result["origin_ca"] == false);
        ensure!(result["written"] == (reason.is_none() && args.contains(&"--output")));
        for bytes in [output.stdout, output.stderr] {
            let data = std::str::from_utf8(&bytes)?;
            for marker in [
                SecretString::PREFIX,
                "example.com",
                "origin.pem",
                "u_example",
                "wrong.pem",
                "sha256/",
            ] {
                ensure!(!data.contains(marker));
            }
        }
    }
    for text in [
        b"invalid".as_slice(),
        b"maverick://profile/v1?secret=private",
        b"bad\ninput",
    ] {
        let out = import(dir, text, &["--json"]).await?;
        ensure!(!out.status.success());
        let result: serde_json::Value = serde_json::from_slice(&out.stdout)?;
        ensure!(result["reason"] == "link" && !result.to_string().contains("private"));
    }
    Ok(())
}
