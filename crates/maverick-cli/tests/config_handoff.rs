use anyhow::{ensure, Context, Result};
use maverick_core::config::{ClientAdvancedConfig, TlsFingerprintMode};
use maverick_core::{ClientConfig, SecretString, ServerConfig};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::Path;
use std::process::{Output, Stdio};
use std::time::Duration;
use tempfile::TempDir;
use tokio::io::AsyncWriteExt;
use tokio::process::Command;
use tokio::time::timeout;

#[path = "support/doctor.rs"]
mod doctor;
#[path = "support/operator.rs"]
mod operator;
#[path = "support/portable_profile.rs"]
mod portable_profile;

async fn cli(directory: &Path, args: &[&str], input: Option<&[u8]>) -> Result<Output> {
    cli_with_path(directory, args, input, None).await
}

async fn cli_with_path(
    directory: &Path,
    args: &[&str],
    input: Option<&[u8]>,
    search_path: Option<&Path>,
) -> Result<Output> {
    let binary = std::env::var_os("MAVERICK_CANDIDATE_CLI")
        .unwrap_or_else(|| env!("CARGO_BIN_EXE_maverick").into());
    run_cli(&binary, directory, args, input, search_path).await
}

async fn run_cli(
    binary: &std::ffi::OsStr,
    directory: &Path,
    args: &[&str],
    input: Option<&[u8]>,
    search_path: Option<&Path>,
) -> Result<Output> {
    timeout(Duration::from_secs(30), async {
        let mut command = Command::new(binary);
        if let Some(path) = search_path {
            command.env("PATH", path);
        }
        if args.first() == Some(&"gen-user") {
            // Check the exact user-facing message even in a debug shell.
            command.env("RUST_LIB_BACKTRACE", "0");
        }
        let mut child = command
            .args(args)
            .current_dir(directory)
            .env_remove("RUST_LOG")
            .stdin(if input.is_some() {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()?;
        if let Some(input) = input {
            child
                .stdin
                .take()
                .context("missing CLI stdin")?
                .write_all(input)
                .await?;
        }
        child.wait_with_output().await.map_err(anyhow::Error::from)
    })
    .await
    .context("configuration command timed out")?
}

fn private_file(path: &Path, contents: &str) -> Result<()> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(path)?.write_all(contents.as_bytes())?;
    Ok(())
}

fn client_yaml(secret: &SecretString) -> String {
    format!(
        "version: 1\nmode: auto\nlocal:\n  socks5:\n    listen: '127.0.0.1:0'\nserver:\n  address: 'private.example.invalid:443'\n  server_name: private.example.invalid\n  tunnel_path: /private-tunnel\n  credential_id: private-test-user\n  secret: '{}'\n",
        secret.expose_secret()
    )
}

#[tokio::test]
async fn inventory_distinguishes_outer_and_origin_pins() -> Result<()> {
    let secret = SecretString::generate();
    let outer = "sha256/AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA";
    let origin = "sha256/BBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBA";
    for (use_outer, use_origin, expected_outer, expected_origin) in [
        (false, false, "absent", "not applicable"),
        (true, false, "configured", "not applicable"),
        (false, true, "absent", "configured"),
        (true, true, "configured", "configured"),
    ] {
        let work = TempDir::new()?;
        let mut yaml = client_yaml(&secret);
        if use_outer {
            yaml.push_str(&format!("  cert_pin: {outer}\n"));
        }
        if use_origin {
            yaml.push_str(&format!("advanced:\n  end_to_end:\n    server_name: origin.invalid\n    cert_pin: {origin}\n"));
        }
        private_file(&work.path().join("client.yaml"), &yaml)?;
        let output = cli(
            work.path(),
            &["key-inventory", "--kind", "client", "-c", "client.yaml"],
            None,
        )
        .await?;
        ensure!(output.status.success() && output.stderr.is_empty());
        let report = String::from_utf8(output.stdout)?;
        let pins: Vec<_> = report
            .lines()
            .filter(|line| line.contains("cert_pin:"))
            .collect();
        ensure!(
            pins == [
                format!("cert_pin: {expected_outer}"),
                format!("outer_cert_pin: {expected_outer}"),
                format!("origin_cert_pin: {expected_origin}"),
            ]
        );
        for private in [
            outer,
            origin,
            secret.expose_secret(),
            "private.example.invalid",
            "origin.invalid",
        ] {
            ensure!(!report.contains(private));
        }
    }
    Ok(())
}

async fn expect_check_error(work: &Path, args: &[&str], message: &str) -> Result<()> {
    let output = cli(work, args, None).await?;
    ensure!(!output.status.success() && output.stdout.is_empty());
    ensure!(
        output.stderr == format!("Error: {message}\n").as_bytes(),
        "expected only the fixed check-config error"
    );
    Ok(())
}

#[tokio::test]
async fn privacy_scope_and_report_destination_are_checked_offline() -> Result<()> {
    let tmp = TempDir::new()?;
    let secret = SecretString::generate();
    private_file(&tmp.path().join("client.yaml"), &client_yaml(&secret))?;
    let output = cli(
        tmp.path(),
        &[
            "check-config",
            "--kind",
            "client",
            "-c",
            "client.yaml",
            "--privacy",
        ],
        None,
    )
    .await?;
    ensure!(output.status.success() && output.stderr.is_empty());
    let scope = std::str::from_utf8(&output.stdout)?;
    ensure!(scope.contains("local UDP DNS relay configured: false"));
    ensure!(scope.contains("actual application DNS path: unverified"));
    ensure!(scope.contains("system-wide routing and DNS: unchanged"));
    ensure!(!scope.contains("private") && !scope.contains(secret.expose_secret()));
    private_file(&tmp.path().join("report.json"), "original")?;
    expect_check_error(
        tmp.path(),
        &["client", "-c", "client.yaml", "--report", "report.json"],
        "diagnostic report already exists, choose a new file",
    )
    .await?;
    ensure!(fs::read_to_string(tmp.path().join("report.json"))? == "original");
    expect_check_error(
        tmp.path(),
        &[
            "client",
            "-c",
            "client.yaml",
            "--report",
            "absent/report.json",
        ],
        "output parent must be an existing directory",
    )
    .await?;
    ensure!(!tmp.path().join("absent").exists());
    Ok(())
}

#[tokio::test]
async fn cli_preflight_rejects_sdk_only_packet_runtime_before_listening() -> Result<()> {
    let tmp = TempDir::new()?;
    let yaml = client_yaml(&SecretString::generate()) + "advanced:\n  experimental_tun: true\n";
    private_file(&tmp.path().join("client.yaml"), &yaml)?;
    let reason = "advanced.experimental_tun requires an SDK host with packet I/O and is unavailable in the CLI";
    for extra in [None, Some("--check-local"), Some("--explain")] {
        let mut args = vec!["check-config", "--kind", "client", "-c", "client.yaml"];
        args.extend(extra);
        expect_check_error(tmp.path(), &args, reason).await?;
    }
    expect_check_error(tmp.path(), &["client", "-c", "client.yaml"], reason).await?;
    Ok(())
}

#[tokio::test]
async fn offline_server_tls_uses_staged_files_without_binding() -> Result<()> {
    let valid = rcgen::generate_simple_self_signed(vec!["localhost".into()])?;
    let other = rcgen::generate_simple_self_signed(vec!["localhost".into()])?;
    let secret = SecretString::generate();
    let tcp = std::net::TcpListener::bind("127.0.0.1:0")?;
    let listen = tcp.local_addr()?;
    let _udp = std::net::UdpSocket::bind(listen)?;
    let plain = [
        "check-config",
        "--kind",
        "server",
        "-c",
        "config/staged.yaml",
    ];
    let mut inspect = plain.to_vec();
    inspect.push("--check-tls");
    let success = b"server TLS certificate chain and private key: OK (offline)\n";

    for (backend, advanced) in [
        ("H2", ""),
        ("H2", "  end_to_end: true"),
        ("H3", "  quiche_h3: true"),
        ("dual", "  dual_h2_h3: true"),
    ] {
        let directory = TempDir::new()?;
        let work = directory.path();
        fs::create_dir(work.join("config"))?;
        let config = work.join("config/staged.yaml");
        let chain = work.join("test-private-chain.pem");
        let key = work.join("test-private-key.pem");
        let mut yaml = format!("version: 1\nlisten: '{listen}'\ntls:\n  cert_path: test-private-chain.pem\n  key_path: test-private-key.pem\nmaverick:\n  tunnel_path: /test-private-route\nusers:\n  - id: test-private-id\n    secret: '{}'\nfallback:\n  type: static\n  static_dir: public\n", secret.expose_secret());
        if !advanced.is_empty() {
            yaml.push_str(&format!("advanced:\n{advanced}\n"));
        }
        private_file(&config, &yaml)?;
        if backend != "H2" && !cfg!(feature = "experimental-h3") {
            let output = cli(work, &inspect, None).await?;
            ensure!(!output.status.success() && output.stdout.is_empty());
            let error = String::from_utf8(output.stderr)?;
            ensure!(
                error.contains("compiled direct transports: H2 only")
                    && !error.contains("test-private")
                    && !error.contains(secret.expose_secret())
            );
            continue;
        }
        let output = cli(work, &plain, None).await?;
        ensure!(output.status.success() && output.stdout == b"server config OK\n");
        let mut explain = plain.to_vec();
        explain.push("--explain");
        let output = cli(work, &explain, None).await?;
        ensure!(
            output.status.success()
                && !String::from_utf8(output.stdout)?
                    .contains("server TLS certificate chain and private key: OK")
        );
        let first_backend = if backend == "dual" { "H2" } else { backend };
        let error = format!("{first_backend} could not load a matching server TLS certificate chain and private key");
        expect_check_error(work, &inspect, &error)
            .await
            .context("missing files")?;
        private_file(&chain, &valid.cert.pem())?;
        expect_check_error(work, &inspect, &error)
            .await
            .context("missing key")?;
        private_file(&key, "test-private-malformed-key")?;
        expect_check_error(work, &inspect, &error)
            .await
            .context("malformed key")?;
        fs::write(&key, other.signing_key.serialize_pem())?;
        expect_check_error(work, &inspect, &error)
            .await
            .context("mismatched key")?;
        fs::write(&key, valid.signing_key.serialize_pem())?;
        fs::write(&chain, "test-private-malformed-chain")?;
        expect_check_error(work, &inspect, &error)
            .await
            .context("malformed chain")?;
        fs::write(&chain, valid.cert.pem())?;
        let output = cli(work, &inspect, None).await?;
        ensure!(
            output.status.success() && output.stdout == success && output.stderr.is_empty(),
            "matching pair"
        );
        let mut both = inspect.clone();
        both.push("--explain");
        let output = cli(work, &both, None).await?;
        ensure!(
            output.status.success() && output.stderr.is_empty() && output.stdout.ends_with(success)
        );
        let text = String::from_utf8(output.stdout)?;
        ensure!(
            text.contains("remote connection: unverified (offline)")
                && !text.contains("test-private")
                && !text.contains(secret.expose_secret())
        );
        ensure!(fs::read_to_string(&config)? == yaml);
        if advanced.is_empty() {
            let disabled = yaml.replace("    secret:", "    enabled: false\n    secret:");
            fs::write(&config, &disabled)?;
            let mut template = inspect.clone();
            template.push("--check-local");
            for args in [&plain[..], &template] {
                let output = cli(work, args, None).await?;
                ensure!(output.status.success());
                ensure!(output.stderr == b"No enabled users remain. The server can still listen, but no user can authenticate.\n");
                if args == plain {
                    ensure!(output.stdout == b"server config OK\n");
                } else {
                    ensure!(output.stdout.ends_with(success));
                }
                #[cfg(unix)]
                {
                    let (reader, writer) = std::io::pipe()?;
                    drop(reader);
                    let closed =
                        redirected(work, args, Stdio::null(), Stdio::piped(), writer.into())
                            .await?;
                    ensure!(closed.status.success() && closed.stdout == output.stdout);
                    let lost = closed_consumer(work, args, Stdio::null()).await?;
                    ensure!(lost.status.code() == Some(1));
                }
            }
            ensure!(fs::read_to_string(&config)? == disabled);
        }
    }
    let dir = TempDir::new()?;
    expect_check_error(
        dir.path(),
        &[
            "check-config",
            "--check-tls",
            "--kind",
            "client",
            "-c",
            "missing.yaml",
        ],
        "--check-tls requires --kind server",
    )
    .await
}

async fn expect_explanation(
    directory: &Path,
    kind: &str,
    file: &str,
    route: &str,
    udp: &str,
) -> Result<()> {
    let output = cli(
        directory,
        &["check-config", "--explain", "--kind", kind, "-c", file],
        None,
    )
    .await?;
    let build = if cfg!(feature = "experimental-h3") {
        "H2 and H3"
    } else {
        "H2 only"
    };
    let expected = format!("configured route: {route}\nTLS key exchange policy: prefer_hybrid\nUDP: {udp}\ncompiled direct transports: {build}\nremote connection: unverified (offline)\n");
    ensure!(
        output.status.success() && output.stderr.is_empty(),
        "{kind} explanation failed"
    );
    ensure!(
        output.stdout == expected.as_bytes(),
        "unexpected {kind} explanation for {route}"
    );
    Ok(())
}

#[tokio::test]
async fn explain_old_auto_config_and_keep_plain_check_output() -> Result<()> {
    let directory = TempDir::new()?;
    private_file(
        &directory.path().join("old.yaml"),
        &client_yaml(&SecretString::generate()),
    )?;
    expect_explanation(
        directory.path(),
        "client",
        "old.yaml",
        "direct H2",
        "policy omitted; legacy H2 request/reply",
    )
    .await?;
    let plain = cli(
        directory.path(),
        &["check-config", "--kind", "client", "-c", "old.yaml"],
        None,
    )
    .await?;
    ensure!(
        plain.status.success() && plain.stdout == b"client config OK\n" && plain.stderr.is_empty()
    );
    Ok(())
}

#[tokio::test]
async fn explain_rejections_keep_private_inputs_out_of_diagnostics() -> Result<()> {
    let directory = TempDir::new()?;
    let file = "private-test-path.yaml";
    let secret = SecretString::generate();
    let source = client_yaml(&secret);
    let path = directory.path().join(file);
    let args = ["check-config", "--explain", "--kind", "client", "-c", file];
    let missing = cli(directory.path(), &args, None).await?;
    ensure!(!missing.status.success() && missing.stdout.is_empty());
    ensure!(!String::from_utf8_lossy(&missing.stderr).contains(file));

    private_file(
        &path,
        &format!("{source}advanced:\n  udp_policy: private-invalid-value\n"),
    )?;
    let rejected = cli(directory.path(), &args, None).await?;
    ensure!(!rejected.status.success() && rejected.stdout.is_empty());
    let error = String::from_utf8_lossy(&rejected.stderr);
    ensure!(error.contains("configuration rejected"));
    for private in [
        file,
        "private-invalid-value",
        "private.example.invalid",
        "private-test-user",
        secret.expose_secret(),
    ] {
        ensure!(
            !error.contains(private),
            "rejection disclosed private input"
        );
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::write(&path, "version: 0\n")?;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o644))?;
        let output = cli(directory.path(), &args, None).await?;
        let diagnostic = String::from_utf8_lossy(&output.stderr);
        ensure!(
            !output.status.success()
                && diagnostic.contains("chmod 600")
                && !diagnostic.contains(file)
        );
    }
    Ok(())
}

#[tokio::test]
async fn explain_h3_respects_fixed_carrier_and_omitted_udp_policy() -> Result<()> {
    let directory = TempDir::new()?;
    let source = client_yaml(&SecretString::generate());
    let auto = "direct automatic (new TCP connections prefer H3; H2 only after a pre-response network failure)";
    for (index, (carrier, policy, route, udp)) in [
        ("auto_h3", "", auto, "policy omitted; native H3 only"),
        (
            "auto_h3",
            "  udp_policy: native_required\n",
            auto,
            "native_required; native H3 only",
        ),
        (
            "quiche_h3",
            "",
            "direct H3",
            "policy omitted; native H3 only",
        ),
        (
            "quiche_h3",
            "  udp_policy: allow_reliable\n",
            "direct H3",
            "allow_reliable; fixed H3 uses native datagrams only",
        ),
    ]
    .iter()
    .enumerate()
    {
        let file = format!("client-{index}.yaml");
        private_file(
            &directory.path().join(&file),
            &format!("{source}advanced:\n  {carrier}: true\n{policy}"),
        )?;
        if cfg!(feature = "experimental-h3") {
            expect_explanation(directory.path(), "client", &file, route, udp).await?;
        } else {
            let output = cli(
                directory.path(),
                &["check-config", "--explain", "--kind", "client", "-c", &file],
                None,
            )
            .await?;
            ensure!(!output.status.success() && output.stdout.is_empty());
            ensure!(String::from_utf8_lossy(&output.stderr)
                .contains("compiled direct transports: H2 only"));
        }
    }
    Ok(())
}

fn generated_pair(directory: &Path, h3: bool) -> Result<()> {
    let client = ClientConfig::from_yaml_str(&fs::read_to_string(
        directory.join("client.generated.yaml"),
    )?)
    .map_err(|_| anyhow::anyhow!("generated client configuration is invalid"))?;
    let server = ServerConfig::from_yaml_str(&fs::read_to_string(
        directory.join("server.generated.yaml"),
    )?)
    .map_err(|_| anyhow::anyhow!("generated server configuration is invalid"))?;
    ensure!(client.version == 1 && server.version == 1 && maverick_core::PROTOCOL_VERSION == 1);
    ensure!(client.local.dns.is_none() && !client.advanced.experimental_tun);
    ensure!(!server.advanced.egress.allow_loopback && !server.advanced.egress.allow_private);
    ensure!(
        client.advanced.quiche_h3 == h3,
        "generated client selected the wrong carrier"
    );
    ensure!(
        server.advanced.quiche_h3 == h3,
        "generated server selected the wrong carrier"
    );
    ensure!(!client.advanced.auto_h3 && !server.advanced.dual_h2_h3);
    ensure!(
        client.server.credential_id == server.users[0].id,
        "generated credential IDs differ"
    );
    ensure!(
        client.server.secret.expose_secret() == server.users[0].secret.expose_secret(),
        "generated credentials differ"
    );
    #[cfg(unix)]
    for name in ["client.generated.yaml", "server.generated.yaml"] {
        use std::os::unix::fs::PermissionsExt;
        ensure!(
            fs::metadata(directory.join(name))?.permissions().mode() & 0o777 == 0o600,
            "generated configuration is not owner-only"
        );
    }
    Ok(())
}

#[tokio::test]
async fn generated_user_name_round_trips_as_a_yaml_string() -> Result<()> {
    let directory = TempDir::new()?;
    let name = "Operations: East #1\nNight shift\u{7f}\u{85}\u{9f}\u{2028}\u{2029}\u{feff}\u{fffe}\u{ffff}\"\\✈";
    let output = cli(directory.path(), &["gen-user", "--name", name], None).await?;
    ensure!(output.status.success(), "credential generation failed");
    let text = std::str::from_utf8(&output.stdout)?;
    let user: maverick_core::config::UserConfig = serde_saphyr::from_str(text)
        .map_err(|_| anyhow::anyhow!("generated user was not valid YAML"))?;
    ensure!(user.name.as_deref() == Some(name), "user name changed");
    user.secret.validate()?;
    Ok(())
}

// Check the exact record shape for simple names without printing either side on failure.
fn check_user_record(yaml: &str, name: &str) -> Result<()> {
    let user: maverick_core::config::UserConfig = serde_saphyr::from_str(yaml)
        .map_err(|_| anyhow::anyhow!("generated user was not valid YAML"))?;
    ensure!(
        user.name.as_deref() == Some(name) && user.id.starts_with("u_"),
        "unexpected user fields"
    );
    user.secret.validate()?;
    ensure!(
        yaml == format!(
            "id: {}\nname: \"{name}\"\nsecret: {}\n",
            user.id,
            user.secret.expose_secret()
        ),
        "generated user record format changed"
    );
    Ok(())
}

#[tokio::test]
async fn generated_user_stdout_preserves_the_legacy_record() -> Result<()> {
    let directory = TempDir::new()?;
    for args in [&["gen-user"][..], &["gen-user", "--stdout"]] {
        let output = cli(directory.path(), args, None).await?;
        ensure!(
            output.status.success() && output.stderr.is_empty(),
            "stdout generation failed for {args:?}"
        );
        check_user_record(std::str::from_utf8(&output.stdout)?, "user")?;
    }
    ensure!(fs::read_dir(directory.path())?.next().is_none());
    Ok(())
}

#[tokio::test]
async fn generated_user_help_explains_the_stdout_transition() -> Result<()> {
    let directory = TempDir::new()?;
    let output = cli(directory.path(), &["gen-user", "--help"], None).await?;
    let help = std::str::from_utf8(&output.stdout)?;
    ensure!(
        output.status.success()
            && output.stderr.is_empty()
            && help.contains("--output")
            && help.contains("--stdout")
            && help.contains("deprecated")
            && !help.contains(SecretString::PREFIX),
        "missing safe credential migration guidance"
    );
    Ok(())
}

#[tokio::test]
async fn generated_user_rejects_invalid_destinations_before_writing() -> Result<()> {
    let directory = TempDir::new()?;
    for args in [
        &["gen-user", "--stdout", "--output", "user.yaml"][..],
        &["gen-user", "--output", "user.yaml", "--stdout"],
        &["gen-user", "--stdout", "--stdout"],
        &[
            "gen-user",
            "--output",
            "user.yaml",
            "--output",
            "other.yaml",
        ],
        &["gen-user", "--output"],
        &["gen-user", "--stdout=false"],
    ] {
        let output = cli(directory.path(), args, None).await?;
        let error = std::str::from_utf8(&output.stderr)?;
        ensure!(
            output.status.code() == Some(2)
                && output.stdout.is_empty()
                && !error.is_empty()
                && !error.contains(SecretString::PREFIX)
                && fs::read_dir(directory.path())?.next().is_none(),
            "invalid destination was not safely rejected for {args:?}"
        );
    }
    Ok(())
}

fn check_private_user_write_failure(output: &Output) -> Result<()> {
    ensure!(
        !output.status.success() && output.stdout.is_empty()
            && output.stderr == b"Error: cannot write private user YAML. Choose a new file in a writable private directory\n",
        "expected only the fixed private user write error"
    );
    Ok(())
}

#[tokio::test]
async fn generated_user_private_output_is_new_and_never_echoed() -> Result<()> {
    let directory = TempDir::new()?;
    let dir = directory.path();
    let name = "Private: test #1";
    let args = ["gen-user", "--name", name, "--output", "user.yaml"];
    let output = cli(dir, &args, None).await?;
    ensure!(output.status.success() && output.stdout.is_empty() && output.stderr.is_empty());
    let path = dir.join("user.yaml");
    let yaml = fs::read_to_string(&path)?;
    check_user_record(&yaml, name)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        ensure!(path.metadata()?.permissions().mode() & 0o077 == 0);
    }
    let again = cli(dir, &args, None).await?;
    check_private_user_write_failure(&again)?;
    ensure!(
        fs::read_to_string(path)? == yaml,
        "existing private user was changed"
    );
    let missing = cli(dir, &["gen-user", "--output", "missing/user.yaml"], None).await?;
    check_private_user_write_failure(&missing)?;
    ensure!(!dir.join("missing").exists());
    Ok(())
}

#[cfg(unix)]
async fn closed_consumer(dir: &Path, args: &[&str], input: Stdio) -> Result<Output> {
    let (reader, writer) = std::io::pipe()?;
    drop(reader);
    redirected(dir, args, input, writer.into(), Stdio::piped()).await
}

#[cfg(unix)]
async fn redirected(
    dir: &Path,
    args: &[&str],
    input: Stdio,
    stdout: Stdio,
    stderr: Stdio,
) -> Result<Output> {
    let binary = std::env::var_os("MAVERICK_CANDIDATE_CLI")
        .unwrap_or_else(|| env!("CARGO_BIN_EXE_maverick").into());
    Ok(timeout(
        Duration::from_secs(10),
        Command::new(&binary)
            .args(args)
            .current_dir(dir)
            .env_remove("RUST_LOG")
            .env("RUST_LIB_BACKTRACE", "0")
            .stdin(input)
            .stdout(stdout)
            .stderr(stderr)
            .kill_on_drop(true)
            .spawn()?
            .wait_with_output(),
    )
    .await??)
}

#[cfg(unix)]
#[tokio::test]
async fn generation_and_import_reject_a_lost_completion_report() -> Result<()> {
    let directory = TempDir::new()?;
    let dir = directory.path();
    let check = |result: Output| -> Result<()> {
        ensure!(
            result.status.code() == Some(1),
            "expected a controlled failure"
        );
        let message = std::str::from_utf8(&result.stderr)?;
        ensure!(message.contains("Do not use any files") && message.contains("private"));
        ensure!(!message.contains("maverick://") && !message.contains("mv1_"));
        Ok(())
    };
    check(closed_consumer(dir, &["gen-config", "--h2"], Stdio::null()).await?)?;
    for name in ["client.generated.yaml", "server.generated.yaml"] {
        ensure!(dir.join(name).is_file(), "missing completed file");
    }

    // Use a separate successful generation for the import. Never use
    // output from a failed handoff to prepare a new one.
    let next = TempDir::new()?;
    let dir = next.path();
    ensure!(cli(dir, &["gen-config", "--h2"], None)
        .await?
        .status
        .success());
    let args = [
        "config-uri",
        "export",
        "--portable",
        "--client",
        "client.generated.yaml",
        "--credential-file",
        "pair.key",
        "--output",
        "link",
    ];
    ensure!(cli(dir, &args, None).await?.status.success());
    let args = [
        "config-uri",
        "import",
        "--uri",
        "-",
        "--json",
        "--credential-file",
        "pair.key",
        "--output",
        "delivered.yaml",
    ];
    let input = fs::File::open(dir.join("link"))?;
    check(closed_consumer(dir, &args, input.into()).await?)?;
    let original = fs::read(dir.join("delivered.yaml"))?;
    ensure!(!original.is_empty());
    let retry = cli(dir, &args, Some(&fs::read(dir.join("link"))?)).await?;
    ensure!(!retry.status.success());
    ensure!(
        original == fs::read(dir.join("delivered.yaml"))?,
        "failed retry changed the private client"
    );
    for json in [false, true] {
        let folder = if json { "structured" } else { "plain" };
        let mut args = vec!["doctor", "-c", "client.generated.yaml", "--stage", folder];
        if json {
            args.push("--json");
        }
        check(closed_consumer(dir, &args, Stdio::null()).await?)?;
        ensure!(dir.join(folder).join("client.yaml").is_file());
    }
    Ok(())
}

#[cfg(unix)]
#[tokio::test]
async fn generated_user_handles_a_closed_consumer_without_a_panic() -> Result<()> {
    let directory = TempDir::new()?;
    for args in [&["gen-user"][..], &["gen-user", "--stdout"]] {
        let output = closed_consumer(directory.path(), args, Stdio::null()).await?;
        ensure!(
            output.status.code() == Some(1)
                && output.stderr == b"Error: cannot write user YAML to stdout\n",
            "expected a fixed write error for the closed destination"
        );
    }
    ensure!(fs::read_dir(directory.path())?.next().is_none());
    Ok(())
}

#[cfg(unix)]
#[tokio::test]
async fn short_private_write_never_publishes_a_partial_user() -> Result<()> {
    let dir = TempDir::new()?;
    let binary = std::env::var_os("MAVERICK_CANDIDATE_CLI")
        .unwrap_or_else(|| env!("CARGO_BIN_EXE_maverick").into());
    // Only this child has a small file budget. Return a write error
    // rather than terminating before its temporary file can be removed.
    let output = timeout(
        Duration::from_secs(10),
        Command::new("/bin/bash")
            .args([
                "-c",
                r#"ulimit -f 1 && trap '' XFSZ && exec "$@""#,
                "bounded-output",
            ])
            .arg(binary)
            .args(["gen-user", "--output", "user.yaml", "--name"])
            .arg("x".repeat(8192))
            .current_dir(dir.path())
            .env_remove("RUST_LOG")
            .env("RUST_LIB_BACKTRACE", "0")
            .kill_on_drop(true)
            .output(),
    )
    .await??;
    check_private_user_write_failure(&output)?;
    ensure!(
        fs::read_dir(dir.path())?.next().is_none(),
        "partial private file survived a failed write"
    );
    Ok(())
}

#[tokio::test]
async fn generated_fixed_h2_pair_remains_h2() -> Result<()> {
    let directory = TempDir::new()?;
    let output = cli(directory.path(), &["gen-config", "--h2"], None).await?;
    ensure!(
        output.status.success(),
        "default configuration generation failed"
    );
    generated_pair(directory.path(), false)?;
    expect_explanation(
        directory.path(),
        "client",
        "client.generated.yaml",
        "direct H2",
        "allow_reliable; reliable H2 session",
    )
    .await?;
    expect_explanation(
        directory.path(),
        "server",
        "server.generated.yaml",
        "direct H2",
        "reliable over H2 (including legacy request/reply)",
    )
    .await
}

#[tokio::test]
async fn generated_direct_defaults_are_dual_auto_with_explicit_udp_policy() -> Result<()> {
    let directory = TempDir::new()?;
    let output = cli(directory.path(), &["gen-config"], None).await?;
    if !cfg!(feature = "experimental-h3") {
        ensure!(!output.status.success());
        ensure!(!directory.path().join("client.generated.yaml").exists());
        ensure!(!directory.path().join("server.generated.yaml").exists());
        return Ok(());
    }
    ensure!(output.status.success());
    let client = ClientConfig::from_yaml_str(&fs::read_to_string(
        directory.path().join("client.generated.yaml"),
    )?)?;
    let server = ServerConfig::from_yaml_str(&fs::read_to_string(
        directory.path().join("server.generated.yaml"),
    )?)?;
    ensure!(client.advanced.auto_h3 && server.advanced.dual_h2_h3);
    ensure!(client.advanced.udp_policy == Some(maverick_core::config::UdpPolicy::AllowReliable));
    ensure!(!client.advanced.quiche_h3 && !server.advanced.quiche_h3);
    ensure!(client.server.secret.expose_secret() == server.users[0].secret.expose_secret());
    expect_explanation(directory.path(), "client", "client.generated.yaml",
        "direct automatic (new TCP connections prefer H3; H2 only after a pre-response network failure)",
        "allow_reliable; prefer native H3; allow reliable H2 before sending data if H3 is unreachable before a reply or the authenticated peer lacks native UDP").await?;
    expect_explanation(
        directory.path(),
        "server",
        "server.generated.yaml",
        "direct dual H2/H3",
        "reliable over H2 or native over H3; client selects",
    )
    .await?;
    Ok(())
}

#[tokio::test]
async fn generation_rejects_incompatible_udp_policy_without_outputs() -> Result<()> {
    let directory = TempDir::new()?;
    let output = cli(
        directory.path(),
        &["gen-config", "--h2", "--udp-policy", "native_required"],
        None,
    )
    .await?;
    ensure!(!output.status.success());
    ensure!(!directory.path().join("client.generated.yaml").exists());
    ensure!(!directory.path().join("server.generated.yaml").exists());
    Ok(())
}

#[tokio::test]
async fn relay_generation_requires_owner_supplied_origin_trust() -> Result<()> {
    let directory = TempDir::new()?;
    for args in [
        vec!["gen-config", "--relay"],
        vec!["gen-config", "--relay", "--origin-name", "localhost"],
    ] {
        ensure!(!cli(directory.path(), &args, None).await?.status.success());
        ensure!(!directory.path().join("client.generated.yaml").exists());
        ensure!(!directory.path().join("server.generated.yaml").exists());
    }
    let cert = rcgen::generate_simple_self_signed(vec!["localhost".into()])?;
    private_file(&directory.path().join("origin.pem"), &cert.cert.pem())?;
    let result = cli(
        directory.path(),
        &[
            "gen-config",
            "--relay",
            "--origin-name",
            "localhost",
            "--origin-cert",
            "origin.pem",
            "--origin-ca",
            "origin.pem",
        ],
        None,
    )
    .await?;
    ensure!(result.status.success(), "protected relay generation failed");
    generated_pair(directory.path(), false)?;
    let client = ClientConfig::from_yaml_str(&fs::read_to_string(
        directory.path().join("client.generated.yaml"),
    )?)?;
    let server = ServerConfig::from_yaml_str(&fs::read_to_string(
        directory.path().join("server.generated.yaml"),
    )?)?;
    let inner = client
        .advanced
        .end_to_end
        .context("relay generator omitted origin protection")?;
    ensure!(
        inner.server_name == "localhost"
            && inner.ca_cert.as_deref() == Some(Path::new("origin.pem"))
    );
    let pin = cli(
        directory.path(),
        &["pin-cert", "--cert", "origin.pem"],
        None,
    )
    .await?;
    ensure!(pin.status.success() && inner.cert_pin == String::from_utf8(pin.stdout)?.trim());
    ensure!(server.advanced.end_to_end);
    let route = "origin-protected H2 intermediary (pinned inner TLS)";
    expect_explanation(
        directory.path(),
        "client",
        "client.generated.yaml",
        route,
        "allow_reliable; reliable H2 session",
    )
    .await?;
    expect_explanation(
        directory.path(),
        "server",
        "server.generated.yaml",
        route,
        "reliable over H2 (including legacy request/reply)",
    )
    .await?;
    Ok(())
}

#[tokio::test]
async fn auto_generation_is_explicit_and_requires_h3_build() -> Result<()> {
    let directory = TempDir::new()?;
    let output = cli(directory.path(), &["gen-config", "--auto-h3"], None).await?;
    if !cfg!(feature = "experimental-h3") {
        ensure!(!output.status.success());
        ensure!(!directory.path().join("client.generated.yaml").exists());
        ensure!(!directory.path().join("server.generated.yaml").exists());
        return Ok(());
    }
    ensure!(output.status.success());
    let client = ClientConfig::from_yaml_str(&fs::read_to_string(
        directory.path().join("client.generated.yaml"),
    )?)?;
    let server = ServerConfig::from_yaml_str(&fs::read_to_string(
        directory.path().join("server.generated.yaml"),
    )?)?;
    ensure!(client.advanced.auto_h3 && server.advanced.dual_h2_h3);
    ensure!(!client.advanced.quiche_h3 && !server.advanced.quiche_h3);
    let export = cli(
        directory.path(),
        &["config-uri", "export", "--client", "client.generated.yaml"],
        None,
    )
    .await?;
    ensure!(
        !export.status.success()
            && String::from_utf8_lossy(&export.stderr).contains("advanced.auto_h3"),
        "URI lost automatic carrier policy"
    );
    Ok(())
}

#[tokio::test]
async fn server_frame_size_is_checked_before_startup() -> Result<()> {
    let carriers: &[bool] = if cfg!(feature = "experimental-h3") {
        &[false, true]
    } else {
        &[false]
    };
    for &h3 in carriers {
        let directory = TempDir::new()?;
        let mut generate = vec!["gen-config"];
        generate.push(if h3 { "--quiche-h3" } else { "--h2" });
        let output = cli(directory.path(), &generate, None).await?;
        ensure!(output.status.success(), "configuration generation failed");
        let source = fs::read_to_string(directory.path().join("server.generated.yaml"))?;
        let config = ServerConfig::from_yaml_str(&source)
            .map_err(|_| anyhow::anyhow!("generated server configuration is invalid"))?;
        let secret = &config.users[0].secret;
        ensure!(
            source.matches("  max_frame_size: 65536\n").count() == 1,
            "generated server frame-size field changed"
        );
        let source = source.replace("listen: \"0.0.0.0:443\"", "listen: \"127.0.0.1:0\"");
        ensure!(
            ServerConfig::from_yaml_str(&source)?.listen == "127.0.0.1:0".parse()?,
            "frame-size fixture must use an ephemeral loopback listener"
        );
        for (size, valid) in [
            (65_535, false),
            (1_048_577, false),
            (65_536, true),
            (1_048_576, true),
        ] {
            let name = format!("frame-size-{size}.yaml");
            let yaml = source.replace(
                "  max_frame_size: 65536\n",
                &format!("  max_frame_size: {size}\n"),
            );
            private_file(&directory.path().join(&name), &yaml)?;
            let mut commands = vec![vec!["check-config", "--kind", "server", "-c", &name]];
            if !valid {
                // No TLS files exist: an invalid frame size must fail during
                // configuration validation, before TLS setup or listener startup.
                commands.push(vec!["server", "-c", &name]);
            }
            for args in commands {
                let output = cli(directory.path(), &args, None).await?;
                ensure!(
                    output.status.success() == valid,
                    "{} accepted the wrong frame-size range for {size} (H3={h3})",
                    args[0]
                );
                if !valid {
                    let error = String::from_utf8_lossy(&output.stderr);
                    ensure!(
                        error.contains("advanced.max_frame_size")
                            && error.contains("65536")
                            && error.contains("1048576"),
                        "invalid frame size lacked its field and supported range"
                    );
                }
                for captured in [&output.stdout, &output.stderr] {
                    let text = String::from_utf8_lossy(captured);
                    ensure!(
                        !text.contains(secret.expose_secret()),
                        "frame-size validation disclosed its credential"
                    );
                    if !valid {
                        ensure!(
                            !text.contains("Maverick server listening")
                                && !text.contains("Maverick H3 server listening")
                                && !text.contains("Maverick local metrics listening"),
                            "invalid frame size announced readiness"
                        );
                    }
                }
            }
        }
    }
    Ok(())
}

#[tokio::test]
async fn generation_refuses_existing_pair_member_without_partial_writes() -> Result<()> {
    for (existing, absent) in [
        ("client.generated.yaml", "server.generated.yaml"),
        ("server.generated.yaml", "client.generated.yaml"),
    ] {
        let directory = TempDir::new()?;
        let original = "existing owner configuration\n";
        private_file(&directory.path().join(existing), original)?;
        let output = cli(directory.path(), &["gen-config", "--h2"], None).await?;
        ensure!(
            !output.status.success(),
            "generation accepted an existing configuration"
        );
        ensure!(
            fs::read_to_string(directory.path().join(existing))? == original,
            "existing configuration changed"
        );
        ensure!(
            !directory.path().join(absent).exists(),
            "generation left a partial configuration pair"
        );
    }
    Ok(())
}

#[cfg(unix)]
#[tokio::test]
async fn generation_preserves_dangling_link_without_creating_partial_pair() -> Result<()> {
    let directory = TempDir::new()?;
    let server_path = directory.path().join("server.generated.yaml");
    let missing = Path::new("moved-server-config.yaml");
    std::os::unix::fs::symlink(missing, &server_path)?;
    let output = cli(directory.path(), &["gen-config", "--h2"], None).await?;
    ensure!(
        !output.status.success(),
        "generation accepted a dangling link"
    );
    ensure!(
        fs::read_link(server_path)? == missing,
        "server link changed"
    );
    ensure!(
        !directory.path().join("client.generated.yaml").exists(),
        "generation left an unmatched client configuration"
    );
    Ok(())
}

#[cfg(feature = "experimental-h3")]
#[tokio::test]
async fn explicit_h3_generation_selects_both_endpoints() -> Result<()> {
    let directory = TempDir::new()?;
    let output = cli(directory.path(), &["gen-config", "--quiche-h3"], None).await?;
    ensure!(
        output.status.success(),
        "explicit H3 configuration generation failed"
    );
    generated_pair(directory.path(), true)?;
    expect_explanation(
        directory.path(),
        "client",
        "client.generated.yaml",
        "direct H3",
        "native_required; native H3 only",
    )
    .await?;
    expect_explanation(
        directory.path(),
        "server",
        "server.generated.yaml",
        "direct H3",
        "native over H3",
    )
    .await
}

#[cfg(not(feature = "experimental-h3"))]
#[tokio::test]
async fn h3_generation_requires_the_build_feature_before_writing() -> Result<()> {
    let directory = TempDir::new()?;
    let output = cli(directory.path(), &["gen-config", "--quiche-h3"], None).await?;
    ensure!(
        !output.status.success(),
        "unsupported H3 generation succeeded"
    );
    ensure!(
        output.stdout.is_empty(),
        "unsupported H3 generation reported output"
    );
    let error = String::from_utf8_lossy(&output.stderr);
    ensure!(
        error.contains("--quiche-h3") && error.contains("experimental-h3"),
        "missing H3 build-feature explanation"
    );
    ensure!(
        fs::read_dir(directory.path())?.next().is_none(),
        "unsupported H3 generation created files"
    );
    Ok(())
}

#[tokio::test]
async fn version_identifies_compiled_transport_features() -> Result<()> {
    let directory = TempDir::new()?;
    let output = cli(directory.path(), &["version"], None).await?;
    ensure!(output.status.success(), "version command failed");
    let text = String::from_utf8(output.stdout).context("version output is not UTF-8")?;
    ensure!(
        text.lines().count() == 3,
        "version output changed its artifact format"
    );
    let features = text
        .lines()
        .find_map(|line| line.strip_prefix("features: "))
        .context("missing compiled features")?;
    ensure!(
        features
            .split(',')
            .any(|feature| feature == "browser-tls-default")
            == cfg!(feature = "browser-tls"),
        "browser TLS capability does not match this build"
    );
    ensure!(
        features.split(',').any(|feature| feature == "quiche-h3")
            == cfg!(feature = "experimental-h3"),
        "H3 capability does not match this build"
    );
    Ok(())
}

fn legacy_profile_links(secret: &SecretString) -> [String; 7] {
    let query = format!(
        "server=unit.invalid%3A443&name=unit.invalid&path=%2Fdemo&mode=auto&credential_id=u_test&secret={}",
        secret.expose_secret()
    );
    [
        format!("maverick://profile/./v1?{query}"),
        format!("maverick://profile/other/../v1?{query}"),
        format!("maverick://profile/%2e/v1?{query}"),
        format!("maverick://profile/other/.%2E/v1?{query}"),
        format!("maverick://pro\tfile/v1?{query}"),
        format!("maverick://pro\rfile/v1?{query}"),
        format!("maverick://profile/v1?{}", query.replace("demo", "de\tmo")),
    ]
}

#[tokio::test]
async fn canonical_profile_rejects_legacy_aliases() -> Result<()> {
    let directory = TempDir::new()?;
    let work = directory.path();
    let secret = SecretString::generate();
    let import = ["config-uri", "import", "--uri", "-", "--output", "new.yaml"];
    for uri in legacy_profile_links(&secret) {
        let result = cli(work, &import, Some(uri.as_bytes())).await?;
        ensure!(!result.status.success() && result.stdout.is_empty());
        let error = String::from_utf8(result.stderr)?;
        ensure!(error.contains("Re-export") && !error.contains(secret.expose_secret()));
        ensure!(!work.join("new.yaml").exists());
    }
    Ok(())
}

#[tokio::test]
#[ignore = "requires the published 1.2.6 CLI and the candidate archive"]
async fn published_1_2_6_reexports_legacy_profile_links() -> Result<()> {
    ensure!(
        std::env::var("MAVERICK_BASELINE_VERSION").as_deref() == Ok("1.2.6"),
        "requires the published 1.2.6 CLI"
    );
    let directory = TempDir::new()?;
    let work = directory.path();
    let secret = SecretString::generate();
    let import = ["config-uri", "import", "--uri", "-", "--output", "new.yaml"];
    let old = std::env::var_os("MAVERICK_BASELINE_CLI").context("missing baseline CLI")?;
    let old_import = ["config-uri", "import", "--uri", "-", "--output", "old.yaml"];
    let export = [
        "config-uri",
        "export",
        "--client",
        "old.yaml",
        "--include-secret",
    ];
    for uri in legacy_profile_links(&secret) {
        ensure!(run_cli(&old, work, &old_import, Some(uri.as_bytes()), None)
            .await?
            .status
            .success());
        let link = run_cli(&old, work, &export, None, None).await?;
        ensure!(link.status.success() && link.stdout.starts_with(b"maverick://profile/v1?"));
        ensure!(cli(work, &import, Some(&link.stdout))
            .await?
            .status
            .success());
        ensure!(fs::read(work.join("new.yaml"))? == fs::read(work.join("old.yaml"))?);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            ensure!(fs::metadata(work.join("new.yaml"))?.permissions().mode() & 0o777 == 0o600);
        }
        fs::remove_file(work.join("old.yaml"))?;
        fs::remove_file(work.join("new.yaml"))?;
    }
    Ok(())
}

#[tokio::test]
async fn profile_uri_preserves_representable_connection_fields() -> Result<()> {
    let directory = TempDir::new()?;
    let secret = SecretString::generate();
    private_file(&directory.path().join("source.yaml"), &client_yaml(&secret))?;
    let omitted = cli(
        directory.path(),
        &["config-uri", "export", "--client", "source.yaml"],
        None,
    )
    .await?;
    ensure!(omitted.status.success(), "default profile export failed");
    ensure!(
        !String::from_utf8_lossy(&omitted.stdout).contains(secret.expose_secret()),
        "default profile export disclosed its secret"
    );
    let exported = cli(
        directory.path(),
        &[
            "config-uri",
            "export",
            "--client",
            "source.yaml",
            "--include-secret",
        ],
        None,
    )
    .await?;
    ensure!(exported.status.success(), "explicit profile export failed");
    // Reject the same unusable port on both sides of a complete v1 handoff.
    let invalid = std::str::from_utf8(&exported.stdout)?.replace("%3A443", "%3A0");
    ensure!(invalid.as_bytes() != exported.stdout);
    let rejected = cli(
        directory.path(),
        &["config-uri", "import", "--uri", "-", "--output", "bad.yaml"],
        Some(invalid.as_bytes()),
    )
    .await?;
    ensure!(!rejected.status.success() && !directory.path().join("bad.yaml").exists());
    ensure!(
        rejected.stdout.is_empty()
            && !String::from_utf8_lossy(&rejected.stderr).contains(secret.expose_secret())
    );
    private_file(
        &directory.path().join("bad-source.yaml"),
        &client_yaml(&secret).replace(":443'", ":0'"),
    )?;
    let rejected = cli(
        directory.path(),
        &[
            "config-uri",
            "export",
            "--client",
            "bad-source.yaml",
            "--include-secret",
        ],
        None,
    )
    .await?;
    ensure!(!rejected.status.success() && rejected.stdout.is_empty());
    ensure!(String::from_utf8_lossy(&rejected.stderr).contains("endpoint"));
    ensure!(!String::from_utf8_lossy(&rejected.stderr).contains(secret.expose_secret()));
    let imported = cli(
        directory.path(),
        &[
            "config-uri",
            "import",
            "--uri",
            "-",
            "--output",
            "imported.yaml",
        ],
        Some(&exported.stdout),
    )
    .await?;
    ensure!(
        imported.status.success(),
        "profile import through stdin failed"
    );
    ensure!(
        !String::from_utf8_lossy(&imported.stdout).contains(secret.expose_secret())
            && !String::from_utf8_lossy(&imported.stderr).contains(secret.expose_secret()),
        "profile import disclosed its secret"
    );
    let config =
        ClientConfig::from_yaml_str(&fs::read_to_string(directory.path().join("imported.yaml"))?)
            .map_err(|_| anyhow::anyhow!("imported configuration is invalid"))?;
    ensure!(
        config.server.address == "private.example.invalid:443"
            && config.server.server_name == "private.example.invalid"
            && config.server.tunnel_path == "/private-tunnel"
            && config.server.credential_id == "private-test-user",
        "profile connection fields changed"
    );
    ensure!(
        config.server.secret.expose_secret() == secret.expose_secret(),
        "profile credential changed"
    );
    ensure!(
        !config.advanced.quiche_h3 && !config.auth.v2.enabled,
        "default profile selected a different protocol"
    );
    // A profile intentionally supplies new local defaults, not a full backup.
    ensure!(
        config.local.socks5.listen.port() == 1080,
        "profile local defaults changed"
    );
    Ok(())
}

#[tokio::test]
async fn profile_export_checks_the_encoded_link_before_output() -> Result<()> {
    let directory = TempDir::new()?;
    let work = directory.path();
    let source = work.join("client.yaml");
    let yaml = client_yaml(&SecretString::generate());
    private_file(&source, &yaml)?;
    let export = [
        "config-uri",
        "export",
        "--client",
        "client.yaml",
        "--include-secret",
    ];
    let seed = cli(work, &export, None).await?;
    ensure!(seed.status.success());
    let seed_link = seed
        .stdout
        .strip_suffix(b"\n")
        .context("missing export newline")?;
    let extra = 16 * 1024 - seed_link.len();
    // Form encoding uses three bytes for '~' and one for 'a'.
    let path = format!(
        "/private-tunnel{}{}",
        "~".repeat(extra / 3),
        "a".repeat(extra % 3)
    );
    fs::write(&source, yaml.replace("/private-tunnel", &path))?;
    let boundary = cli(work, &export, None).await?;
    ensure!(boundary.status.success() && boundary.stdout.len() == 16 * 1024 + 1);
    ensure!(String::from_utf8_lossy(&boundary.stderr).contains("resets local listeners"));
    let import = [
        "config-uri",
        "import",
        "--uri",
        "-",
        "--output",
        "recovered.yaml",
    ];
    ensure!(cli(work, &import, Some(&boundary.stdout))
        .await?
        .status
        .success());
    let recovered = fs::read_to_string(work.join("recovered.yaml"))?;
    ensure!(ClientConfig::from_yaml_str(&recovered)?.server.tunnel_path == path);

    fs::write(
        &source,
        yaml.replace("/private-tunnel", &format!("{path}a")),
    )?;
    let too_long = cli(work, &export, None).await?;
    ensure!(!too_long.status.success() && too_long.stdout.is_empty());
    let diagnostic = b"Error: profile URI v1 cannot represent these values in a link of at most 16 KiB. Use the YAML configuration.\n";
    ensure!(too_long.stderr == diagnostic);
    // Omitting the secret still leaves a usable shorter link.
    let public = cli(work, &export[..4], None).await?;
    ensure!(public.status.success() && public.stdout.len() < 16 * 1024);
    ensure!(cli(
        work,
        &["config-uri", "import", "--uri", "-", "--dry-run"],
        Some(&public.stdout)
    )
    .await?
    .status
    .success());

    fs::write(
        &source,
        yaml.replace("/private-tunnel", r#""/private\tpath""#),
    )?;
    let qr = ["config-uri", "export", "--client", "client.yaml", "--qr"];
    for args in [export.as_slice(), qr.as_slice()] {
        let invalid = cli(work, args, None).await?;
        ensure!(
            !invalid.status.success() && invalid.stdout.is_empty() && invalid.stderr == diagnostic
        );
    }
    Ok(())
}

#[tokio::test]
async fn profile_export_rejects_unrepresentable_connection_policies() -> Result<()> {
    let secret = SecretString::generate();
    let next_secret = SecretString::generate();
    let default_fingerprint = ClientAdvancedConfig::default().stealth.tls_fingerprint;
    let fingerprint = if default_fingerprint == TlsFingerprintMode::BrowserMimic {
        "browser_mimic"
    } else {
        "rustls_default"
    };
    let mut cases = vec![
        ("advanced.tls_key_exchange", "advanced:\n  tls_key_exchange: require_hybrid\n".to_owned()),
        ("advanced.end_to_end", "advanced:\n  end_to_end:\n    server_name: origin.invalid\n    cert_pin: sha256/AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA\n".to_owned()),
        ("server.ca_cert", "  ca_cert: /private/synthetic-ca.pem\n".to_owned()),
        ("auth.channel_binding", "auth:\n  channel_binding:\n    enabled: true\n    require: true\n".to_owned()),
        ("auth.channel_binding", "auth:\n  channel_binding:\n    enabled: false\n".to_owned()),
        ("auth.v2", "auth:\n  v2:\n    enabled: true\n  rotation:\n    active_epoch: '202607'\n".to_owned()),
        ("auth.rotation", format!("auth:\n  rotation:\n    auto_switch: true\n    next:\n      id: private-next-user\n      secret: '{}'\n      not_before: '2020-01-01T00:00:00Z'\n", next_secret.expose_secret())),
        ("advanced.stealth.cdn_fronting", format!("advanced:\n  stealth:\n    tls_fingerprint: {fingerprint}\n    cdn_fronting:\n      enabled: true\n      carrier: h2\n      trusted_tls_terminating_provider: true\n")),
        ("advanced.stealth.cdn_fronting", "advanced:\n  experimental_cloudflare_ws: true\n  stealth:\n    tls_fingerprint: rustls_default\n    cdn_fronting:\n      enabled: true\n      carrier: web_socket\n      trusted_tls_terminating_provider: true\n".to_owned()),
    ];
    if default_fingerprint == TlsFingerprintMode::BrowserMimic {
        cases.push((
            "advanced.stealth.tls_fingerprint",
            "advanced:\n  stealth:\n    tls_fingerprint: rustls_default\n".to_owned(),
        ));
    }
    #[cfg(feature = "experimental-h3")]
    cases.push((
        "advanced.quiche_h3",
        "advanced:\n  quiche_h3: true\n  stealth:\n    tls_fingerprint: browser_mimic\n".to_owned(),
    ));
    for (field, extra) in cases {
        let source = format!("{}{extra}", client_yaml(&secret));
        ensure!(
            ClientConfig::from_yaml_str(&source).is_ok(),
            "invalid fixture for {field}"
        );
        let directory = TempDir::new()?;
        private_file(&directory.path().join("source.yaml"), &source)?;
        for option in [None, Some("--include-secret"), Some("--qr")] {
            let mut args = vec!["config-uri", "export", "--client", "source.yaml"];
            args.extend(option);
            let output = cli(directory.path(), &args, None).await?;
            ensure!(
                !output.status.success(),
                "profile export silently discarded {field}"
            );
            ensure!(
                output.stdout.is_empty(),
                "rejected {field} export produced a profile"
            );
            let error = String::from_utf8_lossy(&output.stderr);
            ensure!(
                error.contains(field) && error.contains("YAML"),
                "missing actionable {field} export error"
            );
            for private in [
                secret.expose_secret(),
                next_secret.expose_secret(),
                "private.example.invalid",
                "/private-tunnel",
                "private-test-user",
                "private-next-user",
                "/private/synthetic-ca.pem",
            ] {
                ensure!(
                    !error.contains(private),
                    "rejected profile export disclosed configuration data"
                );
            }
        }
    }
    Ok(())
}

async fn compare_pair(client: &str, server: &str, succeeds: bool, lines: &[&str]) -> Result<()> {
    let dir = TempDir::new()?;
    let c = dir.path().join("private-client.yaml");
    let s = dir.path().join("private-server.yaml");
    private_file(&c, client)?;
    private_file(&s, server)?;
    let out = cli(
        dir.path(),
        &[
            "check-pair",
            "--client",
            "private-client.yaml",
            "--server",
            "private-server.yaml",
        ],
        None,
    )
    .await?;
    ensure!(
        out.status.success() == succeeds,
        "unexpected pair verdict for {lines:?}"
    );
    let report = String::from_utf8(out.stdout)?;
    for line in lines {
        ensure!(
            report.lines().any(|actual| actual == *line),
            "missing {line}"
        );
    }
    let error = String::from_utf8(out.stderr)?;
    let inputs = ClientConfig::from_yaml_str(client)?;
    for private in [
        "private",
        inputs.server.secret.expose_secret(),
        &inputs.server.address,
        &inputs.server.tunnel_path,
        &inputs.server.credential_id,
    ] {
        ensure!(
            !report.contains(private) && !error.contains(private),
            "pair disclosed input"
        );
    }
    ensure!(report.ends_with("remote connection: unverified (offline)\n"));
    ensure!(if succeeds {
        error.is_empty()
    } else {
        error == "Error: configuration pair mismatch\n"
    });
    ensure!(fs::read_to_string(c)? == client && fs::read_to_string(s)? == server);
    Ok(())
}

fn pair_server_yaml(secret: &SecretString) -> String {
    format!("version: 1\nlisten: '127.0.0.1:0'\ntls:\n  cert_path: private-chain.pem\n  key_path: private-key.pem\nmaverick:\n  tunnel_path: /private-tunnel\nfallback:\n  type: static\n  static_dir: public\nusers:\n  - id: private-test-user\n    secret: '{}'\n", secret.expose_secret())
}

#[tokio::test]
async fn offline_pair_checks_pre_auth_capacity_per_carrier() -> Result<()> {
    let secret = SecretString::generate();
    let client = client_yaml(&secret);
    let server = pair_server_yaml(&secret);
    let shortage = "H2 unavailable. H2 needs advanced.pre_auth_max_concurrent >= 2.";
    let none = [
        "shared TCP carriers: none",
        "shared UDP carriers: none",
        shortage,
    ];
    let front = "  stealth:\n    tls_fingerprint: rustls_default\n    cdn_fronting:\n      enabled: true\n      carrier: web_socket\n      trusted_tls_terminating_provider: true\n";
    let ws = format!("{client}advanced:\n{front}");
    let one = format!("{server}advanced:\n  pre_auth_max_concurrent: 1\n{front}");
    compare_pair(
        &ws,
        &one,
        true,
        &[
            "shared TCP carriers: WebSocket",
            "shared UDP carriers: none",
        ],
    )
    .await?;
    compare_pair(&ws.replace("web_socket", "h2"), &one, false, &none).await?;

    if cfg!(feature = "experimental-h3") {
        let dual = format!("{server}advanced:\n  dual_h2_h3: true\n  pre_auth_max_concurrent: 1\n");
        let two = dual.replace("pre_auth_max_concurrent: 1", "pre_auth_max_concurrent: 2");
        let h3 = format!("{client}advanced:\n  quiche_h3: true\n  stealth:\n    tls_fingerprint: browser_mimic\n");
        let automatic = h3.replace("quiche_h3", "auto_h3");
        let shared = ["shared TCP carriers: H3", "shared UDP carriers: H3"];
        compare_pair(&client, &dual, false, &none).await?;
        compare_pair(&h3, &dual, true, &shared).await?;
        for policy in ["native_required", "allow_reliable"] {
            let auto = format!("{automatic}  udp_policy: {policy}\n");
            compare_pair(
                &auto,
                &dual,
                true,
                &[
                    shared[0],
                    shared[1],
                    "H2 fallback unavailable. H2 needs advanced.pre_auth_max_concurrent >= 2.",
                ],
            )
            .await?;
            let udp = if policy == "native_required" {
                shared[1]
            } else {
                "shared UDP carriers: H2, H3"
            };
            compare_pair(&auto, &two, true, &["shared TCP carriers: H2, H3", udp]).await?;
        }
        let dns = client.replacen(
            "local:\n",
            "local:\n  dns:\n    enabled: true\n    listen: '127.0.0.1:0'\n",
            1,
        );
        let resolver = "dns:\n  upstream: '127.0.0.1:53'\n";
        compare_pair(
            &dns,
            &format!("{dual}{resolver}"),
            false,
            &[shortage, "configured DNS relay: mismatch"],
        )
        .await?;
        compare_pair(
            &dns,
            &format!("{two}{resolver}"),
            true,
            &[
                "shared TCP carriers: H2",
                "shared UDP carriers: H2",
                "configured DNS relay: match",
            ],
        )
        .await?;
    }
    Ok(())
}

#[tokio::test]
async fn offline_pair_checks_shared_policy_and_the_selected_credential() -> Result<()> {
    let secret = SecretString::generate();
    let other = SecretString::generate();
    let c = client_yaml(&secret);
    let s = pair_server_yaml(&secret);
    compare_pair(
        &c,
        &s,
        true,
        &[
            "shared TCP carriers: H2",
            "shared UDP carriers: H2",
            "selected credential: match",
            "TLS key exchange policies: client=prefer_hybrid, server=prefer_hybrid",
            "negotiated TLS group: unverified (offline)",
        ],
    )
    .await?;
    let dns = c.replacen(
        "local:\n",
        "local:\n  dns:\n    enabled: true\n    listen: '127.0.0.1:0'\n",
        1,
    );
    compare_pair(&dns, &s, false, &["configured DNS relay: mismatch"]).await?;
    compare_pair(
        &dns,
        &format!("{s}dns:\n  upstream: '127.0.0.1:53'\n"),
        true,
        &["configured DNS relay: match"],
    )
    .await?;
    for (client_policy, server_policy) in [
        ("prefer_hybrid", "require_hybrid"),
        ("require_hybrid", "prefer_hybrid"),
        ("require_hybrid", "require_hybrid"),
    ] {
        compare_pair(
            &format!("{c}advanced:\n  tls_key_exchange: {client_policy}\n"),
            &format!("{s}advanced:\n  tls_key_exchange: {server_policy}\n"),
            true,
            &[
                &format!(
                    "TLS key exchange policies: client={client_policy}, server={server_policy}"
                ),
                "negotiated TLS group: unverified (offline)",
            ],
        )
        .await?;
    }
    compare_pair(
        &c,
        &format!("{s}    enabled: false\n"),
        false,
        &["selected credential: disabled user"],
    )
    .await?;
    compare_pair(
        &c,
        &s.replace(secret.expose_secret(), other.expose_secret()),
        false,
        &["selected credential: secret mismatch"],
    )
    .await?;
    compare_pair(
        &c,
        &s.replace("/private-tunnel", "/private-other"),
        false,
        &["tunnel path: mismatch"],
    )
    .await?;
    let protected = format!("{c}advanced:\n  end_to_end:\n    server_name: private.invalid\n    cert_pin: sha256/AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA\n");
    let protected_server = format!("{s}advanced:\n  end_to_end: true\n");
    compare_pair(
        &protected,
        &protected_server,
        true,
        &[
            "origin protection: match",
            "TLS key exchange policies: client=prefer_hybrid, server=prefer_hybrid",
            "negotiated TLS group: unverified (offline)",
        ],
    )
    .await?;
    compare_pair(&protected, &s, false, &["origin protection: mismatch"]).await?;
    let rotated = format!("{c}auth:\n  rotation:\n    auto_switch: true\n    next:\n      id: private-next\n      secret: '{}'\n      not_before: '2000-01-01T00:00:00Z'\n", other.expose_secret());
    compare_pair(
        &rotated,
        &s,
        false,
        &["selected credential: no enabled credential in its acceptance window"],
    )
    .await?;
    let overlap = format!("{s}    rotation:\n      previous:\n        - id: private-next\n          secret: '{}'\n          not_before: '2000-01-01T00:00:00Z'\n          not_after: '9999-01-01T00:00:00Z'\n", other.expose_secret());
    compare_pair(&rotated, &overlap, true, &["selected credential: match"]).await?;
    compare_pair(
        &rotated,
        &overlap.replace("9999-", "2001-"),
        false,
        &["selected credential: no enabled credential in its acceptance window"],
    )
    .await?;
    let v2 =
        format!("{c}auth:\n  v2:\n    enabled: true\n  rotation:\n    active_epoch: '202607'\n");
    compare_pair(&v2, &s, false, &["authentication version/epoch: mismatch"]).await?;
    compare_pair(
        &c,
        &format!("{s}auth:\n  channel_binding:\n    enabled: false\n"),
        false,
        &["TLS channel binding policy: mismatch"],
    )
    .await?;
    if cfg!(feature = "experimental-h3") {
        let h3_server = format!("{s}advanced:\n  quiche_h3: true\n");
        compare_pair(
            &c,
            &h3_server,
            false,
            &["shared TCP carriers: none", "shared UDP carriers: none"],
        )
        .await?;
        let auto = format!("{c}advanced:\n  auto_h3: true\n  stealth:\n    tls_fingerprint: browser_mimic\n  udp_policy: native_required\n");
        compare_pair(
            &auto,
            &s,
            false,
            &["shared TCP carriers: H2", "shared UDP carriers: none"],
        )
        .await?;
        compare_pair(
            &auto.replace("native_required", "allow_reliable"),
            &s,
            true,
            &["shared UDP carriers: H2"],
        )
        .await?;
    }
    Ok(())
}

#[tokio::test]
async fn offline_pair_redacts_read_and_parse_errors() -> Result<()> {
    let dir = TempDir::new()?;
    let args = [
        "check-pair",
        "--client",
        "private-client.yaml",
        "--server",
        "private-server.yaml",
    ];
    expect_check_error(dir.path(), &args, "cannot read client configuration").await?;
    private_file(
        &dir.path().join("private-client.yaml"),
        &client_yaml(&SecretString::generate()),
    )?;
    private_file(
        &dir.path().join("private-server.yaml"),
        "private-invalid: [",
    )?;
    let build = if cfg!(feature = "experimental-h3") {
        "H2 and H3"
    } else {
        "H2 only"
    };
    expect_check_error(
        dir.path(),
        &args,
        &format!("server configuration rejected (compiled direct transports: {build})"),
    )
    .await
}

#[tokio::test]
async fn check_staged_origin_chain_with_only_inner_trust() -> Result<()> {
    use rcgen::{BasicConstraints, CertificateParams, DnType, IsCa, Issuer, KeyPair};
    let dir = TempDir::new()?;
    let work = dir.path();
    let ca_params = |name| -> Result<CertificateParams> {
        let mut p = CertificateParams::new(Vec::<String>::new())?;
        p.distinguished_name.push(DnType::CommonName, name);
        p.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
        Ok(p)
    };
    let ca = ca_params("test root")?;
    let key = KeyPair::generate()?;
    private_file(&work.join("private-ca.pem"), &ca.self_signed(&key)?.pem())?;
    let ca = Issuer::from_params(&ca, key);
    let intermediate = ca_params("test intermediate")?;
    let key = KeyPair::generate()?;
    let issuer_pem = intermediate.signed_by(&key, &ca)?.pem();
    let mut short_intermediate = intermediate.clone();
    short_intermediate.not_after = rcgen::date_time_ymd(2030, 5, 2);
    let short_issuer_pem = short_intermediate.signed_by(&key, &ca)?.pem();
    let issuer = Issuer::from_params(&intermediate, key);
    let name = "private-origin.invalid";
    let leaf_params = CertificateParams::new(vec![name.into()])?;
    let key = KeyPair::generate()?;
    let leaf = leaf_params.signed_by(&key, &issuer)?;
    let chain_path = work.join("private-chain.pem");
    let chain = leaf.pem() + &issuer_pem;
    private_file(&chain_path, &chain)?;
    let pin = cli(work, &["pin-cert", "--cert", "private-chain.pem"], None).await?;
    ensure!(pin.status.success());
    let pin = String::from_utf8(pin.stdout)?;
    let client = client_yaml(&SecretString::generate());
    let yaml = format!("{client}  ca_cert: private-outer.pem\nadvanced:\n  end_to_end:\n    server_name: {name}\n    ca_cert: private-ca.pem\n    cert_pin: '{}'\n", pin.trim());
    let config_path = work.join("private-client.yaml");
    private_file(&config_path, &yaml)?;
    let args = [
        "check-config",
        "--kind",
        "client",
        "-c",
        "private-client.yaml",
        "--origin-cert",
        "private-chain.pem",
    ];
    let output = cli(work, &args, None).await?;
    ensure!(
        output.status.success()
            && output.stdout
                == b"staged origin certificate chain, name, validity and leaf pin: OK (offline)\n"
            && output.stderr.is_empty()
    );
    ensure!(fs::read_to_string(&config_path)? == yaml && fs::read_to_string(&chain_path)? == chain);
    // A short-lived replacement, distinct from the saved, long-lived certificate.
    let mut scheduled = leaf_params.clone();
    scheduled.not_before = rcgen::date_time_ymd(2030, 5, 1);
    scheduled.not_after = rcgen::date_time_ymd(2030, 5, 3);
    let replacement = scheduled.signed_by(&key, &issuer)?.pem();
    let replacement_chain = replacement.clone() + &issuer_pem;
    fs::write(&chain_path, &replacement_chain)?;
    let pin_output = cli(work, &["pin-cert", "--cert", "private-chain.pem"], None).await?;
    ensure!(pin_output.status.success());
    let new_pin = String::from_utf8(pin_output.stdout)?;
    let staged_yaml = yaml.replace(pin.trim(), new_pin.trim());
    let at = |instant| [args.as_slice(), &["--at", instant]].concat();
    let cutover = "2030-05-01T00:00:00Z";
    let rollback = "2030-05-03T00:00:01Z";
    let ok = b"staged origin certificate chain, name, validity and leaf pin: OK at supplied time (offline)\n";
    expect_check_error(work, &at(cutover), "staged origin leaf pin mismatch").await?;
    fs::write(&config_path, &staged_yaml)?;
    let early = "staged origin certificate chain not yet valid at supplied time";
    let late = "staged origin certificate chain expired at supplied time";
    expect_check_error(work, &at("2030-04-30T23:59:59Z"), early).await?;
    for time in [cutover, "2030-05-01T08:00:00+08:00", "2030-05-03T00:00:00Z"] {
        let out = cli(work, &at(time), None).await?;
        ensure!(out.status.success() && out.stdout == ok && out.stderr.is_empty());
    }
    expect_check_error(work, &at(rollback), late).await?;
    ensure!(
        fs::read_to_string(&config_path)? == staged_yaml
            && fs::read_to_string(&chain_path)? == replacement_chain
    );
    fs::write(&chain_path, replacement + &short_issuer_pem)?;
    expect_check_error(work, &at("2030-05-02T00:00:01Z"), late).await?;
    // Restore the saved chain and configuration, checking the pin in both directions.
    fs::write(&chain_path, &chain)?;
    expect_check_error(work, &at(rollback), "staged origin leaf pin mismatch").await?;
    fs::write(&config_path, &yaml)?;
    let restored = cli(work, &at(rollback), None).await?;
    ensure!(restored.status.success() && restored.stdout == ok && restored.stderr.is_empty());
    for time in ["2030-05-01T00:00:00", "private-invalid-time"] {
        expect_check_error(
            work,
            &at(time),
            "--at requires an RFC3339 timestamp with a UTC offset",
        )
        .await?;
    }
    expect_check_error(
        work,
        &at("1969-12-31T23:59:59Z"),
        "--at must be at or after the Unix epoch",
    )
    .await?;
    let no_chain = cli(work, &[&args[..5], &["--at", cutover]].concat(), None).await?;
    ensure!(!no_chain.status.success() && no_chain.stdout.is_empty());
    let error = String::from_utf8(no_chain.stderr)?;
    ensure!(error.contains("--origin-cert") && !error.contains("private-client.yaml"));
    let other = rcgen::generate_simple_self_signed(vec![name.into()])?;
    private_file(&work.join("private-wrong.pem"), &other.cert.pem())?;
    for (input, error) in [
        (
            yaml.replace(name, "different.invalid"),
            "staged origin certificate name mismatch",
        ),
        (
            yaml.replace(
                pin.trim(),
                "sha256/AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA",
            ),
            "staged origin leaf pin mismatch",
        ),
        (
            yaml.replace("private-outer.pem", "private-ca.pem").replace(
                "    ca_cert: private-ca.pem",
                "    ca_cert: private-wrong.pem",
            ),
            "staged origin certificate chain is untrusted or incomplete",
        ),
        (
            yaml.replace("private-ca.pem", "missing.pem"),
            "cannot load configured origin trust roots",
        ),
        (
            client,
            "--origin-cert requires a protected H2 client configuration",
        ),
    ] {
        fs::write(&config_path, &input)?;
        expect_check_error(work, &args, error).await?;
        expect_check_error(work, &at(cutover), error).await?;
        ensure!(fs::read_to_string(&config_path)? == input);
    }
    fs::write(&config_path, &yaml)?;
    let mut expired = leaf_params;
    expired.not_after = rcgen::date_time_ymd(2001, 1, 1);
    fs::write(
        &chain_path,
        expired.signed_by(&key, &issuer)?.pem() + &issuer_pem,
    )?;
    expect_check_error(
        work,
        &args,
        "staged origin certificate outside its validity period",
    )
    .await?;
    fs::write(&chain_path, leaf.pem())?;
    expect_check_error(
        work,
        &args,
        "staged origin certificate chain is untrusted or incomplete",
    )
    .await?;
    fs::write(&chain_path, "")?;
    expect_check_error(work, &args, "empty staged origin certificate chain").await?;
    fs::remove_file(&chain_path)?;
    expect_check_error(work, &args, "cannot read staged origin certificate chain").await?;
    let mut server_args = args;
    server_args[2] = "server";
    expect_check_error(work, &server_args, "--origin-cert requires --kind client").await?;
    expect_check_error(
        work,
        &[server_args.as_slice(), &["--at", cutover]].concat(),
        "--origin-cert requires --kind client",
    )
    .await
}

#[tokio::test]
async fn check_pair_at_rotation_boundaries() -> Result<()> {
    let dir = TempDir::new()?;
    let work = dir.path();
    let old = SecretString::generate();
    let new = SecretString::generate();
    let client = client_yaml(&old);
    let rotating = format!("{client}auth:\n  rotation:\n    auto_switch: true\n    next:\n      id: private-new\n      secret: '{}'\n      not_before: '2030-04-01T00:30:00Z'\n", new.expose_secret());
    let server = format!("version: 1\nlisten: '127.0.0.1:0'\ntls:\n  cert_path: private-chain.pem\n  key_path: private-key.pem\nmaverick:\n  tunnel_path: /private-tunnel\nfallback:\n  type: static\n  static_dir: public\nusers:\n  - id: private-new\n    secret: '{}'\n    enabled: true\n    rotation:\n      previous:\n      - id: private-test-user\n        secret: '{}'\n        not_before: '2030-04-01T00:00:00Z'\n        not_after: '2030-04-01T01:00:00Z'\n", new.expose_secret(), old.expose_secret());
    let cpath = work.join("private-client.yaml");
    let spath = work.join("private-server.yaml");
    private_file(&cpath, &rotating)?;
    private_file(&spath, &server)?;
    let args = [
        "check-pair",
        "--client",
        "private-client.yaml",
        "--server",
        "private-server.yaml",
        "--at",
    ];
    let disabled = server.replace("enabled: true", "enabled: false");
    let different = SecretString::generate();
    let wrong = server.replace(new.expose_secret(), different.expose_secret());
    let missing = "no enabled credential in its acceptance window";
    for (c, s, at, cslot, sslot, verdict) in [
        (
            &rotating,
            &server,
            "2030-03-31T23:59:59Z",
            "active",
            "none",
            missing,
        ),
        (
            &rotating,
            &server,
            "2030-04-01T00:00:00Z",
            "active",
            "previous",
            "match",
        ),
        (
            &rotating,
            &server,
            "2030-04-01T00:29:59Z",
            "active",
            "previous",
            "match",
        ),
        (
            &rotating,
            &server,
            "2030-04-01T08:30:00+08:00",
            "next",
            "active",
            "match",
        ),
        (
            &client,
            &server,
            "2030-04-01T00:59:59Z",
            "active",
            "previous",
            "match",
        ),
        (
            &client,
            &server,
            "2030-04-01T01:00:00Z",
            "active",
            "none",
            missing,
        ),
        (
            &rotating,
            &wrong,
            "2030-04-01T00:30:00Z",
            "next",
            "active",
            "secret mismatch",
        ),
        (
            &rotating,
            &disabled,
            "2030-04-01T01:00:00Z",
            "next",
            "none",
            "disabled user",
        ),
    ] {
        if fs::read_to_string(&cpath)? != *c {
            fs::write(&cpath, c)?;
        }
        if fs::read_to_string(&spath)? != *s {
            fs::write(&spath, s)?;
        }
        let mut argv = args.to_vec();
        argv.push(at);
        let out = cli(work, &argv, None).await?;
        let matched = verdict == "match";
        ensure!(
            out.status.success() == matched,
            "unexpected rotation result at {at}"
        );
        let report = String::from_utf8(out.stdout)?;
        ensure!(report.ends_with(&format!("client credential at supplied time: {cslot}\nserver credential at supplied time: {sslot}\nselected credential: {verdict}\nremote connection: unverified (offline)\n")));
        ensure!(
            !report.contains("private")
                && !report.contains(old.expose_secret())
                && !report.contains(new.expose_secret())
                && !report.contains(different.expose_secret())
        );
        ensure!(if matched {
            out.stderr.is_empty()
        } else {
            out.stderr == b"Error: configuration pair mismatch\n"
        });
        ensure!(fs::read_to_string(&cpath)? == *c && fs::read_to_string(&spath)? == *s);
    }
    for invalid in ["2030-04-01T00:30:00", "private-invalid-time"] {
        let mut argv = args.to_vec();
        argv.push(invalid);
        expect_check_error(
            work,
            &argv,
            "--at requires an RFC3339 timestamp with a UTC offset",
        )
        .await?;
    }
    Ok(())
}

#[tokio::test]
async fn profile_import_preview_checks_the_requested_output() -> Result<()> {
    let dir = TempDir::new()?;
    let work = dir.path();
    let base = "maverick://profile/v1?server=example.invalid%3A443&name=example.invalid&path=%2Fexample&mode=auto";
    let secret = SecretString::generate();
    let pin = "sha256/AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA";
    let complete = format!(
        "{base}&credential_id=test-user&secret={}&cert_pin={pin}",
        secret.expose_secret()
    );
    let no_secret = format!("{base}&credential_id=test-user");
    let no_id = format!("{base}&secret={}", secret.expose_secret());
    let args = ["config-uri", "import", "--uri", "-"];
    let inspect = cli(work, &args, Some(no_secret.as_bytes())).await?;
    let summary = String::from_utf8(inspect.stdout)?;
    ensure!(
        inspect.status.success()
            && inspect.stderr.is_empty()
            && summary.contains("credential_id: [REDACTED]")
            && summary.contains("secret: [MISSING]")
            && summary.contains("cert_pin: [MISSING]")
            && !summary.contains("test-user")
    );
    private_file(&work.join("occupied.yaml"), "keep")?;
    #[cfg(unix)]
    std::os::unix::fs::symlink("absent.yaml", work.join("link.yaml"))?;
    for (uri, path, message) in [
        (&no_secret, "new.yaml", "must include secret"),
        (&no_id, "new.yaml", "must include credential_id"),
        (&complete, "occupied.yaml", "refusing to overwrite"),
        (&complete, "absent-parent/new.yaml", "output parent"),
        #[cfg(unix)]
        (&complete, "link.yaml", "refusing to overwrite"),
    ] {
        let mut write = args.to_vec();
        write.extend(["--output", path]);
        let mut preview = write.clone();
        preview.push("--dry-run");
        for op in [preview, write] {
            let out = cli(work, &op, Some(uri.as_bytes())).await?;
            let error = String::from_utf8(out.stderr)?;
            ensure!(!out.status.success() && out.stdout.is_empty() && error.contains(message));
            ensure!(!error.contains(secret.expose_secret()));
        }
    }
    ensure!(fs::read_to_string(work.join("occupied.yaml"))? == "keep");
    ensure!(!work.join("absent.yaml").exists() && !work.join("absent-parent").exists());
    let mut preview = args.to_vec();
    preview.extend(["--output", "new.yaml", "--dry-run"]);
    let out = cli(work, &preview, Some(complete.as_bytes())).await?;
    let report = String::from_utf8(out.stdout)?;
    ensure!(out.status.success() && out.stderr.is_empty() && !work.join("new.yaml").exists());
    ensure!(
        report.contains("configuration: valid for import")
            && report.contains("credential_id: [REDACTED]")
            && report.contains("secret: [REDACTED]")
            && report.contains("cert_pin: [REDACTED]")
            && !report.contains("test-user")
            && !report.contains(pin)
            && !report.contains(secret.expose_secret())
    );
    preview.pop();
    ensure!(cli(work, &preview, Some(complete.as_bytes()))
        .await?
        .status
        .success());
    let cfg = ClientConfig::from_yaml_str(&fs::read_to_string(work.join("new.yaml"))?)?;
    ensure!(cfg.server.secret == secret);
    ensure!(cfg.server.credential_id == "test-user" && cfg.server.cert_pin.as_deref() == Some(pin));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        ensure!(fs::metadata(work.join("new.yaml"))?.permissions().mode() & 0o777 == 0o600);
    }
    Ok(())
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
#[tokio::test]
async fn profile_clipboard_preview_preserves_link_until_file_import() -> Result<()> {
    use std::os::unix::fs::PermissionsExt;

    let dir = TempDir::new()?;
    let work = dir.path();
    let (read, clear) = if cfg!(target_os = "macos") {
        ("pbpaste", "pbcopy")
    } else {
        ("wl-paste", "wl-copy")
    };
    // Restrict PATH for this CLI child so it can only reach the test clipboard.
    for (name, command) in [(read, "/bin/cat clipboard"), (clear, ": > clipboard")] {
        let path = work.join(name);
        fs::write(&path, format!("#!/bin/sh\n{command}\n"))?;
        fs::set_permissions(path, fs::Permissions::from_mode(0o700))?;
    }
    let secret = SecretString::generate();
    let uri = format!(
        "maverick://profile/v1?server=example.invalid%3A443&name=example.invalid&path=%2Fexample&mode=auto&credential_id=test-user&secret={}",
        secret.expose_secret()
    );
    let clipboard = work.join("clipboard");
    private_file(&clipboard, &uri)?;
    private_file(&work.join("occupied.yaml"), "keep")?;
    for (args, success) in [
        (vec!["--dry-run", "--output", "client.yaml"], true),
        (vec!["--output", "occupied.yaml"], false),
        (vec!["--output", "client.yaml"], true),
    ] {
        let mut command = vec!["config-uri", "import", "--clipboard"];
        command.extend(args);
        let result = cli_with_path(work, &command, None, Some(work)).await?;
        ensure!(result.status.success() == success);
        for output in [result.stdout, result.stderr] {
            ensure!(!String::from_utf8(output)?.contains(secret.expose_secret()));
        }
        if command.contains(&"--dry-run") || !success {
            ensure!(fs::read_to_string(&clipboard)? == uri && !work.join("client.yaml").exists());
        }
    }
    ensure!(fs::read(&clipboard)?.is_empty());
    ensure!(fs::read_to_string(work.join("occupied.yaml"))? == "keep");
    let cfg = ClientConfig::from_yaml_str(&fs::read_to_string(work.join("client.yaml"))?)?;
    ensure!(cfg.server.secret == secret);
    Ok(())
}

#[cfg(unix)]
#[tokio::test]
async fn offline_local_check_applies_default_permissions_and_client_tcp_layout() -> Result<()> {
    use std::os::unix::fs::PermissionsExt;

    let dir = TempDir::new()?;
    let work = dir.path();
    let path = work.join("private-client.yaml");
    let args = [
        "check-config",
        "--kind",
        "client",
        "-c",
        "private-client.yaml",
    ];
    let mut local = args.to_vec();
    local.push("--check-local");
    let reserved = std::net::TcpListener::bind("127.0.0.1:0")?;
    let port = reserved.local_addr()?.port();
    let base = client_yaml(&SecretString::generate());
    private_file(&path, &base)?;
    for (socks, http, enabled, conflict) in [
        ("127.0.0.1", "127.0.0.1", true, true),
        ("0.0.0.0", "127.0.0.1", true, true),
        ("[::1]", "[::]", true, true),
        ("127.0.0.1", "127.0.0.1", false, false),
        ("127.0.0.1", "127.0.0.2", true, false),
        ("127.0.0.1", "[::1]", true, false),
    ] {
        let yaml = base.replace("127.0.0.1:0", &format!("{socks}:{port}")).replace(
            "\nserver:", &format!("\n  dns:\n    enabled: true\n    listen: '{socks}:{port}'\n  http_connect:\n    enabled: {enabled}\n    listen: '{http}:{port}'\nserver:"),
        ) + "advanced:\n  allow_non_loopback_listeners: true\n";
        fs::write(&path, &yaml)?;
        if conflict {
            expect_check_error(
                work,
                &local,
                "local.socks5.listen and local.http_connect.listen overlap on TCP",
            )
            .await?;
        } else {
            let out = cli(work, &local, None).await?;
            ensure!(out.status.success() && out.stderr.is_empty());
            ensure!(out.stdout == b"configuration file permissions: OK (default startup)\nconfigured TCP listener overlap: none detected\nport availability: unverified (offline)\n");
        }
        ensure!(fs::read_to_string(&path)? == yaml);
    }

    fs::write(
        &path,
        base.replace(
            "\nserver:",
            "\n  http_connect:\n    enabled: true\n    listen: '127.0.0.1:0'\nserver:",
        ),
    )?;
    ensure!(cli(work, &local, None).await?.status.success());
    fs::set_permissions(&path, fs::Permissions::from_mode(0o640))?;
    expect_check_error(
        work,
        &local,
        "configuration is accessible by group/other users; restrict permissions with chmod 600",
    )
    .await?;
    let plain = cli(work, &args, None).await?;
    ensure!(plain.status.success() && plain.stdout == b"client config OK\n");
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600))?;
    local.push("--explain");
    let out = cli(work, &local, None).await?;
    ensure!(
        out.status.success()
            && String::from_utf8(out.stdout)?.contains("configured route: direct H2")
    );
    Ok(())
}

#[tokio::test]
async fn offline_local_check_uses_the_configured_server_transports() -> Result<()> {
    let dir = TempDir::new()?;
    let work = dir.path();
    let secret = SecretString::generate();
    let addr = std::net::TcpListener::bind("127.0.0.1:0")?;
    let port = addr.local_addr()?.port();
    let base = format!("version: 1\nlisten: '0.0.0.0:{port}'\ntls:\n  cert_path: missing.pem\n  key_path: missing.key\nmaverick:\n  tunnel_path: /test\nusers:\n  - id: example\n    secret: '{}'\nfallback:\n  type: static\n  static_dir: public\nmetrics:\n  enabled: true\n  listen: '127.0.0.1:{port}'\n", secret.expose_secret());
    let path = work.join("private-server.yaml");
    private_file(&path, &base)?;
    let args = [
        "check-config",
        "--kind",
        "server",
        "-c",
        "private-server.yaml",
        "--check-local",
    ];
    expect_check_error(
        work,
        &args,
        "server listen and metrics.listen overlap on TCP",
    )
    .await?;
    fs::write(&path, base.replace("enabled: true", "enabled: false"))?;
    ensure!(cli(work, &args, None).await?.status.success());
    if cfg!(feature = "experimental-h3") {
        fs::write(&path, format!("{base}advanced:\n  dual_h2_h3: true\n"))?;
        expect_check_error(
            work,
            &args,
            "server listen and metrics.listen overlap on TCP",
        )
        .await?;
        fs::write(&path, format!("{base}advanced:\n  quiche_h3: true\n"))?;
        ensure!(cli(work, &args, None).await?.status.success());
    }
    Ok(())
}
