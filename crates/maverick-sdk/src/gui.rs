//! Local GUI lifecycle, separate from observations of remote traffic.
use crate::{
    ClientConfig, ConnectionSnapshot, GuiConnectionState, GuiDiagnosticsSnapshot, GuiErrorClass,
    MaverickClient, StartFailure,
};
use anyhow::Result;
use std::net::SocketAddr;

pub struct GuiClientRuntime {
    profile_name: String,
    config: ClientConfig,
    client: Option<MaverickClient>,
    last_start_failure: Option<StartFailure>,
}

impl GuiClientRuntime {
    pub fn new(profile_name: impl Into<String>, config: ClientConfig) -> Result<Self> {
        config.validate().map_err(anyhow::Error::from)?;
        Ok(Self {
            profile_name: profile_name.into(),
            config,
            client: None,
            last_start_failure: None,
        })
    }

    /// Whether this wrapper holds a started local proxy runtime.
    /// This is local lifecycle state, not a remote reachability or authentication check.
    pub fn is_listening(&self) -> bool {
        self.client.is_some()
    }

    /// Legacy alias for local lifecycle state; it does not verify a remote connection.
    #[deprecated(note = "use is_listening(); this legacy method only reports local proxy startup")]
    pub fn is_connected(&self) -> bool {
        self.is_listening()
    }

    pub fn local_addr(&self) -> Option<SocketAddr> {
        self.client.as_ref().and_then(MaverickClient::local_addr)
    }

    /// Runtime observations are separate from listener lifecycle and configuration.
    pub fn connection_snapshot(&self) -> Option<ConnectionSnapshot> {
        self.client
            .as_ref()
            .and_then(MaverickClient::connection_snapshot)
    }

    pub fn last_start_failure(&self) -> Option<StartFailure> {
        self.last_start_failure
    }

    pub fn diagnostics(&self) -> GuiDiagnosticsSnapshot {
        let connection_state = if self.client.is_some() {
            GuiConnectionState::Listening
        } else if self.last_start_failure.is_some() {
            GuiConnectionState::Error
        } else {
            GuiConnectionState::Disconnected
        };
        let mut snapshot = GuiDiagnosticsSnapshot::from_client_config(
            &self.profile_name,
            &self.config,
            connection_state,
            self.last_start_failure.map(|failure| match failure {
                StartFailure::Unsupported | StartFailure::Config => GuiErrorClass::Config,
                StartFailure::AddressInUse | StartFailure::LocalIo => GuiErrorClass::Network,
                _ => GuiErrorClass::Internal,
            }),
        );
        if let Some(client) = &self.client {
            if let Some(addr) = client.local_addr() {
                snapshot.local_socks5 = addr;
            }
            snapshot.http_connect_listener = client.http_connect_addr();
            snapshot.dns_listener = client.dns_addr();
        }
        snapshot
    }

    /// Starts local listeners. Success does not establish remote TLS, authentication or forwarding.
    /// Remote connections remain lazy and are opened only for actual proxy requests.
    pub async fn connect(&mut self) -> Result<()> {
        if self.client.is_some() {
            return Ok(());
        }
        match MaverickClient::start(self.config.clone()).await {
            Ok(client) => {
                self.client = Some(client);
                self.last_start_failure = None;
                Ok(())
            }
            Err(err) => {
                self.last_start_failure = Some(StartFailure::classify(&err));
                Err(err)
            }
        }
    }

    /// Stops the local runtime and releases its listeners.
    pub async fn disconnect(&mut self) -> Result<()> {
        self.disconnect_with_snapshot().await.map(|_| ())
    }

    /// Disconnect and return the final local counters for this run.
    ///
    /// Returns `Ok(None)` when no client is running. The runtime does not
    /// retain the counters across disconnects. See
    /// [MaverickClient::shutdown_with_snapshot] for delivery limitations.
    pub async fn disconnect_with_snapshot(&mut self) -> Result<Option<ConnectionSnapshot>> {
        let Some(client) = self.client.take() else {
            return Ok(None);
        };
        let snapshot = client.shutdown_with_snapshot().await?;
        self.last_start_failure = None;
        Ok(Some(snapshot))
    }
}
