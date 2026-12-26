//! Stored profile schema, independently retained credential revisions and adapters.
use crate::{
    AuthChannelBindingConfig, AuthV2Config, ClientAdvancedConfig, ClientAuthConfig, ClientConfig,
    ClientCredentialRotationConfig, ClientNextCredentialConfig, ClientServerConfig, LocalConfig,
    LogConfig, Mode, SecretString,
};
use anyhow::{Context, Result};
#[cfg(target_os = "macos")]
use apple_native_keyring_store::keychain::{Cred, MacKeychainDomain};
#[cfg(target_os = "macos")]
use keyring_core::Entry;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::{collections::BTreeMap, path::PathBuf};

#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
pub struct ProfileSecretRef {
    pub service: String,
    pub account: String,
}

impl ProfileSecretRef {
    pub fn new(service: impl Into<String>, account: impl Into<String>) -> Result<Self> {
        let reference = Self {
            service: service.into(),
            account: account.into(),
        };
        reference.validate()?;
        Ok(reference)
    }

    pub fn client_profile(profile_name: &str, slot: &str) -> Result<Self> {
        Self::new(
            "maverick.client-profile",
            format!("profile:{profile_name}:{slot}"),
        )
    }

    pub fn validate(&self) -> Result<()> {
        if self.service.trim().is_empty() {
            anyhow::bail!("profile secret reference service must not be empty");
        }
        if self.account.trim().is_empty() {
            anyhow::bail!("profile secret reference account must not be empty");
        }
        Ok(())
    }
}

pub trait ProfileSecretStore {
    fn put_secret(&mut self, reference: &ProfileSecretRef, secret: &SecretString) -> Result<()>;
    fn get_secret(&self, reference: &ProfileSecretRef) -> Result<SecretString>;
    fn delete_secret(&mut self, reference: &ProfileSecretRef) -> Result<()>;
}

#[derive(Default, Debug)]
pub struct InMemoryProfileSecretStore {
    secrets: BTreeMap<ProfileSecretRef, SecretString>,
}

impl InMemoryProfileSecretStore {
    pub fn new() -> Self {
        Self::default()
    }
}

impl ProfileSecretStore for InMemoryProfileSecretStore {
    fn put_secret(&mut self, reference: &ProfileSecretRef, secret: &SecretString) -> Result<()> {
        reference.validate()?;
        self.secrets.insert(reference.clone(), secret.clone());
        Ok(())
    }

    fn get_secret(&self, reference: &ProfileSecretRef) -> Result<SecretString> {
        self.secrets
            .get(reference)
            .cloned()
            .context("missing profile secret")
    }

    fn delete_secret(&mut self, reference: &ProfileSecretRef) -> Result<()> {
        self.secrets.remove(reference);
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct NativeProfileSecretStore;

impl NativeProfileSecretStore {
    pub fn new() -> Self {
        Self
    }

    #[cfg(target_os = "macos")]
    fn entry(reference: &ProfileSecretRef) -> Result<Entry> {
        reference.validate()?;
        Cred::build(
            MacKeychainDomain::User,
            &reference.service,
            &reference.account,
        )
        .context("open native profile secret store entry")
    }

    #[cfg(not(target_os = "macos"))]
    fn unsupported(reference: &ProfileSecretRef) -> Result<()> {
        reference.validate()?;
        anyhow::bail!("native profile secret store is currently macOS-only")
    }
}

impl ProfileSecretStore for NativeProfileSecretStore {
    fn put_secret(&mut self, reference: &ProfileSecretRef, secret: &SecretString) -> Result<()> {
        #[cfg(target_os = "macos")]
        {
            Self::entry(reference)?
                .set_password(secret.expose_secret())
                .context("write native profile secret")
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = secret;
            Self::unsupported(reference)
        }
    }

    fn get_secret(&self, reference: &ProfileSecretRef) -> Result<SecretString> {
        #[cfg(target_os = "macos")]
        {
            let secret = Self::entry(reference)?
                .get_password()
                .context("read native profile secret")?;
            SecretString::new(secret).map_err(anyhow::Error::from)
        }
        #[cfg(not(target_os = "macos"))]
        {
            Self::unsupported(reference)?;
            unreachable!("unsupported native store returns before reading secret")
        }
    }

    fn delete_secret(&mut self, reference: &ProfileSecretRef) -> Result<()> {
        #[cfg(target_os = "macos")]
        {
            Self::entry(reference)?
                .delete_credential()
                .context("delete native profile secret")
        }
        #[cfg(not(target_os = "macos"))]
        {
            Self::unsupported(reference)
        }
    }
}

pub const STORED_CLIENT_PROFILE_SCHEMA_VERSION: u16 = 1;
const INVALID_STORED_CLIENT_PROFILE_METADATA: &str = "invalid stored client profile metadata";

/// Compatibility state for stored client-profile metadata.
///
/// Checking this state never reads from or writes to a [`ProfileSecretStore`].
#[non_exhaustive]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StoredClientProfileCompatibility {
    /// The current stored schema's migration-required security fields are present
    /// and internally compatible.
    Current,
    /// A legacy flat profile needs a caller-selected channel-binding policy.
    LegacyNeedsExplicitChannelBindingMigration,
    /// A nonzero stored schema using the currently understood payload shape is
    /// not supported by this SDK.
    ///
    /// A future payload containing fields this SDK does not understand may be
    /// rejected during deserialization before this status can be reported.
    UnsupportedSchema { schema_version: u16 },
    /// The profile shape and its declared stored schema are inconsistent.
    Malformed,
}

/// Typed, privacy-safe reasons why an explicit legacy migration was rejected.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StoredClientProfileMigrationError {
    /// The profile is already current and must not be migrated again.
    AlreadyCurrent,
    /// The profile schema is not supported for legacy migration.
    UnsupportedSchema { schema_version: u16 },
    /// The profile is not a valid legacy or current stored-profile shape.
    MalformedProfile,
    /// `require = true` cannot be combined with `enabled = false`.
    InvalidChannelBinding,
    /// Required channel binding is incompatible with the stored transport metadata.
    RequiredChannelBindingUnsupportedByStoredTransport,
}

impl std::fmt::Display for StoredClientProfileMigrationError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::AlreadyCurrent => formatter.write_str("stored client profile is already current"),
            Self::UnsupportedSchema { schema_version } => write!(
                formatter,
                "stored client profile schema {schema_version} is unsupported for migration"
            ),
            Self::MalformedProfile => {
                formatter.write_str("stored client profile metadata is malformed")
            }
            Self::InvalidChannelBinding => formatter
                .write_str("channel binding cannot be required when channel binding is disabled"),
            Self::RequiredChannelBindingUnsupportedByStoredTransport => formatter.write_str(
                "required channel binding is unsupported by the stored transport metadata",
            ),
        }
    }
}

impl std::error::Error for StoredClientProfileMigrationError {}

#[derive(Clone, Debug)]
pub struct StoredClientProfile {
    pub stored_profile_schema_version: u16,
    pub profile_name: String,
    pub version: u16,
    pub mode: Mode,
    pub local: LocalConfig,
    pub server: StoredClientServerProfile,
    pub auth: StoredClientAuthProfile,
    pub log: LogConfig,
    pub advanced: ClientAdvancedConfig,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct StoredClientProfileEnvelope {
    stored_profile_schema_version: u16,
    #[serde(deserialize_with = "deserialize_strict_stored_client_profile_payload")]
    profile: StoredClientProfilePayload,
}

#[derive(Serialize)]
struct StoredClientProfilePayload {
    profile_name: String,
    version: u16,
    mode: Mode,
    local: LocalConfig,
    server: StoredClientServerProfile,
    auth: StoredClientAuthProfile,
    log: LogConfig,
    advanced: ClientAdvancedConfig,
}

#[derive(Deserialize)]
struct StoredClientProfilePayloadWire {
    profile_name: String,
    version: u16,
    mode: Mode,
    local: LocalConfig,
    server: StoredClientServerProfile,
    auth: StoredClientAuthProfile,
    log: LogConfig,
    advanced: ClientAdvancedConfig,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum StoredClientProfileRepresentation {
    Envelope(StoredClientProfileEnvelope),
    Legacy(
        #[serde(deserialize_with = "deserialize_strict_stored_client_profile_payload")]
        StoredClientProfilePayload,
    ),
}

impl Serialize for StoredClientProfile {
    fn serialize<S>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        if self.stored_profile_schema_version != STORED_CLIENT_PROFILE_SCHEMA_VERSION {
            return Err(serde::ser::Error::custom(
                "only the current stored client profile schema can be serialized",
            ));
        }
        if self.auth.channel_binding.is_none() {
            return Err(serde::ser::Error::custom(
                "current stored client profile schema requires auth.channel_binding data",
            ));
        }
        if self.compatibility_status() != StoredClientProfileCompatibility::Current {
            return Err(serde::ser::Error::custom(
                INVALID_STORED_CLIENT_PROFILE_METADATA,
            ));
        }

        StoredClientProfileEnvelope {
            stored_profile_schema_version: self.stored_profile_schema_version,
            profile: StoredClientProfilePayload::from(self),
        }
        .serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for StoredClientProfile {
    fn deserialize<D>(deserializer: D) -> std::result::Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let representation =
            StoredClientProfileRepresentation::deserialize(deserializer).map_err(|_| {
                <D::Error as serde::de::Error>::custom(INVALID_STORED_CLIENT_PROFILE_METADATA)
            })?;
        let (stored_profile_schema_version, profile) = match representation {
            StoredClientProfileRepresentation::Envelope(envelope) => {
                if envelope.stored_profile_schema_version == 0 {
                    return Err(serde::de::Error::custom(
                        "stored client profile envelope cannot use legacy schema version 0",
                    ));
                }
                (envelope.stored_profile_schema_version, envelope.profile)
            }
            StoredClientProfileRepresentation::Legacy(profile) => (0, profile),
        };
        Ok(profile.into_stored_profile(stored_profile_schema_version))
    }
}

fn deserialize_strict_stored_client_profile_payload<'de, D>(
    deserializer: D,
) -> std::result::Result<StoredClientProfilePayload, D::Error>
where
    D: Deserializer<'de>,
{
    let mut found_unknown_key = false;
    let payload: StoredClientProfilePayloadWire = serde_ignored::deserialize(deserializer, |_| {
        found_unknown_key = true
    })
    .map_err(|_| <D::Error as serde::de::Error>::custom(INVALID_STORED_CLIENT_PROFILE_METADATA))?;
    if found_unknown_key {
        return Err(<D::Error as serde::de::Error>::custom(
            INVALID_STORED_CLIENT_PROFILE_METADATA,
        ));
    }
    Ok(payload.into())
}

impl From<StoredClientProfilePayloadWire> for StoredClientProfilePayload {
    fn from(payload: StoredClientProfilePayloadWire) -> Self {
        Self {
            profile_name: payload.profile_name,
            version: payload.version,
            mode: payload.mode,
            local: payload.local,
            server: payload.server,
            auth: payload.auth,
            log: payload.log,
            advanced: payload.advanced,
        }
    }
}

impl From<&StoredClientProfile> for StoredClientProfilePayload {
    fn from(profile: &StoredClientProfile) -> Self {
        Self {
            profile_name: profile.profile_name.clone(),
            version: profile.version,
            mode: profile.mode,
            local: profile.local.clone(),
            server: profile.server.clone(),
            auth: profile.auth.clone(),
            log: profile.log.clone(),
            advanced: profile.advanced.clone(),
        }
    }
}

impl StoredClientProfilePayload {
    fn into_stored_profile(self, stored_profile_schema_version: u16) -> StoredClientProfile {
        StoredClientProfile {
            stored_profile_schema_version,
            profile_name: self.profile_name,
            version: self.version,
            mode: self.mode,
            local: self.local,
            server: self.server,
            auth: self.auth,
            log: self.log,
            advanced: self.advanced,
        }
    }
}

impl StoredClientProfile {
    /// Reports this profile's stored-schema and migration compatibility.
    ///
    /// This method examines stored metadata only. It never accesses a secret
    /// store and never changes the profile. A [`StoredClientProfileCompatibility::Current`]
    /// result does not prove that the complete client configuration or referenced
    /// secrets are valid, or that a runtime connection will succeed. An
    /// [`StoredClientProfileCompatibility::UnsupportedSchema`] result is available
    /// only when the stored payload otherwise uses the fields understood by this
    /// SDK; future-only fields can be rejected during deserialization first.
    #[must_use]
    pub fn compatibility_status(&self) -> StoredClientProfileCompatibility {
        match self.stored_profile_schema_version {
            0 if self.auth.channel_binding.is_none() => {
                StoredClientProfileCompatibility::LegacyNeedsExplicitChannelBindingMigration
            }
            0 => StoredClientProfileCompatibility::Malformed,
            STORED_CLIENT_PROFILE_SCHEMA_VERSION => match self.auth.channel_binding {
                Some(binding)
                    if (!binding.require || binding.enabled)
                        && !self
                            .required_channel_binding_unsupported_by_stored_transport(binding) =>
                {
                    StoredClientProfileCompatibility::Current
                }
                _ => StoredClientProfileCompatibility::Malformed,
            },
            schema_version => {
                StoredClientProfileCompatibility::UnsupportedSchema { schema_version }
            }
        }
    }

    /// Explicitly migrates a legacy flat profile represented by the published
    /// Beta.1 stored-profile schema to the current stored schema.
    ///
    /// The legacy channel-binding value cannot be inferred. Callers must:
    ///
    /// 1. Deserialize the stored profile.
    /// 2. Call [`Self::compatibility_status`].
    /// 3. Ask the user or caller to choose the complete channel-binding policy.
    /// 4. Pass that policy to this method.
    /// 5. Serialize the returned profile, which uses the versioned envelope.
    ///
    /// This method is transactional: it returns a migrated clone on success and
    /// leaves the input profile unchanged on failure. It never accesses a
    /// [`ProfileSecretStore`] and never supplies default security values. Every
    /// field represented by the current [`StoredClientProfile`] schema is
    /// preserved unchanged except for the caller-supplied channel binding and
    /// the stored schema version.
    pub fn migrate_legacy_with_channel_binding(
        &self,
        channel_binding: AuthChannelBindingConfig,
    ) -> std::result::Result<Self, StoredClientProfileMigrationError> {
        match self.compatibility_status() {
            StoredClientProfileCompatibility::LegacyNeedsExplicitChannelBindingMigration => {}
            StoredClientProfileCompatibility::Current => {
                return Err(StoredClientProfileMigrationError::AlreadyCurrent);
            }
            StoredClientProfileCompatibility::UnsupportedSchema { schema_version } => {
                return Err(StoredClientProfileMigrationError::UnsupportedSchema {
                    schema_version,
                });
            }
            StoredClientProfileCompatibility::Malformed => {
                return Err(StoredClientProfileMigrationError::MalformedProfile);
            }
        }

        if channel_binding.require && !channel_binding.enabled {
            return Err(StoredClientProfileMigrationError::InvalidChannelBinding);
        }
        if self.required_channel_binding_unsupported_by_stored_transport(channel_binding) {
            return Err(
                StoredClientProfileMigrationError::RequiredChannelBindingUnsupportedByStoredTransport,
            );
        }

        let mut migrated = self.clone();
        migrated.auth.channel_binding = Some(channel_binding);
        migrated.stored_profile_schema_version = STORED_CLIENT_PROFILE_SCHEMA_VERSION;
        Ok(migrated)
    }

    /// Stage an independent revision, even when the display name is unchanged.
    /// Keep the old metadata and referenced materials until the replacement
    /// has been saved privately, read back and selected by the application.
    /// Record each intended write in the host store. A failed scheduled write
    /// can leave the active entry in that store without returning metadata.
    /// Check all retained revisions before explicitly removing an unused entry.
    /// Resolve entries from the returned metadata. Deriving a key from a
    /// display name only addresses legacy profiles.
    pub fn store_from_config(
        profile_name: impl Into<String>,
        config: &ClientConfig,
        store: &mut impl ProfileSecretStore,
    ) -> Result<Self> {
        use rand::TryRng;
        config.validate()?;
        let profile_name = profile_name.into();
        anyhow::ensure!(
            !profile_name.trim().is_empty(),
            "a profile name is required"
        );
        let mut id = [0; 16];
        rand::rngs::SysRng
            .try_fill_bytes(&mut id)
            .context("allocate a profile revision")?;
        let revision = u128::from_be_bytes(id);
        let reference = |slot: &str| {
            ProfileSecretRef::client_profile(&profile_name, &format!("{slot}-{revision:032x}"))
        };
        let active_secret_ref = reference("active")?;
        store.put_secret(&active_secret_ref, &config.server.secret)?;

        let rotation = StoredClientCredentialRotationProfile::store_from_config(
            reference,
            &config.auth.rotation,
            store,
        )?;

        Ok(Self {
            stored_profile_schema_version: STORED_CLIENT_PROFILE_SCHEMA_VERSION,
            profile_name,
            version: config.version,
            mode: config.mode,
            local: config.local.clone(),
            server: StoredClientServerProfile {
                address: config.server.address.clone(),
                server_name: config.server.server_name.clone(),
                tunnel_path: config.server.tunnel_path.clone(),
                credential_id: config.server.credential_id.clone(),
                secret_ref: active_secret_ref,
                ca_cert: config.server.ca_cert.clone(),
                cert_pin: config.server.cert_pin.clone(),
            },
            auth: StoredClientAuthProfile {
                channel_binding: Some(config.auth.channel_binding),
                v2: config.auth.v2.clone(),
                rotation,
            },
            log: config.log.clone(),
            advanced: config.advanced.clone(),
        })
    }

    /// Restores the active credential and any scheduled credential together.
    /// If either read fails, retain the metadata and the previous selection.
    pub fn to_client_config(&self, store: &impl ProfileSecretStore) -> Result<ClientConfig> {
        if self.version == 1 && self.advanced.experimental_h3 {
            return Err(anyhow::Error::new(maverick_core::Error::Config(
                "advanced.experimental_h3=true is retired for config version 1".into(),
            )));
        }
        let channel_binding = match self.compatibility_status() {
            StoredClientProfileCompatibility::LegacyNeedsExplicitChannelBindingMigration => {
                anyhow::bail!(
                    "stored client profile uses the legacy schema and requires explicit \
                 channel-binding migration before materialization"
                )
            }
            StoredClientProfileCompatibility::Current => self
                .auth
                .channel_binding
                .expect("current compatibility requires channel-binding metadata"),
            StoredClientProfileCompatibility::UnsupportedSchema { schema_version } => {
                anyhow::bail!(
                "unsupported stored client profile schema version {schema_version}; supported version is \
                 {STORED_CLIENT_PROFILE_SCHEMA_VERSION}"
                )
            }
            StoredClientProfileCompatibility::Malformed => match self.auth.channel_binding {
                None if self.stored_profile_schema_version
                    == STORED_CLIENT_PROFILE_SCHEMA_VERSION =>
                {
                    anyhow::bail!(
                    "stored client profile schema {} is missing required auth.channel_binding data",
                    STORED_CLIENT_PROFILE_SCHEMA_VERSION
                    )
                }
                Some(binding) if binding.require && !binding.enabled => anyhow::bail!(
                    "stored client profile contains invalid auth.channel_binding data: \
                     channel binding cannot be required when channel binding is disabled"
                ),
                Some(binding)
                    if self.required_channel_binding_unsupported_by_stored_transport(binding) =>
                {
                    anyhow::bail!(
                        "stored client profile contains required channel binding that is \
                         unsupported by the stored transport metadata"
                    )
                }
                _ => anyhow::bail!("stored client profile metadata is malformed"),
            },
        };

        let secret = store.get_secret(&self.server.secret_ref)?;
        let rotation = self.auth.rotation.to_config(store)?;
        let config = ClientConfig {
            version: self.version,
            mode: self.mode,
            local: self.local.clone(),
            server: ClientServerConfig {
                address: self.server.address.clone(),
                server_name: self.server.server_name.clone(),
                tunnel_path: self.server.tunnel_path.clone(),
                credential_id: self.server.credential_id.clone(),
                secret,
                ca_cert: self.server.ca_cert.clone(),
                cert_pin: self.server.cert_pin.clone(),
            },
            auth: ClientAuthConfig {
                channel_binding,
                v2: self.auth.v2.clone(),
                rotation,
            },
            log: self.log.clone(),
            advanced: self.advanced.clone(),
        };
        config.validate().map_err(anyhow::Error::from)?;
        Ok(config)
    }

    fn required_channel_binding_unsupported_by_stored_transport(
        &self,
        channel_binding: AuthChannelBindingConfig,
    ) -> bool {
        channel_binding.require
            && ((self.advanced.tls_terminating_fronting_enabled()
                && self.advanced.end_to_end.is_none())
                || self.advanced.experimental_h3)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct StoredClientServerProfile {
    pub address: String,
    pub server_name: String,
    pub tunnel_path: String,
    pub credential_id: String,
    pub secret_ref: ProfileSecretRef,
    pub ca_cert: Option<PathBuf>,
    pub cert_pin: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct StoredClientAuthProfile {
    #[serde(
        default,
        deserialize_with = "deserialize_optional_stored_channel_binding"
    )]
    pub channel_binding: Option<AuthChannelBindingConfig>,
    pub v2: AuthV2Config,
    pub rotation: StoredClientCredentialRotationProfile,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StrictStoredChannelBindingConfig {
    enabled: bool,
    require: bool,
}

fn deserialize_optional_stored_channel_binding<'de, D>(
    deserializer: D,
) -> std::result::Result<Option<AuthChannelBindingConfig>, D::Error>
where
    D: Deserializer<'de>,
{
    Option::<StrictStoredChannelBindingConfig>::deserialize(deserializer).map(|binding| {
        binding.map(|binding| AuthChannelBindingConfig {
            enabled: binding.enabled,
            require: binding.require,
        })
    })
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct StoredClientCredentialRotationProfile {
    pub active_epoch: Option<String>,
    pub next_credential_id: Option<String>,
    pub auto_switch: bool,
    pub next: Option<StoredClientNextCredentialProfile>,
}

impl StoredClientCredentialRotationProfile {
    fn store_from_config(
        reference: impl Fn(&str) -> Result<ProfileSecretRef>,
        rotation: &ClientCredentialRotationConfig,
        store: &mut impl ProfileSecretStore,
    ) -> Result<Self> {
        let next = if let Some(next) = &rotation.next {
            let secret_ref = reference("next")?;
            store.put_secret(&secret_ref, &next.secret)?;
            Some(StoredClientNextCredentialProfile {
                id: next.id.clone(),
                secret_ref,
                not_before: next.not_before.clone(),
            })
        } else {
            None
        };

        Ok(Self {
            active_epoch: rotation.active_epoch.clone(),
            next_credential_id: rotation.next_credential_id.clone(),
            auto_switch: rotation.auto_switch,
            next,
        })
    }

    fn to_config(&self, store: &impl ProfileSecretStore) -> Result<ClientCredentialRotationConfig> {
        let next = self
            .next
            .as_ref()
            .map(|next| -> Result<ClientNextCredentialConfig> {
                Ok(ClientNextCredentialConfig {
                    id: next.id.clone(),
                    secret: store.get_secret(&next.secret_ref)?,
                    not_before: next.not_before.clone(),
                })
            })
            .transpose()?;

        Ok(ClientCredentialRotationConfig {
            active_epoch: self.active_epoch.clone(),
            next_credential_id: self.next_credential_id.clone(),
            auto_switch: self.auto_switch,
            next,
        })
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct StoredClientNextCredentialProfile {
    pub id: String,
    pub secret_ref: ProfileSecretRef,
    pub not_before: String,
}

#[cfg(test)]
mod tests;
