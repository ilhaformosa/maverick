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
    fixture: Fixture,
    pub(super) socks: [SocketAddr; 4],
    pub(super) metrics: SocketAddr,
    users: [usize; 4],
    expected: Vec<(usize, u64)>,
    events: mpsc::UnboundedReceiver<String>,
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

const PACING: &str = "MAVERICK_ACCOUNT_PACING";

pub(super) async fn start(
    exe: &OsStr,
    shared: bool,
    limits: [usize; 4],
    rates: [u64; 4],
    observe: bool,
) -> Result<Group> {
    ensure!(
        std::env::var_os("TOKIO_WORKER_THREADS").is_none(),
        "use default workers"
    );
    let fixture = Fixture::for_transport(true, 16)?;
    let config = configure_server(&fixture, shared, limits, rates)?;
    let dir = fixture.directory.path();
    let mut expected = Vec::new();
    let mut command = Command::new(exe);
    if observe {
        command.env(PACING, "1");
        for (slot, user) in config.users.iter().enumerate() {
            if let Some(rate) = &user.rate_limit {
                expected.push((slot, rate.bytes_per_second));
            }
        }
    } else {
        command.env_remove(PACING);
    }
    // Collect even on the control arm so unexpected instrumentation cannot pass.
    let (tx, events) = mpsc::unbounded_channel();
    let mut server = Cli::spawn_command(command, dir, "server", "server.yaml", &[], Some(tx))?;
    let address = server.ready(SERVER_READY).await?;
    let metrics = server.ready(METRICS_READY).await?;
    let users = if shared { [0; 4] } else { [0, 1, 2, 3] };
    let mut clients = Vec::with_capacity(4);
    let mut socks = [SocketAddr::from(([127, 0, 0, 1], 0)); 4];
    for (id, user) in users.into_iter().enumerate() {
        configure_client(&fixture, address, &config, id, user)?;
        let mut command = Command::new(exe);
        command.env_remove(PACING);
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
        expected,
        events,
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

fn client_report(raw: &Value, id: usize, user: usize) -> Result<Value> {
    let source = &raw["tcp"];
    soak::check_relay_ends(raw, 1)?;
    ensure!(
        raw["compiled_h3"] == true
            && raw["configured"]["tcp_preference"] == "h3"
            && source["h3_admitted"] == 1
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
        &[],
        &[
            "h3_native_admitted",
            "received",
            "queued",
            "target_replies",
            "delivered_to_socket",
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
        &["connections_created"],
        &["streams_reused", "idle_replacements", "single_stream_peers"],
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
    ensure!(
        pool["connections_created"] == 1 && local["socks_accepted"] == 1,
        "unexpected connection count for role {id}"
    );
    Ok(
        json!({"id":id, "user":user, "tcp":tcp, "udp":udp, "h3_pool":pool,
              "local":local, "socks_failure":null}),
    )
}

type Pace = (usize, u64, u64, Vec<[u64; 7]>);

impl Group {
    pub(super) async fn finish(mut self) -> Result<Value> {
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
            clients.push(client_report(&raw, id, self.users[id])?);
        }
        soak::wait_for_drained(self.metrics, true).await?;
        let raw = soak::metrics(self.metrics).await?;
        self.server.stop("-INT").await?;
        let server = counts(
            &raw,
            &[
                "authenticated_sessions",
                "tcp_flows",
                "h3_packet_queue_drops",
                "h3_inbound_datagram_drops",
                "h3_outbound_datagram_drops",
                "h3_finished_lost_packets",
                "h3_finished_stream_retransmitted_bytes",
            ],
            &[
                "h3_to_target",
                "h3_from_target",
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
            server["tcp_flows"] == 4 && server["authenticated_sessions"] == 4,
            "unexpected server admissions"
        );
        // Process exit can precede the reader's last send. Wait for EOF and
        // keep only typed counters, never an event or a parser diagnostic.
        let mut pace = Vec::with_capacity(self.expected.len());
        while let Some(event) = self.events.recv().await {
            if !event.trim_start().starts_with('[') {
                continue;
            }
            ensure!(pace.len() < self.expected.len(), "unexpected pacing report");
            let row: Pace = serde_json::from_str(&event)
                .map_err(|_| anyhow::anyhow!("invalid pacing report"))?;
            pace.push(row);
        }
        pace.sort_unstable_by_key(|row| row.0);
        ensure!(
            pace.iter().map(|row| (row.0, row.1)).eq(self.expected),
            "missing or inconsistent account pacing reports"
        );
        Ok(json!({"clients":clients, "server":server, "pace":pace}))
    }
}
