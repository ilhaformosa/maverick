//! Four local clients with either one shared account or independent quotas.
use super::*;
use maverick_core::{ClientConfig, ServerConfig};
use serde_json::{json, Value};
use std::{ffi::OsStr, fs};

// Cli reaps its owned process and reader on drop. Keep the directory alive
// through that cleanup, including when a measurement returns early.
pub(super) struct Group {
    pub(super) clients: Vec<Cli>,
    pub(super) server: Cli,
    pub(super) fixture: Fixture,
    pub(super) socks: [SocketAddr; 4],
    pub(super) metrics: SocketAddr,
    users: [usize; 4],
    generations: [usize; 4],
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

async fn launch(
    exe: &OsStr,
    dir: &Path,
    id: usize,
    generation: usize,
) -> Result<(Cli, SocketAddr)> {
    let report = format!("report-{id}-{generation}.json");
    let mut client = Cli::spawn_binary(
        exe,
        dir,
        "client",
        &format!("client-{id}.yaml"),
        &["--report", &report],
        None,
    )?;
    let socks = client.ready(SOCKS_READY).await?;
    client.ready(HTTP_READY).await?;
    Ok((client, socks))
}

pub(super) async fn start(
    exe: &OsStr,
    shared: bool,
    limits: [usize; 4],
    rates: [u64; 4],
) -> Result<Group> {
    ensure!(
        std::env::var_os("TOKIO_WORKER_THREADS").is_none(),
        "use default workers"
    );
    let fixture = Fixture::for_transport(true, 16)?;
    let config = configure_server(&fixture, shared, limits, rates)?;
    let dir = fixture.directory.path();
    let mut server = Cli::spawn_binary(exe, dir, "server", "server.yaml", &[], None)?;
    let address = server.ready(SERVER_READY).await?;
    let metrics = server.ready(METRICS_READY).await?;
    let users = if shared { [0; 4] } else { [0, 1, 2, 3] };
    let mut clients = Vec::with_capacity(4);
    let mut socks = [SocketAddr::from(([127, 0, 0, 1], 0)); 4];
    for (id, user) in users.into_iter().enumerate() {
        configure_client(&fixture, address, &config, id, user)?;
        let (client, proxy) = launch(exe, dir, id, 0).await?;
        clients.push(client);
        socks[id] = proxy;
    }
    Ok(Group {
        clients,
        server,
        fixture,
        socks,
        metrics,
        users,
        generations: [0; 4],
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

fn client_report(raw: &Value, id: usize, user: usize, stopping_live: bool) -> Result<Value> {
    ensure!(
        raw["compiled_h3"] == true && raw["configured"]["tcp_preference"] == "h3",
        "unexpected client transport for role {id}"
    );
    let source = &raw["tcp"];
    let mut tcp = counts(
        source,
        &[
            "requests",
            "h3_admitted",
            "open_failures",
            "flows_with_reply",
        ],
        &[
            "h2_admitted",
            "websocket_admitted",
            "active_relays",
            "idle_timeouts",
        ],
    )?;
    let admitted = tcp["h3_admitted"].as_u64().unwrap();
    let carrier = &source["last_admitted_carrier"];
    ensure!(
        (admitted == 0 && carrier.is_null()) || (admitted > 0 && carrier == "h3"),
        "unexpected last carrier for role {id}"
    );
    tcp["last_admitted_carrier"] = carrier.clone();
    let socks_failure = &raw["local"]["socks_tcp"]["newest_failure_reason"];
    for failure in [socks_failure, &source["last_failure"]] {
        ensure!(
            failure.is_null() || failure == "remote_capacity",
            "unexpected open failure for role {id}"
        );
    }
    tcp["last_failure"] = source["last_failure"].clone();
    let ends = counts(
        &source["relay_ends"],
        &[
            "graceful",
            "interrupted",
            "cancelled",
            "failures_after_reply",
        ],
        &["reset", "idle_timeouts"],
    )?;
    let stopped = ends["interrupted"].as_u64().unwrap() + ends["cancelled"].as_u64().unwrap();
    ensure!(
        stopped <= u64::from(stopping_live)
            && ends["failures_after_reply"].as_u64().unwrap() <= stopped
            && ends["graceful"].as_u64().unwrap() + stopped == admitted
            && tcp["requests"] == admitted + tcp["open_failures"].as_u64().unwrap(),
        "incomplete TCP endings for role {id}"
    );
    tcp["relay_ends"] = ends;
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
    let pool = counts(
        &raw["h3_pool"],
        &[
            "connections_created",
            "streams_reused",
            "idle_replacements",
            "single_stream_peers",
        ],
        &[],
    )?;
    let local = counts(
        &raw["local"],
        &["socks_accepted", "http_accepted"],
        &[
            "socks_invalid",
            "http_invalid",
            "handshake_timeouts",
            "capacity",
            "udp_invalid",
            "udp_receive_errors",
            "udp_send_errors",
        ],
    )?;
    Ok(
        json!({"id":id, "user":user, "tcp":tcp, "udp":udp, "h3_pool":pool,
        "local":local, "socks_failure":socks_failure}),
    )
}

impl Group {
    async fn stop_client(&mut self, id: usize, live: bool) -> Result<Value> {
        self.clients[id].stop("-INT").await?;
        let generation = self.generations[id];
        let path = self
            .fixture
            .directory
            .path()
            .join(format!("report-{id}-{generation}.json"));
        let raw = serde_json::from_slice(&fs::read(path)?)?;
        client_report(&raw, id, self.users[id], live)
    }

    pub(super) async fn stop_restart(&mut self, exe: &OsStr, id: usize) -> Result<Value> {
        ensure!(id < self.clients.len(), "unknown client role");
        let before = self.stop_client(id, true).await?;
        self.generations[id] += 1;
        // Use the identical private file. The other clients can remain busy.
        let (client, proxy) =
            launch(exe, self.fixture.directory.path(), id, self.generations[id]).await?;
        self.clients[id] = client;
        self.socks[id] = proxy;
        Ok(before)
    }

    pub(super) async fn finish(mut self) -> Result<Value> {
        let mut clients = Vec::with_capacity(4);
        for id in 0..4 {
            clients.push(self.stop_client(id, false).await?);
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
                "flow_limit_rejections",
                "h3_packet_queue_drops",
                "h3_inbound_datagram_drops",
                "h3_outbound_datagram_drops",
                "h3_finished_lost_packets",
                "h3_finished_stream_retransmitted_bytes",
            ],
            &[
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
        Ok(json!({"clients":clients, "server":server}))
    }
}
