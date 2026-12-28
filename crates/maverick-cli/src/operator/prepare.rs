use super::*;
use crate::gen_config;
use maverick_core::{
    config::{ClientServerConfig, HttpConnectConfig, UdpPolicy},
    SecretString,
};
use std::net::SocketAddr;

const STARTER_PATH: &str = "/assets/upload";

#[derive(Debug, clap::Args)]
pub(crate) struct Prepare {
    /// Address and port reachable by the client. No resolution is performed.
    #[arg(long, value_name = "HOST:PORT")]
    address: String,
    /// Expected certificate name.
    #[arg(long)]
    name: String,
    /// Explicit server bind address. This command never opens a listener.
    #[arg(long, value_name = "IP:PORT")]
    listen: SocketAddr,
    /// Offered public PEM chain. Pin the first certificate in the handoff.
    #[arg(long)]
    cert: PathBuf,
    /// Service's private key file. Referenced only, never copied.
    #[arg(long)]
    key: PathBuf,
    /// Optional certificate-only public roots for private issuers.
    #[arg(long)]
    ca_cert: Option<PathBuf>,
    /// Existing static content with a readable index.html.
    #[arg(long)]
    public_dir: PathBuf,
    #[arg(long, value_parser=["h2","h3","auto"],default_value="auto")]
    transport: String,
    /// H3 defaults to native_required. H2 and auto default to allow_reliable.
    #[arg(long,value_parser=["native_required","allow_reliable"])]
    udp_policy: Option<String>,
    /// Use zero for an OS-assigned SOCKS5 port on each start.
    #[arg(long, default_value = "0")]
    socks_port: u16,
    /// Enable a loopback HTTP CONNECT listener. Zero requests a fresh port per start.
    #[arg(long, value_name = "PORT")]
    http_port: Option<u16>,
    #[arg(long, value_name = "NEW_DIRECTORY")]
    output: PathBuf,
}

impl Prepare {
    pub(crate) fn run(self) -> Result<()> {
        ensure!(
            self.listen.port() != 0,
            "supply a fixed service port for the handoff"
        );
        let h3 = self.transport == "h3";
        let auto = self.transport == "auto";
        ensure!(
            !(h3 || auto) || cfg!(feature = "experimental-h3"),
            "use --transport h2 in an H2-only build"
        );
        let mut client = gen_config::starter(ClientServerConfig {
            address: self.address,
            server_name: self.name,
            tunnel_path: STARTER_PATH.into(),
            credential_id: format!("u_{}", crate::random_id()),
            secret: SecretString::generate(),
            ca_cert: self.ca_cert,
            cert_pin: Some(leaf_pin(&self.cert)?),
        })?;
        client.advanced.auto_h3 = auto;
        client.advanced.quiche_h3 = h3;
        client.advanced.udp_policy = Some(match self.udp_policy.as_deref() {
            Some("native_required") => UdpPolicy::NativeRequired,
            None if h3 => UdpPolicy::NativeRequired,
            _ => UdpPolicy::AllowReliable,
        });
        client.local.socks5.listen.set_port(self.socks_port);
        if let Some(port) = self.http_port {
            client.local.http_connect = Some(HttpConnectConfig {
                enabled: true,
                listen: Some(SocketAddr::from(([127, 0, 0, 1], port))),
            });
        }
        client
            .validate()
            .map_err(|_| anyhow!("check the client address, name and transport policy"))?;
        let starter = gen_config::client_yaml(&client)?;
        let absolute = |path: &Path| -> Result<String> {
            // Keep operators' symlink names stable through later certificate renewal.
            std::path::absolute(path)
                .ok()
                .and_then(|p| p.to_str().map(str::to_owned))
                .context("use UTF-8 paths for server files")
        };
        let yaml = serde_json::to_string_pretty(&json!({
            "version":1,"listen":self.listen,
            "tls":{"cert_path":absolute(&self.cert)?,"key_path":absolute(&self.key)?},
            "maverick":{"tunnel_path":client.server.tunnel_path,"max_concurrent_flows_per_user":128},
            "users":[{"id":client.server.credential_id,"secret":client.server.secret.expose_secret(),"enabled":true}],
            "fallback":{"type":"static","static_dir":absolute(&self.public_dir)?},
            "advanced":{"dual_h2_h3":auto,"quiche_h3":h3,"max_frame_size":65536,"egress":{"allow_loopback":false}}
        }))?;
        let server = ServerConfig::from_yaml_str(&yaml)
            .map_err(|_| anyhow!("prepared server policy rejected"))?;
        let at = OffsetDateTime::now_utc();
        preflight(&server, at)?;
        pair(&server, &client, at)?;
        ensure_outside_public(&server, &self.output)?;
        create_output(&self.output)?;
        handoff(&self.output, &starter, &client)?;
        write(&self.output, "server.yaml", &yaml)?;
        write(
            &self.output,
            "README.txt",
            "Offline preparation only. Keep this directory private.
Keep server.yaml, the original TLS identity and fallback content at the service.
Share only the client subdirectory over a private authenticated channel.
Verify the pinned certificate with the recipient before use. Reissue clients for a new leaf.
Recheck on the server after changing any paths. Retain a working backup for recovery.
No remote connection, DNS resolution, port binding or deployment was attempted.
",
        )?;
        let instructions = if self.http_port.is_some() {
            "HTTP CONNECT enabled. Keep the private YAML. A portable v2 link cannot preserve this listener."
        } else if self.socks_port == 1080 {
            "A portable v2 link can also use this starter port. Send its matching credential separately."
        } else {
            "Keep the private YAML for the configured port. Only if SOCKS5 port 1080 is acceptable, export with --portable --use-starter-port."
        };
        crate::report_handoff(
            std::io::stdout().lock(),
            format_args!("Prepared a pinned direct pair offline. Deliver only the private client directory. Reissue for a new leaf. Live connection unverified.\n{instructions}"),
        )
    }
}

#[derive(Debug, clap::Args)]
pub(crate) struct PrepareUser {
    /// Working server YAML. Run from the service working directory.
    #[arg(long)]
    server: PathBuf,
    /// Active pinned direct starter. Copy this account's limits and connection policy.
    #[arg(long)]
    client: PathBuf,
    /// New private directory for server.yaml and the new user's client directory.
    #[arg(long, value_name = "NEW_DIRECTORY")]
    output: PathBuf,
}

impl PrepareUser {
    pub(crate) fn run(self) -> Result<()> {
        use maverick_core::config::{
            select_client_credential, ClientCredentialSelection, UserConfig,
        };

        let (yaml, mut server) = read_server(&self.server)?;
        let (_, mut client) = read_client(&self.client)?;
        let now = OffsetDateTime::now_utc();
        ensure_outside_public(&server, &self.output)?;
        ensure!(
            client.server.cert_pin.is_some()
                && client.server.tunnel_path == STARTER_PATH
                && client.advanced.end_to_end.is_none()
                && !client.advanced.stealth.cdn_fronting.enabled
                && !client.advanced.allow_non_loopback_listeners,
            "use a pinned direct prepare-pair client or follow the manual steps in docs/OPERATOR.md"
        );
        let current = select_client_credential(&client.server, &client.auth.rotation, now)
            .map_err(|_| anyhow!("cannot select the active credential"))?;
        ensure!(
            current.selection == ClientCredentialSelection::Active,
            "supply a current client outside a credential switch"
        );
        let source = server
            .users
            .iter()
            .find(|user| user.enabled && user.id == current.id && &user.secret == current.secret)
            .context("supply the current client of an enabled account")?;
        let user = UserConfig {
            id: format!("u_{}", crate::random_id()),
            secret: SecretString::generate(),
            enabled: true,
            max_concurrent_flows: source.max_concurrent_flows,
            rate_limit: source.rate_limit.clone(),
            name: None,
            rotation: None,
        };
        let rotation = &client.auth.rotation;
        ensure!(
            !server
                .users
                .iter()
                .flat_map(credential_ids)
                .any(|id| id == user.id)
                && retained_slots(&server, &user.secret).is_empty()
                && rotation.next_credential_id.as_ref() != Some(&user.id)
                && rotation
                    .next
                    .as_ref()
                    .is_none_or(|next| next.id != user.id && next.secret != user.secret),
            "new access is not independent"
        );

        // Only append to the original document. Compare the rendered result
        // with a separately updated typed configuration before writing.
        let mut document = editable(&yaml)?;
        let mut record = serde_json::to_value(&user)?;
        record["secret"] = json!(user.secret.expose_secret());
        document["users"]
            .as_array_mut()
            .context("expected a users list")?
            .push(record);
        server.users.push(user);
        let candidate = render_server(&document, &server)?;
        preflight(&server, now)?;
        writeln!(
            std::io::stdout(),
            "Checking the existing client against the candidate."
        )?;
        pair(&server, &client, now)?;

        // Rebuild the handoff from typed settings. No source YAML, comments,
        // account name, old secret or scheduled credential are copied.
        let added = server.users.last().context("missing new user")?;
        client.server.credential_id.clone_from(&added.id);
        client.server.secret = added.secret.clone();
        client.auth.rotation = Default::default();
        let local = SocketAddr::from(([127, 0, 0, 1], 0));
        client.local.socks5.listen = local;
        if let Some(http) = client.local.http_connect.as_mut() {
            http.listen = Some(local);
        }
        let starter = gen_config::client_yaml(&client)
            .map_err(|_| anyhow!("custom client policy cannot be preserved. Follow the manual steps in docs/OPERATOR.md"))?;
        writeln!(
            std::io::stdout(),
            "Checking the new client against the candidate."
        )?;
        pair(&server, &client, now)?;

        create_output(&self.output)?;
        handoff(&self.output, &starter, &client)?;
        write(&self.output, "README.txt", "Keep server.yaml and the original server files private. Use the same service working directory.
The last account is new. Review its inherited flow and rate limits before installation.
Deliver only the new client directory over an authenticated private channel.
Check both clients after installation. Never restore revoked credentials.
")?;
        // Never leave an installable grant if the handoff could not be written.
        write(&self.output, "server.yaml", &candidate)?;
        report_user(std::io::stdout().lock())
    }
}

fn report_user(output: impl std::io::Write) -> Result<()> {
    crate::report_handoff(output, "Added one independent account to a private server copy. Existing accounts and policy unchanged. The new account inherits the selected limits. Deliver only the client directory. Nothing deployed.")
}

#[cfg(test)]
mod tests {
    use super::report_user;

    #[test]
    fn a_failed_final_flush_rejects_a_written_handoff() {
        #[derive(Default)]
        struct FlushFails(Vec<u8>);

        impl std::io::Write for FlushFails {
            fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
                self.0.extend_from_slice(data);
                Ok(data.len())
            }

            fn flush(&mut self) -> std::io::Result<()> {
                Err(std::io::ErrorKind::BrokenPipe.into())
            }
        }

        let mut out = FlushFails::default();
        let error = report_user(&mut out).unwrap_err();
        assert!(out.0.ends_with(b"Nothing deployed.\n"));
        assert!(error.to_string().contains("Do not use any files"));
    }

    #[test]
    fn incomplete_user_confirmation_rejects_the_entire_handoff() {
        let mut complete = Vec::new();
        report_user(&mut complete).unwrap();
        assert!(complete.ends_with(b"Nothing deployed.\n"));
        for limit in [0, 17, complete.len() - 1] {
            let mut short = vec![0; limit];
            let error = report_user(short.as_mut_slice()).unwrap_err();
            assert_eq!(short, &complete[..limit]);
            let message = error.to_string();
            assert!(message.contains("Nothing deployed"));
            assert!(message.contains("Do not use any files"));
            assert!(message.contains("new output directory"));
        }
    }
}
