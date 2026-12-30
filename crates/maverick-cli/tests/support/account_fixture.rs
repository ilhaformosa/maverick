//! Four local clients with either one shared account or independent quotas.
use super::*;
use crate::native_udp::{packet, socks_udp};
use maverick_core::{ClientConfig, ServerConfig};
use serde_json::{json, Value};
use std::fs;
use tokio::net::UdpSocket;

// Cli reaps its owned process and reader on drop. Keep the directory alive
// through that cleanup, including when a measurement returns early.
pub(super) struct Group {
    pub(super) clients: Vec<Cli>,
    pub(super) server: Cli,
    fixture: Fixture,
    pub(super) socks: [SocketAddr; 4],
    pub(super) metrics: SocketAddr,
    users: [usize; 4],
    probe: bool,
}

// Edit only the private files created by Fixture. The typed config serializer
// would redact the credential. Never propagate a parser's input excerpt.
fn template(path: &Path) -> Result<Value> {
    serde_saphyr::from_str(&fs::read_to_string(path)?)
        .map_err(|_| anyhow::anyhow!("invalid fixture template"))
}

fn configure_server(
    fixture: &Fixture,
    shared: bool,
    limits: [usize; 4],
    rates: [u64; 4],
) -> Result<ServerConfig> {
    let n = if shared { 1 } else { 4 };
    if shared {
        ensure!(
            limits == [limits[0]; 4] && rates == [rates[0]; 4],
            "conflicting shared limits"
        );
    }
    fixture.server_config_with_metrics(true)?;
    let path = fixture.directory.path().join("server.yaml");
    let mut document = template(&path)?;
    let mut users = Vec::with_capacity(n);
    for i in 0..n {
        let secret = SecretString::generate();
        let mut user = json!({
            "id":format!("account-{i}"), "secret":secret.expose_secret(),
            "max_concurrent_flows":limits[i]
        });
        if rates[i] != 0 {
            user["rate_limit"] = json!({"bytes_per_second":rates[i]});
        }
        users.push(user);
    }
    document["users"] = Value::Array(users);
    fs::write(&path, serde_json::to_vec(&document)?)?;
    let server = ServerConfig::from_yaml_str(&fs::read_to_string(&path)?)
        .map_err(|_| anyhow::anyhow!("invalid server fixture"))?;
    ensure!(
        server.users.len() == n
            && server.auth.v2.enabled
            && server.auth.v2.require
            && server.advanced.quiche_h3
            && !server.advanced.dual_h2_h3
            && server.advanced.max_concurrent_connections == 16
            && server.advanced.max_concurrent_connections_per_source == 16,
        "unexpected server policy"
    );
    for (i, user) in server.users.iter().enumerate() {
        ensure!(
            user.enabled
                && user.id == format!("account-{i}")
                && user.max_concurrent_flows == Some(u32::try_from(limits[i])?)
                && user.rate_limit.as_ref().map(|r| r.bytes_per_second)
                    == (rates[i] != 0).then_some(rates[i])
                && server.users[..i]
                    .iter()
                    .all(|u| u.id != user.id && u.secret != user.secret),
            "incorrect account policy for role {i}"
        );
    }
    Ok(server)
}

fn configure_client(
    fixture: &Fixture,
    address: SocketAddr,
    server: &ServerConfig,
    id: usize,
    user: usize,
) -> Result<()> {
    let name = format!("client-{id}.yaml");
    fixture.client_config(&name, address, true, Fault::None)?;
    let path = fixture.directory.path().join(name);
    let mut document = template(&path)?;
    let account = &server.users[user];
    document["server"]["credential_id"] = json!(account.id);
    document["server"]["secret"] = json!(account.secret.expose_secret());
    document["advanced"]["udp_policy"] = json!("native_required");
    fs::write(&path, serde_json::to_vec(&document)?)?;
    let client = ClientConfig::from_yaml_private(&fs::read_to_string(&path)?)
        .map_err(|_| anyhow::anyhow!("invalid client fixture for role {id}"))?;
    ensure!(
        client.auth.v2.enabled
            && client.advanced.quiche_h3
            && !client.advanced.auto_h3
            && client.server.address == address.to_string()
            && client.server.credential_id == account.id
            && client.server.secret == account.secret
            && client.advanced.max_concurrent_flows
                > account.max_concurrent_flows.context("missing quota")?,
        "incorrect mapping or local limit for role {id}"
    );
    Ok(())
}

pub(super) async fn start(
    (server_program, client_programs): (Command, [Command; 4]),
    shared: bool,
    limits: [usize; 4],
    rates: [u64; 4],
    probe: bool,
) -> Result<Group> {
    ensure!(
        std::env::var_os("TOKIO_WORKER_THREADS").is_none(),
        "use default workers"
    );
    let fixture = Fixture::for_transport(true, 16)?;
    let config = configure_server(&fixture, shared, limits, rates)?;
    let dir = fixture.directory.path();
    let mut server = Cli::spawn_command(server_program, dir, "server", "server.yaml", &[], None)?;
    let address = server.ready(SERVER_READY).await?;
    let metrics = server.ready(METRICS_READY).await?;
    let users = if shared { [0; 4] } else { [0, 1, 2, 3] };
    let mut clients = Vec::with_capacity(4);
    let mut socks = [SocketAddr::from(([127, 0, 0, 1], 0)); 4];
    for (id, (user, command)) in users.into_iter().zip(client_programs).enumerate() {
        configure_client(&fixture, address, &config, id, user)?;
        let mut client = Cli::spawn_command(
            command,
            dir,
            "client",
            &format!("client-{id}.yaml"),
            &["--report", &format!("report-{id}.json")],
            None,
        )?;
        socks[id] = client.ready(SOCKS_READY).await?;
        client.ready(HTTP_READY).await?;
        clients.push(client);
    }
    Ok(Group {
        clients,
        server,
        fixture,
        socks,
        metrics,
        users,
        probe,
    })
}

fn counts(source: &Value, keys: &[&str], zero: &[&str]) -> Result<Value> {
    let mut out = json!({});
    for &key in keys.iter().chain(zero) {
        let n = source[key]
            .as_u64()
            .with_context(|| format!("missing counter {key}"))?;
        out[key] = json!(n);
    }
    for &key in zero {
        ensure!(out[key] == 0, "unexpected counter {key}");
    }
    Ok(out)
}

fn client_report(raw: &Value, id: usize, user: usize, expected: usize) -> Result<Value> {
    let source = &raw["tcp"];
    soak::check_relay_ends(raw, expected).with_context(|| format!("account {id} TCP endings"))?;
    ensure!(
        raw["compiled_h3"] == true
            && raw["configured"]["tcp_preference"] == "h3"
            && source["h3_admitted"] == expected
            && source["last_admitted_carrier"] == "h3"
            && source["last_failure"].is_null()
            && raw["local"]["socks_tcp"]["newest_failure_reason"].is_null(),
        "unexpected client route or admission for role {id}"
    );
    let mut tcp = counts(
        source,
        &["requests", "h3_admitted", "flows_with_reply"],
        &[
            "open_failures",
            "h2_admitted",
            "websocket_admitted",
            "active_relays",
            "idle_timeouts",
        ],
    )?;
    tcp["last_admitted_carrier"] = json!("h3");
    tcp["last_failure"] = Value::Null;
    // Every short exchange and the recovery require replies. The bulk
    // direction determines whether the remaining flow has one.
    let replies = tcp["flows_with_reply"]
        .as_u64()
        .context("missing reply count")?;
    ensure!(
        ((expected - 1) as u64..=expected as u64).contains(&replies),
        "incorrect account {id} TCP reply count"
    );
    tcp["relay_ends"] = counts(
        &source["relay_ends"],
        &["graceful"],
        &[
            "reset",
            "idle_timeouts",
            "interrupted",
            "cancelled",
            "failures_after_reply",
        ],
    )?;
    let udp = counts(
        &raw["udp"],
        &[
            "h3_native_admitted",
            "received",
            "queued",
            "target_replies",
            "delivered_to_socket",
        ],
        &[
            "h2_legacy_admitted",
            "h2_reliable_admitted",
            "open_failures",
            "queue_full",
            "oversize",
            "reply_oversize",
            "session_limit",
            "session_closed",
        ],
    )?;
    let traffic = &raw["h3_datagrams"];
    ensure!(
        udp["h3_native_admitted"] == 1
            && udp["received"] == 1
            && udp["queued"] == 1
            && udp["target_replies"] == 1
            && udp["delivered_to_socket"] == 1
            && raw["udp"]["last_session_carrier"] == "h3_native"
            && raw["udp"]["last_failure"].is_null()
            && traffic["finished_traffic"] == true
            && traffic["datagrams_sent"] == 1
            && traffic["datagrams_received"] == 1,
        "incomplete account {id} UDP recovery"
    );
    let pool = counts(
        &raw["h3_pool"],
        &["connections_created", "streams_reused", "idle_replacements"],
        &["single_stream_peers"],
    )?;
    let local = counts(
        &raw["local"],
        &["socks_accepted"],
        &[
            "http_accepted",
            "socks_invalid",
            "http_invalid",
            "handshake_timeouts",
            "capacity",
            "udp_invalid",
            "udp_receive_errors",
            "udp_send_errors",
        ],
    )?;
    // An early finisher may need a new connection after waiting for its
    // peers. A silent checkout followed by a replacement is an extra attempt.
    let created = pool["connections_created"]
        .as_u64()
        .context("missing connection count")?;
    let reused = pool["streams_reused"]
        .as_u64()
        .context("missing reuse count")?;
    let retries = pool["idle_replacements"]
        .as_u64()
        .context("missing replacement count")?;
    let total = expected + 1; // One SOCKS association opens one native UDP stream.
    ensure!(
        (1..=2).contains(&created) && reused == total as u64 - created && retries == 0
            && local["socks_accepted"] == total,
        "account {id} expected {total} streams, created {created}, reused {reused}, replacements {retries}"
    );
    Ok(
        json!({"id":id, "user":user, "tcp":tcp, "udp":udp, "h3_pool":pool,
              "local":local, "socks_failure":null}),
    )
}

fn recovery_data(size: usize, id: usize, tag: u8) -> Vec<u8> {
    let mut data = vec![tag; size];
    data[..8].copy_from_slice(&(id as u64 + 1).to_be_bytes());
    data
}

async fn recover_one(proxy: SocketAddr, id: usize) -> Result<[u64; 2]> {
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let request = recovery_data(4096, id, b'T');
    let response = recovery_data(4096, id, b't');
    let mut buf = vec![0; request.len()];
    let start = Instant::now();
    let (mut app, status) = socks_connect(proxy, listener.local_addr()?).await?;
    ensure!(status == 0, "recovery TCP open rejected");
    let mut target = listener.accept().await?.0;
    app.write_all(&request).await?;
    app.shutdown().await?;
    target.read_exact(&mut buf).await?;
    ensure!(
        buf == request && target.read(&mut [0]).await? == 0,
        "invalid TCP request or EOF"
    );
    target.write_all(&response).await?;
    target.shutdown().await?;
    app.read_exact(&mut buf).await?;
    ensure!(
        buf == response && app.read(&mut [0]).await? == 0,
        "invalid TCP response or EOF"
    );
    let tcp_us = start.elapsed().as_micros() as u64;

    let target = UdpSocket::bind("127.0.0.1:0").await?;
    let address = target.local_addr()?;
    let request = recovery_data(256, id, b'P');
    let response = recovery_data(256, id, b'p');
    let wire = packet(address, &request);
    let start = Instant::now();
    let (mut control, app) = socks_udp(proxy).await?;
    ensure!(app.send(&wire).await? == wire.len(), "short UDP send");
    let (n, peer) = target.recv_from(&mut buf).await?;
    ensure!(buf[..n] == request, "wrong UDP request");
    ensure!(
        target.send_to(&response, peer).await? == response.len(),
        "short UDP reply"
    );
    let n = app.recv(&mut buf).await?;
    ensure!(buf[..n] == packet(address, &response), "wrong UDP reply");
    let udp_us = start.elapsed().as_micros() as u64;

    // Require the association to close before signalling any client.
    control.shutdown().await?;
    ensure!(
        control.read(&mut [0]).await? == 0,
        "unexpected UDP control data"
    );
    for socket in [&target, &app] {
        ensure!(
            matches!(socket.try_recv_from(&mut [0]), Err(e) if e.kind() == std::io::ErrorKind::WouldBlock),
            "unexpected queued UDP data"
        );
    }
    Ok([tcp_us, udp_us])
}

#[cfg(any(target_os = "linux", test))]
fn matches_wait_helper(
    name: std::io::Result<Vec<u8>>,
    still_present: impl FnOnce() -> std::io::Result<bool>,
) -> Result<bool> {
    match name {
        Ok(bytes) => Ok(bytes.as_slice() == b"mv-wait-probe\n"),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            ensure!(!still_present()?, "missing name for a live server task");
            Ok(false)
        }
        Err(_) => bail!("cannot inspect the server wait helper"),
    }
}

#[test]
fn wait_helper_requires_an_exact_name_or_a_confirmed_departure() -> Result<()> {
    use std::io::{Error, ErrorKind};
    let matched = |bytes: &[u8]| matches_wait_helper(Ok(bytes.to_vec()), || unreachable!());
    assert!(matched(b"mv-wait-probe\n")?);
    assert!(!matched(b"mv-wait-probe")?);
    assert!(!matched(b"mv-wait-probe \n")?);
    assert!(!matched(b"mv-wait-probe\n\n")?);
    let missing = || Err(Error::from(ErrorKind::NotFound));
    assert!(!matches_wait_helper(missing(), || Ok(false))?);
    assert!(matches_wait_helper(missing(), || Ok(true)).is_err());
    assert!(matches_wait_helper(missing(), || Err(ErrorKind::PermissionDenied.into())).is_err());
    assert!(matches_wait_helper(Err(ErrorKind::PermissionDenied.into()), || Ok(false)).is_err());
    Ok(())
}

impl Group {
    #[cfg(target_os = "linux")]
    pub(super) fn wait_helpers(&mut self) -> Result<usize> {
        let child = &mut self.server.child;
        ensure!(
            child.try_wait()?.is_none(),
            "server exited before helper check"
        );
        let mut seen = 0;
        for entry in fs::read_dir(format!("/proc/{}/task", child.id()))? {
            let task = entry?.path();
            seen += usize::from(matches_wait_helper(fs::read(task.join("comm")), || {
                task.try_exists()
            })?);
        }
        ensure!(
            child.try_wait()?.is_none(),
            "server exited during helper check"
        );
        Ok(seen)
    }

    pub(super) async fn recover(&mut self) -> Result<Value> {
        let mut times = [[0; 2]; 4];
        for (id, proxy) in self.socks.into_iter().enumerate() {
            times[id] = timeout(Duration::from_secs(8), recover_one(proxy, id))
                .await
                .with_context(|| format!("account {id} recovery timed out"))?
                .with_context(|| format!("account {id} recovery failed"))?;
        }
        soak::wait_for_flows(self.metrics).await?;
        Ok(json!(times))
    }

    pub(super) async fn finish(mut self) -> Result<Value> {
        // One bulk flow, optional serial probes, and one recovery flow.
        let expected = 2 + 16 * usize::from(self.probe);
        let mut clients = Vec::with_capacity(4);
        for (id, client) in self.clients.iter_mut().enumerate() {
            client.stop("-INT").await?;
            let path = self
                .fixture
                .directory
                .path()
                .join(format!("report-{id}.json"));
            let raw = serde_json::from_slice(&fs::read(path)?)
                .map_err(|_| anyhow::anyhow!("invalid client report for role {id}"))?;
            clients.push(client_report(&raw, id, self.users[id], expected)?);
        }
        soak::wait_for_drained(self.metrics, true).await?;
        let raw = soak::metrics(self.metrics).await?;
        self.server.stop("-INT").await?;
        let server = counts(
            &raw,
            &[
                "authenticated_sessions",
                "tcp_flows",
                "h3_to_target",
                "h3_from_target",
                "h3_packet_queue_drops",
                "h3_inbound_datagram_drops",
                "h3_outbound_datagram_drops",
                "h3_finished_lost_packets",
                "h3_finished_stream_retransmitted_bytes",
            ],
            &[
                "flow_limit_rejections",
                "connection_limit_rejections",
                "source_connection_limit_rejections",
                "pre_auth_admission_rejections",
                "auth_rate_limit_rejections",
                "rejected_client_hellos",
                "unauthenticated_rejections",
                "fallback_requests",
                "fallback_overload_rejections",
                "target_connect_failures",
                "target_connect_timeouts",
                "target_resolution_failures",
                "target_resolution_timeouts",
                "active_connections",
                "active_flows",
                "active_pre_auth",
                "active_fallbacks",
            ],
        )?;
        ensure!(
            server["tcp_flows"] == 4 * expected
                && server["authenticated_sessions"] == 4 * (expected + 1)
                && server["h3_to_target"] == 4
                && server["h3_from_target"] == 4
                && raw["h3_finished_datagrams_sent"] == 4
                && raw["h3_finished_datagrams_received"] == 4,
            "unexpected server admissions"
        );
        Ok(json!({"clients":clients, "server":server}))
    }
}
