use super::*;
use crate::gen_config;
use maverick_core::{
    config::{ClientServerConfig, HttpConnectConfig, UdpPolicy},
    SecretString,
};
use std::net::SocketAddr;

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
            tunnel_path: "/assets/upload".into(),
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
        println!("Prepared a pinned direct pair offline. Deliver only the private client directory. Reissue for a new leaf. Live connection unverified.");
        if self.http_port.is_some() {
            println!("HTTP CONNECT enabled. Keep the private YAML. A portable v2 link cannot preserve this listener.");
        } else if self.socks_port == 1080 {
            println!("A portable v2 link can also use this starter port. Send its matching credential separately.");
        } else {
            println!("Keep the private YAML for the configured port. Only if SOCKS5 port 1080 is acceptable, export with --portable --use-starter-port.");
        }
        Ok(())
    }
}
