//! Embedded Maverick runtime API.
//!
//! The supported connector surface starts with [client_config_from_yaml]
//! and [ProxyConnector]. For TCP, inspect [TcpSession::carrier] and hand
//! caller-owned I/O to [TcpSession::relay]. For persistent UDP, set an
//! explicit [UdpPolicy] and use [ProxyConnector::open_udp]. A queued send
//! does not establish delivery. Use [OpenFailure::classify] for session
//! setup errors and [ProxyConnector::connection_snapshot] for observations.
//! [TcpIdleTimeout] identifies local idle expiration during a TCP relay.
//! Finish sessions before [ProxyConnector::close] when stopping an application.
//! Use [ProxyConnector::close_and_wait] before tearing down the runtime
//! when you need to wait for local connection drivers to exit.
//! For local listeners, [MaverickClient::shutdown_with_snapshot] and
//! [GuiClientRuntime::disconnect_with_snapshot] return final local counters.
//! Packet runtime, platform helpers and experimental features have separate
//! support boundaries. Pin the same source revision as the application CLI.

#![forbid(unsafe_code)]

use std::net::SocketAddr;
use std::path::PathBuf;

use anyhow::{Context, Result};
pub use maverick_core::config;
pub use maverick_core::config::{
    AuthChannelBindingConfig, AuthV2Config, ClientAdvancedConfig, ClientAuthConfig, ClientConfig,
    ClientCredentialRotationConfig, ClientNextCredentialConfig, ClientServerConfig,
    EndToEndClientConfig, FallbackConfig, LocalConfig, LogConfig, MaverickServerConfig,
    MetricsConfig, Mode, SecretString, ServerAdvancedConfig, ServerConfig, Socks5Config, TlsConfig,
    UserConfig,
};
pub use maverick_core::{
    GuiConnectionState, GuiDiagnosticsSnapshot, GuiErrorClass, GuiRuntimeReadinessSnapshot,
    GuiTransportStatus, GuiTunControlState, GuiTunSafetySnapshot, TunRuntimeReadinessSnapshot,
};
#[cfg(feature = "tun-runtime")]
pub use maverick_tun::{
    PacketIo, PacketRead, PacketReader, PacketRuntimeConfig, PacketRuntimeSnapshot,
    PacketRuntimeState, PacketWriter, ShutdownReport as TunShutdownReport,
};

pub use maverick_client::connection_manager::H2ConnectionPoolSnapshot;
#[cfg(feature = "experimental-h3")]
pub use maverick_client::connector::NativeUdpSession;
pub use maverick_client::connector::{
    Bytes, ProxyConnector, TargetAddr, TcpSession, UdpCapabilityUnsupported, UdpCarrier,
    UdpPacketPayload, UdpSession,
};
pub use maverick_client::diagnostics::{
    AutomaticTcpPath, ConnectionActivity, ConnectionSnapshot, ListenerTcpSnapshot,
    ListenerTcpState, LocalFailure, LocalSnapshot, ObservationTime, OpenFailure, SocksUdpSnapshot,
    StartFailure, TcpIdleTimeout, TcpRelayEnds,
};
pub use maverick_client::transport::TransportKind;
pub use maverick_core::config::UdpPolicy;

mod platform_helper_ipc;
pub use platform_helper_ipc::{
    PlatformHelperErrorClass, PlatformHelperOperation, PlatformHelperOutcome,
    PlatformHelperRequest, PlatformHelperResponse, PLATFORM_HELPER_IPC_VERSION,
    PLATFORM_HELPER_JOURNAL_FILE, PLATFORM_HELPER_MAX_MESSAGE_BYTES,
};
mod reference_client;
pub use reference_client::{
    PacketRuntimeControl, PlatformHelperTransport, ReferenceClientController,
    ReferenceClientErrorClass, ReferenceClientFuture, ReferenceClientSnapshot,
    ReferenceClientState,
};

pub struct MaverickClient {
    handle: Option<maverick_client::ClientHandle>,
}

impl MaverickClient {
    pub async fn start(config: ClientConfig) -> Result<Self> {
        Ok(Self {
            handle: Some(maverick_client::start_client(config).await?),
        })
    }

    pub fn local_addr(&self) -> Option<std::net::SocketAddr> {
        self.handle.as_ref().map(|handle| handle.local_addr)
    }

    /// Actual optional listener addresses, including ports assigned by the OS.
    pub fn http_connect_addr(&self) -> Option<SocketAddr> {
        self.handle.as_ref()?.http_connect_addr
    }

    pub fn dns_addr(&self) -> Option<SocketAddr> {
        self.handle.as_ref()?.dns_addr
    }

    pub fn connection_snapshot(&self) -> Option<ConnectionSnapshot> {
        self.handle
            .as_ref()
            .map(|handle| handle.connection_snapshot())
    }

    #[cfg(feature = "tun-runtime")]
    pub async fn start_tun_runtime(
        &mut self,
        config: PacketRuntimeConfig,
        io: PacketIo,
    ) -> Result<()> {
        self.handle
            .as_mut()
            .ok_or_else(already_shutdown)?
            .start_tun_runtime(config, io)
            .await
    }

    #[cfg(feature = "tun-runtime")]
    pub fn tun_runtime_snapshot(&self) -> Option<PacketRuntimeSnapshot> {
        self.handle
            .as_ref()
            .and_then(maverick_client::ClientHandle::tun_runtime_snapshot)
    }

    /// Stop the listeners and discard their final counters.
    pub async fn shutdown(self) -> Result<()> {
        self.shutdown_with_snapshot().await.map(|_| ())
    }

    /// Stop the listeners and return their final local observations.
    ///
    /// Stopping can cancel active relays. Finish required transfers and check
    /// receipt in the application first. A successful shutdown does not prove
    /// delivery. A shutdown error returns no partial snapshot.
    pub async fn shutdown_with_snapshot(mut self) -> Result<ConnectionSnapshot> {
        let handle = self.handle.take().ok_or_else(already_shutdown)?;
        handle.shutdown_with_snapshot().await
    }
}

pub struct MaverickServer {
    handle: Option<maverick_server::ServerHandle>,
}

impl MaverickServer {
    pub async fn start(config: ServerConfig) -> Result<Self> {
        Ok(Self {
            handle: Some(maverick_server::start_server(config).await?),
        })
    }

    pub fn local_addr(&self) -> Option<std::net::SocketAddr> {
        self.handle.as_ref().map(|handle| handle.local_addr)
    }

    pub async fn shutdown(mut self) -> Result<()> {
        let handle = self.handle.take().ok_or_else(already_shutdown)?;
        handle.shutdown().await
    }
}

mod gui;
pub use gui::GuiClientRuntime;
mod platform_recovery;
pub use platform_recovery::{
    PlatformRecoveryReason, PlatformRecoverySnapshot, PlatformRecoveryStatus,
};
mod profile;
pub use profile::{
    InMemoryProfileSecretStore, NativeProfileSecretStore, ProfileSecretRef, ProfileSecretStore,
    StoredClientAuthProfile, StoredClientCredentialRotationProfile,
    StoredClientNextCredentialProfile, StoredClientProfile, StoredClientProfileCompatibility,
    StoredClientProfileMigrationError, StoredClientServerProfile,
    STORED_CLIENT_PROFILE_SCHEMA_VERSION,
};

pub fn client_config_from_yaml(input: &str) -> maverick_core::Result<ClientConfig> {
    ClientConfig::from_yaml_str(input)
}

pub fn server_config_from_yaml(input: &str) -> maverick_core::Result<ServerConfig> {
    ServerConfig::from_yaml_str(input)
}

#[derive(Clone, Debug)]
pub struct ClientConfigBuilder {
    mode: Mode,
    socks5_listen: SocketAddr,
    server_address: Option<String>,
    server_name: Option<String>,
    tunnel_path: String,
    credential_id: Option<String>,
    secret: Option<SecretString>,
    cert_pin: Option<String>,
    ca_cert: Option<PathBuf>,
    auth: ClientAuthConfig,
    advanced: ClientAdvancedConfig,
}

impl Default for ClientConfigBuilder {
    fn default() -> Self {
        Self {
            mode: Mode::Auto,
            socks5_listen: "127.0.0.1:1080".parse().expect("valid loopback default"),
            server_address: None,
            server_name: None,
            tunnel_path: "/assets/upload".into(),
            credential_id: None,
            secret: None,
            cert_pin: None,
            ca_cert: None,
            auth: ClientAuthConfig::default(),
            advanced: ClientAdvancedConfig::default(),
        }
    }
}

impl ClientConfigBuilder {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn mode(mut self, mode: Mode) -> Self {
        self.mode = mode;
        self
    }

    pub fn local_socks5(mut self, listen: SocketAddr) -> Self {
        self.socks5_listen = listen;
        self
    }

    pub fn server_address(mut self, address: impl Into<String>) -> Self {
        self.server_address = Some(address.into());
        self
    }

    pub fn server_name(mut self, server_name: impl Into<String>) -> Self {
        self.server_name = Some(server_name.into());
        self
    }

    pub fn tunnel_path(mut self, tunnel_path: impl Into<String>) -> Self {
        self.tunnel_path = tunnel_path.into();
        self
    }

    pub fn credential(mut self, credential_id: impl Into<String>, secret: SecretString) -> Self {
        self.credential_id = Some(credential_id.into());
        self.secret = Some(secret);
        self
    }

    pub fn cert_pin(mut self, cert_pin: impl Into<String>) -> Self {
        self.cert_pin = Some(cert_pin.into());
        self
    }

    /// Retired config-v1 flag: true is rejected. Select quiche_h3 or auto_h3
    /// through advanced() with the SDK experimental-h3 build feature instead.
    pub fn experimental_h3(mut self, enabled: bool) -> Self {
        self.advanced.experimental_h3 = enabled;
        self
    }

    pub fn experimental_tun(mut self, enabled: bool) -> Self {
        self.advanced.experimental_tun = enabled;
        self
    }

    pub fn ca_cert(mut self, path: impl Into<PathBuf>) -> Self {
        self.ca_cert = Some(path.into());
        self
    }

    pub fn auth(mut self, auth: ClientAuthConfig) -> Self {
        self.auth = auth;
        self
    }

    /// Complete runtime options, including origin protection and opt-in H3 selection.
    pub fn advanced(mut self, advanced: ClientAdvancedConfig) -> Self {
        self.advanced = advanced;
        self
    }

    pub fn build(self) -> Result<ClientConfig> {
        let config = ClientConfig {
            version: 1,
            mode: self.mode,
            local: LocalConfig {
                socks5: Socks5Config {
                    listen: self.socks5_listen,
                },
                dns: None,
                http_connect: None,
            },
            server: ClientServerConfig {
                address: self.server_address.context("server address is required")?,
                server_name: self.server_name.context("server name is required")?,
                tunnel_path: self.tunnel_path,
                credential_id: self
                    .credential_id
                    .context("server credential id is required")?,
                secret: self
                    .secret
                    .context("server credential secret is required")?,
                ca_cert: self.ca_cert,
                cert_pin: self.cert_pin,
            },
            auth: self.auth,
            log: LogConfig::default(),
            advanced: self.advanced,
        };
        config.validate().map_err(anyhow::Error::from)?;
        Ok(config)
    }
}

#[derive(Clone, Debug)]
pub struct ServerConfigBuilder {
    listen: SocketAddr,
    cert_path: Option<PathBuf>,
    key_path: Option<PathBuf>,
    tunnel_path: String,
    mode_default: Mode,
    user_id: Option<String>,
    user_name: Option<String>,
    secret: Option<SecretString>,
    static_dir: Option<PathBuf>,
    auth: maverick_core::config::ServerAuthConfig,
    advanced: ServerAdvancedConfig,
}

impl Default for ServerConfigBuilder {
    fn default() -> Self {
        Self {
            listen: "127.0.0.1:0".parse().expect("valid loopback default"),
            cert_path: None,
            key_path: None,
            tunnel_path: "/assets/upload".into(),
            mode_default: Mode::Auto,
            user_id: None,
            user_name: None,
            secret: None,
            static_dir: None,
            auth: Default::default(),
            advanced: ServerAdvancedConfig::default(),
        }
    }
}

impl ServerConfigBuilder {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn listen(mut self, listen: SocketAddr) -> Self {
        self.listen = listen;
        self
    }

    pub fn tls_paths(
        mut self,
        cert_path: impl Into<PathBuf>,
        key_path: impl Into<PathBuf>,
    ) -> Self {
        self.cert_path = Some(cert_path.into());
        self.key_path = Some(key_path.into());
        self
    }

    pub fn tunnel_path(mut self, tunnel_path: impl Into<String>) -> Self {
        self.tunnel_path = tunnel_path.into();
        self
    }

    pub fn mode_default(mut self, mode: Mode) -> Self {
        self.mode_default = mode;
        self
    }

    pub fn user(mut self, user_id: impl Into<String>, secret: SecretString) -> Self {
        self.user_id = Some(user_id.into());
        self.secret = Some(secret);
        self
    }

    pub fn user_name(mut self, name: impl Into<String>) -> Self {
        self.user_name = Some(name.into());
        self
    }

    pub fn static_fallback_dir(mut self, static_dir: impl Into<PathBuf>) -> Self {
        self.static_dir = Some(static_dir.into());
        self
    }

    pub fn auth(mut self, auth: maverick_core::config::ServerAuthConfig) -> Self {
        self.auth = auth;
        self
    }

    pub fn advanced(mut self, advanced: ServerAdvancedConfig) -> Self {
        self.advanced = advanced;
        self
    }

    pub fn build(self) -> Result<ServerConfig> {
        let config = ServerConfig {
            version: 1,
            listen: self.listen,
            tls: TlsConfig {
                cert_path: self.cert_path.context("tls cert path is required")?,
                key_path: self.key_path.context("tls key path is required")?,
            },
            maverick: MaverickServerConfig {
                tunnel_path: self.tunnel_path,
                mode_default: self.mode_default,
                replay_window_secs: 120,
                replay_cache_entries_per_credential: 16_384,
                replay_cache_max_credentials_per_shard: 1_024,
                max_concurrent_flows_per_user: 128,
            },
            users: vec![UserConfig {
                id: self.user_id.context("user id is required")?,
                name: self.user_name,
                secret: self.secret.context("user secret is required")?,
                enabled: true,
                rate_limit: None,
                max_concurrent_flows: None,
                rotation: None,
            }],
            fallback: FallbackConfig::Static {
                static_dir: self
                    .static_dir
                    .context("static fallback directory is required")?,
                index: "index.html".into(),
            },
            auth: self.auth,
            dns: None,
            metrics: None,
            log: LogConfig::default(),
            advanced: self.advanced,
        };
        config.validate().map_err(anyhow::Error::from)?;
        Ok(config)
    }
}

pub fn client_config_builder() -> ClientConfigBuilder {
    ClientConfigBuilder::new()
}

pub fn server_config_builder() -> ServerConfigBuilder {
    ServerConfigBuilder::new()
}

fn already_shutdown() -> anyhow::Error {
    anyhow::anyhow!("runtime already shut down")
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[tokio::test]
    async fn client_runtime_starts_and_stops_loopback_listener() -> Result<()> {
        let runtime = MaverickClient::start(ClientConfig {
            version: 1,
            mode: Mode::Auto,
            local: LocalConfig {
                socks5: Socks5Config {
                    listen: "127.0.0.1:0".parse()?,
                },
                dns: None,
                http_connect: None,
            },
            server: ClientServerConfig {
                address: "127.0.0.1:443".into(),
                server_name: "localhost".into(),
                tunnel_path: "/assets/upload".into(),
                credential_id: "u_sdk".into(),
                secret: SecretString::generate(),
                ca_cert: None,
                cert_pin: None,
            },
            auth: Default::default(),
            log: LogConfig::default(),
            advanced: ClientAdvancedConfig::default(),
        })
        .await?;
        assert!(runtime.local_addr().unwrap().ip().is_loopback());
        runtime.shutdown().await
    }

    #[tokio::test]
    async fn client_runtime_rejects_non_loopback_listener_before_bind() -> Result<()> {
        let err = match MaverickClient::start(ClientConfig {
            version: 1,
            mode: Mode::Auto,
            local: LocalConfig {
                socks5: Socks5Config {
                    listen: "0.0.0.0:0".parse()?,
                },
                dns: None,
                http_connect: None,
            },
            server: ClientServerConfig {
                address: "127.0.0.1:443".into(),
                server_name: "localhost".into(),
                tunnel_path: "/assets/upload".into(),
                credential_id: "u_sdk".into(),
                secret: SecretString::generate(),
                ca_cert: None,
                cert_pin: None,
            },
            auth: Default::default(),
            log: LogConfig::default(),
            advanced: ClientAdvancedConfig::default(),
        })
        .await
        {
            Ok(runtime) => {
                runtime.shutdown().await?;
                panic!("client runtime accepted non-loopback listener");
            }
            Err(err) => err,
        };
        assert!(err.to_string().contains("local.socks5.listen"));
        Ok(())
    }

    #[tokio::test]
    async fn server_runtime_starts_and_stops_loopback_listener() -> Result<()> {
        let tmp = TempDir::new()?;
        let cert_path = tmp.path().join("cert.pem");
        let key_path = tmp.path().join("key.pem");
        let certified = rcgen::generate_simple_self_signed(vec!["localhost".into()])?;
        tokio::fs::write(&cert_path, certified.cert.pem()).await?;
        tokio::fs::write(&key_path, certified.signing_key.serialize_pem()).await?;
        tokio::fs::write(tmp.path().join("index.html"), "<!doctype html>").await?;

        let runtime = MaverickServer::start(ServerConfig {
            version: 1,
            listen: "127.0.0.1:0".parse()?,
            tls: TlsConfig {
                cert_path,
                key_path,
            },
            maverick: MaverickServerConfig {
                tunnel_path: "/assets/upload".into(),
                mode_default: Mode::Auto,
                replay_window_secs: 120,
                replay_cache_entries_per_credential: 16_384,
                replay_cache_max_credentials_per_shard: 1_024,
                max_concurrent_flows_per_user: 128,
            },
            users: vec![UserConfig {
                id: "u_sdk".into(),
                name: None,
                secret: SecretString::generate(),
                enabled: true,
                rate_limit: None,
                max_concurrent_flows: None,
                rotation: None,
            }],
            fallback: FallbackConfig::Static {
                static_dir: tmp.path().to_path_buf(),
                index: "index.html".into(),
            },
            auth: Default::default(),
            dns: None,
            metrics: None,
            log: LogConfig::default(),
            advanced: ServerAdvancedConfig::default(),
        })
        .await?;
        assert!(runtime.local_addr().unwrap().ip().is_loopback());
        runtime.shutdown().await
    }

    #[tokio::test]
    async fn server_runtime_rejects_non_loopback_metrics_before_bind() -> Result<()> {
        let tmp = TempDir::new()?;
        let cert_path = tmp.path().join("cert.pem");
        let key_path = tmp.path().join("key.pem");
        let certified = rcgen::generate_simple_self_signed(vec!["localhost".into()])?;
        tokio::fs::write(&cert_path, certified.cert.pem()).await?;
        tokio::fs::write(&key_path, certified.signing_key.serialize_pem()).await?;
        tokio::fs::write(tmp.path().join("index.html"), "<!doctype html>").await?;

        let err = match MaverickServer::start(ServerConfig {
            version: 1,
            listen: "127.0.0.1:0".parse()?,
            tls: TlsConfig {
                cert_path,
                key_path,
            },
            maverick: MaverickServerConfig {
                tunnel_path: "/assets/upload".into(),
                mode_default: Mode::Auto,
                replay_window_secs: 120,
                replay_cache_entries_per_credential: 16_384,
                replay_cache_max_credentials_per_shard: 1_024,
                max_concurrent_flows_per_user: 128,
            },
            users: vec![UserConfig {
                id: "u_sdk".into(),
                name: None,
                secret: SecretString::generate(),
                enabled: true,
                rate_limit: None,
                max_concurrent_flows: None,
                rotation: None,
            }],
            fallback: FallbackConfig::Static {
                static_dir: tmp.path().to_path_buf(),
                index: "index.html".into(),
            },
            auth: Default::default(),
            dns: None,
            metrics: Some(MetricsConfig {
                enabled: true,
                listen: "0.0.0.0:0".parse()?,
            }),
            log: LogConfig::default(),
            advanced: ServerAdvancedConfig::default(),
        })
        .await
        {
            Ok(runtime) => {
                runtime.shutdown().await?;
                panic!("server runtime accepted non-loopback metrics listener");
            }
            Err(err) => err,
        };
        assert!(err.to_string().contains("metrics.listen"));
        Ok(())
    }

    #[test]
    fn sdk_config_parsing_matches_core_validation() {
        let client = "version: 2\nprofile:\n  endpoints: []\n";
        let server = "version: 2\nservice:\n  listeners: []\n";

        assert_eq!(
            client_config_from_yaml(client).unwrap_err().to_string(),
            "configuration error: unsupported configuration version"
        );
        assert_eq!(
            server_config_from_yaml(server).unwrap_err().to_string(),
            "configuration error: unsupported configuration version"
        );
    }

    #[test]
    fn client_builder_creates_valid_loopback_config() -> Result<()> {
        let secret = SecretString::generate();
        let config = client_config_builder()
            .local_socks5("127.0.0.1:0".parse()?)
            .server_address("127.0.0.1:443")
            .server_name("localhost")
            .credential("u_sdk", secret)
            .experimental_tun(true)
            .build()?;
        assert_eq!(config.server.credential_id, "u_sdk");
        assert_eq!(config.local.socks5.listen.to_string(), "127.0.0.1:0");
        assert!(!config.advanced.experimental_h3);
        assert!(config.advanced.experimental_tun);
        Ok(())
    }

    #[test]
    fn client_builder_preserves_h3_method_but_retires_true_for_v1() -> Result<()> {
        let error = client_config_builder()
            .local_socks5("127.0.0.1:0".parse()?)
            .server_address("127.0.0.1:443")
            .server_name("localhost")
            .credential("u_sdk", SecretString::generate())
            .experimental_h3(true)
            .build()
            .unwrap_err();

        assert_eq!(
            error.to_string(),
            "configuration error: advanced.experimental_h3=true is retired for config version 1"
        );
        Ok(())
    }

    #[test]
    fn client_builder_requires_credentials_without_leaking_secret() {
        let err = client_config_builder()
            .server_address("127.0.0.1:443")
            .server_name("localhost")
            .build()
            .unwrap_err();
        assert!(err.to_string().contains("credential id"));
        assert!(!err.to_string().contains("mv1_"));
    }

    #[tokio::test]
    async fn server_builder_starts_loopback_runtime() -> Result<()> {
        let tmp = TempDir::new()?;
        let cert_path = tmp.path().join("cert.pem");
        let key_path = tmp.path().join("key.pem");
        let certified = rcgen::generate_simple_self_signed(vec!["localhost".into()])?;
        tokio::fs::write(&cert_path, certified.cert.pem()).await?;
        tokio::fs::write(&key_path, certified.signing_key.serialize_pem()).await?;
        tokio::fs::write(tmp.path().join("index.html"), "<!doctype html>").await?;

        let config = server_config_builder()
            .tls_paths(&cert_path, &key_path)
            .static_fallback_dir(tmp.path())
            .user("u_sdk", SecretString::generate())
            .user_name("sdk-test")
            .build()?;
        let runtime = MaverickServer::start(config).await?;
        assert!(runtime.local_addr().unwrap().ip().is_loopback());
        runtime.shutdown().await
    }

    #[tokio::test]
    async fn gui_client_runtime_lifecycle_updates_redacted_diagnostics() -> Result<()> {
        let secret = SecretString::generate();
        let secret_rendered = secret.expose_secret().to_string();
        let peer = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
        let config = client_config_builder()
            .local_socks5("127.0.0.1:0".parse()?)
            .server_address(peer.local_addr()?.to_string())
            .server_name("localhost")
            .credential("u_gui_runtime_secret_2026", secret)
            .build()?;
        let mut runtime = GuiClientRuntime::new("primary", config)?;

        let disconnected = runtime.diagnostics();
        assert_eq!(
            disconnected.connection_state,
            GuiConnectionState::Disconnected
        );
        assert_eq!(
            disconnected.transport_status,
            GuiTransportStatus::Unverified
        );
        assert!(!disconnected.tun_controls_enabled);

        runtime.connect().await?;
        let connected = runtime.diagnostics();
        assert_eq!(connected.connection_state, GuiConnectionState::Listening);
        assert_eq!(connected.transport_status, GuiTransportStatus::Unverified);
        assert!(connected.local_socks5.ip().is_loopback());
        assert_ne!(connected.local_socks5.port(), 0);
        assert!(runtime.is_listening());
        let bound_addr = connected.local_socks5;

        let rendered = format!("{connected:?} {}", serde_json::to_string(&connected)?);
        assert!(!rendered.contains("u_gui_runtime_secret_2026"));
        assert!(!rendered.contains(&secret_rendered));
        assert!(!rendered.contains(&peer.local_addr()?.to_string()));

        runtime.disconnect().await?;
        assert!(!runtime.is_listening());
        assert_eq!(
            runtime.diagnostics().connection_state,
            GuiConnectionState::Disconnected
        );
        let listener = std::net::TcpListener::bind(bound_addr)?;
        drop(listener);
        Ok(())
    }

    #[tokio::test]
    async fn gui_client_runtime_disconnect_is_idempotent() -> Result<()> {
        let peer = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
        let config = client_config_builder()
            .local_socks5("127.0.0.1:0".parse()?)
            .server_address(peer.local_addr()?.to_string())
            .server_name("localhost")
            .credential("u_gui", SecretString::generate())
            .build()?;
        let mut runtime = GuiClientRuntime::new("primary", config)?;
        runtime.disconnect().await?;
        runtime.connect().await?;
        runtime.disconnect().await?;
        runtime.disconnect().await?;
        assert_eq!(
            runtime.diagnostics().connection_state,
            GuiConnectionState::Disconnected
        );
        Ok(())
    }

    #[test]
    fn shutdown_error_is_redacted_and_non_secret() {
        let err = already_shutdown();
        assert!(!err.to_string().contains("mv1_"));
    }
}
