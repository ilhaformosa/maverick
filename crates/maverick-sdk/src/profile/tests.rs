use super::*;
use crate::client_config_builder;

#[allow(dead_code)]
#[derive(Deserialize)]
struct Beta1StoredClientProfileReaderFixture {
    profile_name: String,
    version: u16,
    mode: Mode,
    local: LocalConfig,
    server: StoredClientServerProfile,
    auth: Beta1StoredClientAuthProfileReaderFixture,
    log: LogConfig,
    advanced: ClientAdvancedConfig,
}

#[allow(dead_code)]
#[derive(Deserialize)]
struct Beta1StoredClientAuthProfileReaderFixture {
    v2: AuthV2Config,
    rotation: StoredClientCredentialRotationProfile,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct T003StoredClientProfileEnvelopeReaderFixture {
    stored_profile_schema_version: u16,
    profile: T003StoredClientProfilePayloadReaderFixture,
}

#[derive(Deserialize)]
struct T003StoredClientProfilePayloadReaderFixture {
    profile_name: String,
    version: u16,
    mode: Mode,
    local: LocalConfig,
    server: StoredClientServerProfile,
    auth: StoredClientAuthProfile,
    log: LogConfig,
    advanced: ClientAdvancedConfig,
}

impl T003StoredClientProfilePayloadReaderFixture {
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

struct PanicOnSecretReadStore;

impl ProfileSecretStore for PanicOnSecretReadStore {
    fn put_secret(&mut self, _reference: &ProfileSecretRef, _secret: &SecretString) -> Result<()> {
        panic!("test secret store must not be written")
    }

    fn get_secret(&self, _reference: &ProfileSecretRef) -> Result<SecretString> {
        panic!("profile secret must not be read before stored schema validation")
    }

    fn delete_secret(&mut self, _reference: &ProfileSecretRef) -> Result<()> {
        panic!("test secret store must not be changed")
    }
}

#[derive(Default)]
struct CountingWriter {
    calls: usize,
    bytes: usize,
}

impl std::io::Write for CountingWriter {
    fn write(&mut self, buffer: &[u8]) -> std::io::Result<usize> {
        self.calls += 1;
        self.bytes += buffer.len();
        Ok(buffer.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.calls += 1;
        Ok(())
    }
}

#[derive(Default)]
struct FailingWriter {
    calls: usize,
}

impl std::io::Write for FailingWriter {
    fn write(&mut self, _buffer: &[u8]) -> std::io::Result<usize> {
        self.calls += 1;
        Err(std::io::Error::other("synthetic downstream writer failure"))
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

const BETA1_STORED_CLIENT_PROFILE_FLAT_JSON: &str = r#"
{
  "profile_name": "example-profile",
  "version": 1,
  "mode": "auto",
  "local": {
    "socks5": {
      "listen": "127.0.0.1:1080"
    },
    "dns": {
      "enabled": false,
      "listen": "127.0.0.1:15353"
    },
    "http_connect": {
      "enabled": false,
      "listen": "127.0.0.1:18080"
    }
  },
  "server": {
    "address": "example.invalid:443",
    "server_name": "example.invalid",
    "tunnel_path": "/assets/upload",
    "credential_id": "u_example",
    "secret_ref": {
      "service": "maverick.client-profile",
      "account": "profile:example-profile:active"
    },
    "ca_cert": null,
    "cert_pin": null
  },
  "auth": {
    "v2": {
      "enabled": false,
      "require": false,
      "accepted_epochs": [2026073001]
    },
    "rotation": {
      "active_epoch": "2026073001",
      "next_credential_id": "u_example_next",
      "auto_switch": true,
      "next": {
        "id": "u_example_next",
        "secret_ref": {
          "service": "maverick.client-profile",
          "account": "profile:example-profile:next"
        },
        "not_before": "2026-08-01T00:00:00Z"
      }
    }
  },
  "log": {
    "level": "info",
    "redact": true
  },
  "advanced": {
    "connect_timeout_ms": 10000,
    "idle_timeout_secs": 300,
    "max_concurrent_flows": 256,
    "padding": "auto",
    "udp_idle_timeout_ms": 30000,
    "shaping": {
      "enabled": false,
      "max_padding_bytes_per_frame": 256,
      "max_overhead_ratio": 0.25,
      "max_delay_ms": 20,
      "max_batch_bytes": 65536,
      "cover_traffic": false,
      "cover_traffic_operator_approved": false,
      "cover_traffic_window_ms": 1000
    },
    "stealth": {
      "tls_fingerprint": "rustls_default",
      "active_probe_resistance": true,
      "cdn_fronting": {
        "enabled": false,
        "provider": "cloudflare",
        "carrier": "h2",
        "trusted_tls_terminating_provider": false
      }
    },
    "allow_non_loopback_listeners": false,
    "experimental_h3": false,
    "experimental_cloudflare_ws": false,
    "experimental_ech": false,
    "experimental_tun": false,
    "ech_fallback_policy": "fail_closed",
    "crypto": {
      "offered_suites": ["tls13"],
      "allow_experimental": false,
      "require_experimental": false
    }
  }
}
"#;

fn legacy_stored_client_profile_flat_value() -> Result<serde_json::Value> {
    Ok(serde_json::from_str(BETA1_STORED_CLIENT_PROFILE_FLAT_JSON)?)
}

fn current_stored_client_profile_envelope_value() -> Result<serde_json::Value> {
    Ok(serde_json::from_str(
        &current_stored_client_profile_envelope_json(),
    )?)
}

fn current_stored_client_profile_envelope_json() -> String {
    let profile = BETA1_STORED_CLIENT_PROFILE_FLAT_JSON.replacen(
            "\"auth\": {",
            "\"auth\": {\n    \"channel_binding\": {\n      \"enabled\": true,\n      \"require\": false\n    },",
            1,
        );
    format!("{{\"stored_profile_schema_version\":1,\"profile\":{profile}}}")
}

fn current_stored_client_profile() -> Result<StoredClientProfile> {
    Ok(serde_json::from_str(
        &current_stored_client_profile_envelope_json(),
    )?)
}

fn required_channel_binding_profile() -> Result<StoredClientProfile> {
    let mut profile = current_stored_client_profile()?;
    profile.auth.channel_binding = Some(AuthChannelBindingConfig {
        enabled: true,
        require: true,
    });
    Ok(profile)
}

fn assert_fixed_stored_profile_serialization_error(error: &serde_json::Error) {
    let rendered = error.to_string();
    assert_eq!(rendered, INVALID_STORED_CLIENT_PROFILE_METADATA);
    assert!(std::error::Error::source(error).is_none());
    assert!(rendered.chars().all(|character| !character.is_control()));
    assert!(rendered.len() <= 128);
}

fn assert_contradictory_stored_profile_serialization_rejected(
    case_name: &str,
    profile: &StoredClientProfile,
) {
    assert_eq!(
        profile.compatibility_status(),
        StoredClientProfileCompatibility::Malformed,
        "{case_name} fixture must exercise malformed stored metadata"
    );

    let string_result = serde_json::to_string(profile);
    let value_result = serde_json::to_value(profile);
    let mut writer = CountingWriter::default();
    assert_eq!(writer.calls, 0);
    assert_eq!(writer.bytes, 0);
    let writer_result = serde_json::to_writer(&mut writer, profile);

    assert!(
        string_result.is_err() && value_result.is_err() && writer_result.is_err(),
        "{case_name} serialized before the T005 gate: to_string_ok={}, \
             to_value_ok={}, to_writer_ok={}, writer_calls={}, writer_bytes={}",
        string_result.is_ok(),
        value_result.is_ok(),
        writer_result.is_ok(),
        writer.calls,
        writer.bytes
    );
    assert_eq!(
        writer.calls, 0,
        "{case_name} called the writer before rejecting malformed metadata"
    );
    assert_eq!(
        writer.bytes, 0,
        "{case_name} wrote bytes before rejecting malformed metadata"
    );
    assert_fixed_stored_profile_serialization_error(&string_result.unwrap_err());
    assert_fixed_stored_profile_serialization_error(&value_result.unwrap_err());
    assert_fixed_stored_profile_serialization_error(&writer_result.unwrap_err());
}

fn secret_store_for_stored_profile(
    profile: &StoredClientProfile,
) -> Result<InMemoryProfileSecretStore> {
    let mut store = InMemoryProfileSecretStore::new();
    store.put_secret(&profile.server.secret_ref, &SecretString::generate())?;
    if let Some(next) = &profile.auth.rotation.next {
        store.put_secret(&next.secret_ref, &SecretString::generate())?;
    }
    Ok(store)
}

fn assert_fixed_stored_profile_metadata_error(error: serde_json::Error) {
    let rendered = error.to_string();
    let suffix = rendered
        .strip_prefix(INVALID_STORED_CLIENT_PROFILE_METADATA)
        .unwrap_or_else(|| panic!("unexpected stored-profile error: {rendered}"));
    if !suffix.is_empty() {
        let location = suffix
            .strip_prefix(" at line ")
            .unwrap_or_else(|| panic!("unexpected stored-profile error suffix: {suffix}"));
        let (line, column) = location
            .split_once(" column ")
            .unwrap_or_else(|| panic!("unexpected stored-profile error location: {location}"));
        assert!(line.parse::<usize>().is_ok());
        assert!(column.parse::<usize>().is_ok());
    }
    assert!(rendered.chars().all(|character| !character.is_control()));
    assert!(rendered.len() <= 128);
}

fn assert_stored_profile_value_rejected(value: serde_json::Value) -> Result<()> {
    let json = serde_json::to_string(&value)?;
    let error = serde_json::from_str::<StoredClientProfile>(&json).unwrap_err();
    assert_fixed_stored_profile_metadata_error(error);
    Ok(())
}

#[test]
fn stored_client_profile_keeps_active_and_next_secrets_out_of_metadata() -> Result<()> {
    let active_secret = SecretString::generate();
    let next_secret = SecretString::generate();
    let active_rendered = active_secret.expose_secret().to_string();
    let next_rendered = next_secret.expose_secret().to_string();
    let mut config = client_config_builder()
        .local_socks5("127.0.0.1:0".parse()?)
        .server_address("127.0.0.1:443")
        .server_name("localhost")
        .credential("u_active", active_secret)
        .build()?;
    config.auth.rotation = ClientCredentialRotationConfig {
        active_epoch: Some("2026062901".into()),
        next_credential_id: Some("u_next".into()),
        auto_switch: false,
        next: Some(ClientNextCredentialConfig {
            id: "u_next".into(),
            secret: next_secret,
            not_before: "2026-07-01T00:00:00Z".into(),
        }),
    };
    config.auth.channel_binding = AuthChannelBindingConfig {
        enabled: true,
        require: true,
    };
    config.validate().map_err(anyhow::Error::from)?;

    let mut store = InMemoryProfileSecretStore::new();
    let profile = StoredClientProfile::store_from_config("primary", &config, &mut store)?;
    let serialized = serde_json::to_string(&profile)?;
    let rendered = format!("{profile:?} {serialized} {store:?}");
    assert!(!rendered.contains(&active_rendered));
    assert!(!rendered.contains(&next_rendered));
    assert!(serialized.contains("\"stored_profile_schema_version\":1"));
    assert!(serialized.contains("\"profile\":{\"profile_name\":\"primary\""));
    assert!(serialized.contains("\"channel_binding\":{\"enabled\":true,\"require\":true}"));
    assert!(serialized.contains("secret_ref"));
    assert!(!serialized.contains("\"secret\""));
    assert!(
        serde_json::from_str::<Beta1StoredClientProfileReaderFixture>(&serialized).is_err(),
        "the Beta.1 flat-profile reader must reject the versioned envelope"
    );

    let decoded: StoredClientProfile = serde_json::from_str(&serialized)?;
    let materialized = decoded.to_client_config(&store)?;
    assert!(materialized.auth.channel_binding.enabled);
    assert!(materialized.auth.channel_binding.require);
    assert_eq!(
        materialized.server.secret.expose_secret(),
        active_rendered.as_str()
    );
    assert_eq!(
        materialized
            .auth
            .rotation
            .next
            .as_ref()
            .unwrap()
            .secret
            .expose_secret(),
        next_rendered.as_str()
    );
    Ok(())
}

#[test]
fn stored_client_profile_preserves_disabled_channel_binding() -> Result<()> {
    let mut config = client_config_builder()
        .local_socks5("127.0.0.1:0".parse()?)
        .server_address("127.0.0.1:443")
        .server_name("localhost")
        .credential("u_active", SecretString::generate())
        .build()?;
    config.auth.channel_binding = AuthChannelBindingConfig {
        enabled: false,
        require: false,
    };
    config.validate().map_err(anyhow::Error::from)?;

    let mut store = InMemoryProfileSecretStore::new();
    let profile = StoredClientProfile::store_from_config("primary", &config, &mut store)?;
    let serialized = serde_json::to_string(&profile)?;
    let decoded: StoredClientProfile = serde_json::from_str(&serialized)?;
    let materialized = decoded.to_client_config(&store)?;

    assert!(!materialized.auth.channel_binding.enabled);
    assert!(!materialized.auth.channel_binding.require);
    Ok(())
}

#[test]
fn legacy_stored_client_profile_requires_explicit_channel_binding_migration() -> Result<()> {
    let config = client_config_builder()
        .local_socks5("127.0.0.1:0".parse()?)
        .server_address("127.0.0.1:443")
        .server_name("localhost")
        .credential("u_active", SecretString::generate())
        .build()?;
    let mut store = InMemoryProfileSecretStore::new();
    let profile = StoredClientProfile::store_from_config("primary", &config, &mut store)?;
    let envelope = serde_json::to_value(profile)?;
    let mut legacy = envelope["profile"].clone();
    legacy["auth"]
        .as_object_mut()
        .unwrap()
        .remove("channel_binding");

    let legacy: StoredClientProfile = serde_json::from_value(legacy)?;
    assert_eq!(legacy.stored_profile_schema_version, 0);
    assert!(legacy.auth.channel_binding.is_none());

    let err = legacy
        .to_client_config(&PanicOnSecretReadStore)
        .unwrap_err();
    assert!(err.to_string().contains("legacy schema"));
    assert!(err.to_string().contains("explicit"));
    assert!(!err.to_string().contains("missing profile secret"));
    Ok(())
}

#[test]
fn stored_client_profile_rejects_schema_zero_envelope_but_migrates_flat_legacy() -> Result<()> {
    let legacy_flat = legacy_stored_client_profile_flat_value()?;
    let schema_zero_envelope = serde_json::json!({
        "stored_profile_schema_version": 0,
        "profile": legacy_flat.clone(),
    });

    let err = serde_json::from_value::<StoredClientProfile>(schema_zero_envelope).unwrap_err();
    assert!(err
        .to_string()
        .contains("cannot use legacy schema version 0"));

    let legacy: StoredClientProfile = serde_json::from_value(legacy_flat)?;
    assert_eq!(
        legacy.compatibility_status(),
        StoredClientProfileCompatibility::LegacyNeedsExplicitChannelBindingMigration
    );
    let migrated = legacy.migrate_legacy_with_channel_binding(AuthChannelBindingConfig {
        enabled: true,
        require: true,
    })?;
    assert_eq!(
        migrated.compatibility_status(),
        StoredClientProfileCompatibility::Current
    );
    Ok(())
}

#[test]
fn stored_client_profile_rejects_malformed_current_channel_binding_json_strictly() -> Result<()> {
    let config = client_config_builder()
        .local_socks5("127.0.0.1:0".parse()?)
        .server_address("127.0.0.1:443")
        .server_name("localhost")
        .credential("u_active", SecretString::generate())
        .build()?;
    let mut store = InMemoryProfileSecretStore::new();
    let profile = StoredClientProfile::store_from_config("primary", &config, &mut store)?;
    let envelope = serde_json::to_value(profile)?;
    let malformed_bindings = [
        ("missing enabled", serde_json::json!({"require": false})),
        ("missing require", serde_json::json!({"enabled": true})),
        (
            "misspelled require",
            serde_json::json!({"enabled": true, "requre": false}),
        ),
        (
            "unknown field",
            serde_json::json!({"enabled": true, "require": false, "extra": false}),
        ),
        ("empty object", serde_json::json!({})),
    ];

    for (case_name, malformed_binding) in malformed_bindings {
        let mut candidate = envelope.clone();
        candidate["profile"]["auth"]["channel_binding"] = malformed_binding;
        let json = serde_json::to_string(&candidate)?;
        assert!(
            serde_json::from_str::<StoredClientProfile>(&json).is_err(),
            "{case_name} unexpectedly passed strict stored-schema deserialization"
        );
    }
    Ok(())
}

#[test]
fn current_stored_profile_rejects_unknown_auth_v2_typo() -> Result<()> {
    let mut current = current_stored_client_profile_envelope_value()?;
    current["profile"]["auth"]["v2"]
        .as_object_mut()
        .unwrap()
        .remove("enabled");
    current["profile"]["auth"]["v2"]["enabeld"] = serde_json::json!(true);
    let parent: T003StoredClientProfileEnvelopeReaderFixture =
        serde_json::from_value(current.clone())?;
    let parent_profile = parent
        .profile
        .into_stored_profile(parent.stored_profile_schema_version);
    assert_eq!(
        parent_profile.compatibility_status(),
        StoredClientProfileCompatibility::Current
    );
    assert!(!parent_profile.auth.v2.enabled);
    let parent_config =
        parent_profile.to_client_config(&secret_store_for_stored_profile(&parent_profile)?)?;
    assert!(!parent_config.auth.v2.enabled);

    let json = serde_json::to_string(&current)?;

    match serde_json::from_str::<StoredClientProfile>(&json) {
        Err(error) => assert_fixed_stored_profile_metadata_error(error),
        Ok(profile) => {
            let _ = profile.to_client_config(&PanicOnSecretReadStore);
            panic!("current stored profile silently accepted auth.v2.enabeld");
        }
    }
    Ok(())
}

#[test]
fn legacy_stored_profile_rejects_unknown_server_cert_pin_typo() -> Result<()> {
    let mut legacy = legacy_stored_client_profile_flat_value()?;
    legacy["server"].as_object_mut().unwrap().remove("cert_pin");
    legacy["server"]["cert_pni"] = serde_json::json!("sha256:synthetic");
    let parent: T003StoredClientProfilePayloadReaderFixture =
        serde_json::from_value(legacy.clone())?;
    let parent_profile = parent.into_stored_profile(0);
    assert!(parent_profile.server.cert_pin.is_none());
    let migrated =
        parent_profile.migrate_legacy_with_channel_binding(AuthChannelBindingConfig {
            enabled: false,
            require: false,
        })?;
    let parent_config = migrated.to_client_config(&secret_store_for_stored_profile(&migrated)?)?;
    assert!(parent_config.server.cert_pin.is_none());

    assert_stored_profile_value_rejected(legacy)?;
    Ok(())
}

#[test]
fn stored_profiles_reject_unknown_keys_at_every_payload_mapping_node() -> Result<()> {
    let payload_mapping_nodes = [
        ("payload root", ""),
        ("local", "/local"),
        ("socks5", "/local/socks5"),
        ("dns", "/local/dns"),
        ("http connect", "/local/http_connect"),
        ("server", "/server"),
        ("secret ref", "/server/secret_ref"),
        ("auth", "/auth"),
        ("auth v2", "/auth/v2"),
        ("rotation", "/auth/rotation"),
        ("rotation next", "/auth/rotation/next"),
        ("rotation next secret ref", "/auth/rotation/next/secret_ref"),
        ("log", "/log"),
        ("advanced", "/advanced"),
        ("shaping", "/advanced/shaping"),
        ("stealth", "/advanced/stealth"),
        ("CDN fronting", "/advanced/stealth/cdn_fronting"),
        ("crypto", "/advanced/crypto"),
    ];
    let representations = [
        (
            "legacy",
            legacy_stored_client_profile_flat_value()?,
            String::new(),
        ),
        (
            "current",
            current_stored_client_profile_envelope_value()?,
            "/profile".to_owned(),
        ),
    ];

    for (representation, base, prefix) in representations {
        for (node_name, relative_pointer) in payload_mapping_nodes {
            let mut candidate = base.clone();
            let pointer = format!("{prefix}{relative_pointer}");
            candidate
                .pointer_mut(&pointer)
                .unwrap_or_else(|| {
                    panic!(
                        "{representation} fixture is missing mapping node {node_name} at {pointer}"
                    )
                })
                .as_object_mut()
                .unwrap_or_else(|| {
                    panic!(
                        "{representation} fixture node {node_name} at {pointer} is not a mapping"
                    )
                })
                .insert("unknown_field".into(), serde_json::json!(true));
            assert_stored_profile_value_rejected(candidate)?;
        }
    }
    Ok(())
}

#[test]
fn current_envelope_rejects_unknown_root_and_channel_binding_keys() -> Result<()> {
    let current = current_stored_client_profile_envelope_value()?;
    for pointer in ["", "/profile/auth/channel_binding"] {
        let mut candidate = current.clone();
        candidate
            .pointer_mut(pointer)
            .unwrap()
            .as_object_mut()
            .unwrap()
            .insert("unknown_field".into(), serde_json::json!(true));
        assert_stored_profile_value_rejected(candidate)?;
    }
    Ok(())
}

#[test]
fn stored_profile_unknown_key_errors_are_fixed_bounded_and_private() -> Result<()> {
    let private_marker = "SYNTHETIC_PRIVATE_MARKER_DO_NOT_ECHO";
    let private_value = "SYNTHETIC_PRIVATE_VALUE_DO_NOT_ECHO";
    let long_suffix = "L".repeat(4_096);
    let malicious_key = format!("{private_marker}\n\u{1b}[31m{long_suffix}");
    let representations = [
        (legacy_stored_client_profile_flat_value()?, "/auth/v2"),
        (
            current_stored_client_profile_envelope_value()?,
            "/profile/auth/v2",
        ),
    ];

    for (mut candidate, pointer) in representations {
        let mapping = candidate
            .pointer_mut(pointer)
            .unwrap()
            .as_object_mut()
            .unwrap();
        mapping.insert(
            malicious_key.clone(),
            serde_json::Value::String(private_value.into()),
        );
        for index in 0..512 {
            mapping.insert(
                format!("SYNTHETIC_UNKNOWN_{index}"),
                serde_json::json!(true),
            );
        }
        let json = serde_json::to_string(&candidate)?;
        let rendered = serde_json::from_str::<StoredClientProfile>(&json)
            .unwrap_err()
            .to_string();

        assert!(rendered.starts_with(INVALID_STORED_CLIENT_PROFILE_METADATA));
        assert!(!rendered.contains(private_marker));
        assert!(!rendered.contains(private_value));
        assert!(!rendered.contains(&long_suffix));
        assert!(!rendered.contains("SYNTHETIC_UNKNOWN"));
        assert!(rendered.chars().all(|character| !character.is_control()));
        assert!(rendered.len() <= 128);
    }
    Ok(())
}

#[test]
fn stored_profile_parse_failures_use_fixed_private_error() -> Result<()> {
    let private_marker = "SYNTHETIC_INVALID_VALUE_DO_NOT_ECHO";
    let malicious_value = format!("{private_marker}\n\u{1b}[31m");
    let mut legacy = legacy_stored_client_profile_flat_value()?;
    legacy["mode"] = serde_json::Value::String(malicious_value.clone());
    let mut current = current_stored_client_profile_envelope_value()?;
    current["profile"]["mode"] = serde_json::Value::String(malicious_value.clone());

    for candidate in [legacy, current, serde_json::Value::String(malicious_value)] {
        let json = serde_json::to_string(&candidate)?;
        let rendered = serde_json::from_str::<StoredClientProfile>(&json)
            .unwrap_err()
            .to_string();
        assert!(rendered.starts_with(INVALID_STORED_CLIENT_PROFILE_METADATA));
        assert!(!rendered.contains(private_marker));
        assert!(rendered.chars().all(|character| !character.is_control()));
        assert!(rendered.len() <= 128);
    }
    Ok(())
}

#[test]
fn stored_profiles_keep_known_duplicate_key_rejection() -> Result<()> {
    let legacy_root_duplicate = BETA1_STORED_CLIENT_PROFILE_FLAT_JSON.replacen(
        "\"profile_name\": \"example-profile\",",
        "\"profile_name\": \"example-profile\",\n  \"profile_name\": \"example-profile\",",
        1,
    );
    let current = current_stored_client_profile_envelope_json();
    let current_root_duplicate = current.replacen(
        "\"stored_profile_schema_version\":1",
        "\"stored_profile_schema_version\":1,\"stored_profile_schema_version\":1",
        1,
    );
    let legacy_deep_duplicate = BETA1_STORED_CLIENT_PROFILE_FLAT_JSON.replacen(
        "\"v2\": {\n      \"enabled\": false,",
        "\"v2\": {\n      \"enabled\": false,\n      \"enabled\": true,",
        1,
    );
    let current_deep_duplicate = current.replacen(
        "\"v2\": {\n      \"enabled\": false,",
        "\"v2\": {\n      \"enabled\": false,\n      \"enabled\": true,",
        1,
    );

    assert_ne!(legacy_root_duplicate, BETA1_STORED_CLIENT_PROFILE_FLAT_JSON);
    assert_ne!(current_root_duplicate, current);
    assert_ne!(legacy_deep_duplicate, BETA1_STORED_CLIENT_PROFILE_FLAT_JSON);
    assert_ne!(current_deep_duplicate, current);

    for candidate in [
        legacy_root_duplicate,
        current_root_duplicate,
        legacy_deep_duplicate,
        current_deep_duplicate,
    ] {
        assert_fixed_stored_profile_metadata_error(
            serde_json::from_str::<StoredClientProfile>(&candidate).unwrap_err(),
        );
    }
    Ok(())
}

#[test]
fn direct_public_nested_stored_profile_serde_remains_permissive() -> Result<()> {
    let auth: StoredClientAuthProfile = serde_json::from_value(serde_json::json!({
        "channel_binding": {
            "enabled": true,
            "require": false
        },
        "v2": {
            "enabled": false,
            "require": false,
            "accepted_epochs": [],
            "enabeld": true
        },
        "rotation": {
            "active_epoch": null,
            "next_credential_id": null,
            "auto_switch": false,
            "next": null
        }
    }))?;
    assert!(!auth.v2.enabled);

    let server: StoredClientServerProfile = serde_json::from_value(serde_json::json!({
        "address": "example.invalid:443",
        "server_name": "example.invalid",
        "tunnel_path": "/assets/upload",
        "credential_id": "u_example",
        "secret_ref": {
            "service": "maverick.client-profile",
            "account": "profile:example-profile:active"
        },
        "ca_cert": null,
        "cert_pin": null,
        "cert_pni": "sha256:synthetic"
    }))?;
    assert!(server.cert_pin.is_none());
    Ok(())
}

#[test]
fn current_stored_client_profile_rejects_missing_channel_binding() -> Result<()> {
    let config = client_config_builder()
        .local_socks5("127.0.0.1:0".parse()?)
        .server_address("127.0.0.1:443")
        .server_name("localhost")
        .credential("u_active", SecretString::generate())
        .build()?;
    let mut store = InMemoryProfileSecretStore::new();
    let profile = StoredClientProfile::store_from_config("primary", &config, &mut store)?;
    let mut current = serde_json::to_value(profile)?;
    current["profile"]["auth"]
        .as_object_mut()
        .unwrap()
        .remove("channel_binding");
    let current: StoredClientProfile = serde_json::from_value(current)?;
    assert_eq!(
        current.stored_profile_schema_version,
        STORED_CLIENT_PROFILE_SCHEMA_VERSION
    );
    assert!(current.auth.channel_binding.is_none());

    let err = current
        .to_client_config(&PanicOnSecretReadStore)
        .unwrap_err();
    assert!(err
        .to_string()
        .contains("missing required auth.channel_binding data"));
    assert!(!err.to_string().contains("missing profile secret"));
    Ok(())
}

#[test]
fn stored_client_profile_rejects_unknown_schema() -> Result<()> {
    let mut unknown = current_stored_client_profile_envelope_value()?;
    unknown["stored_profile_schema_version"] =
        serde_json::json!(STORED_CLIENT_PROFILE_SCHEMA_VERSION + 1);
    let unknown: StoredClientProfile = serde_json::from_value(unknown)?;
    assert_eq!(
        unknown.compatibility_status(),
        StoredClientProfileCompatibility::UnsupportedSchema {
            schema_version: STORED_CLIENT_PROFILE_SCHEMA_VERSION + 1
        }
    );

    let err = unknown
        .to_client_config(&PanicOnSecretReadStore)
        .unwrap_err();
    assert!(err
        .to_string()
        .contains("unsupported stored client profile schema version"));
    assert!(!err.to_string().contains("missing profile secret"));
    Ok(())
}

#[test]
fn stored_client_profile_reports_typed_compatibility_without_secret_store() -> Result<()> {
    let legacy: StoredClientProfile =
        serde_json::from_value(legacy_stored_client_profile_flat_value()?)?;
    assert_eq!(
        legacy.compatibility_status(),
        StoredClientProfileCompatibility::LegacyNeedsExplicitChannelBindingMigration
    );

    let current = legacy.migrate_legacy_with_channel_binding(AuthChannelBindingConfig {
        enabled: false,
        require: false,
    })?;
    assert_eq!(
        current.compatibility_status(),
        StoredClientProfileCompatibility::Current
    );

    let mut unsupported = current.clone();
    unsupported.stored_profile_schema_version = STORED_CLIENT_PROFILE_SCHEMA_VERSION + 1;
    assert_eq!(
        unsupported.compatibility_status(),
        StoredClientProfileCompatibility::UnsupportedSchema {
            schema_version: STORED_CLIENT_PROFILE_SCHEMA_VERSION + 1
        }
    );

    let mut malformed = current;
    malformed.auth.channel_binding = None;
    assert_eq!(
        malformed.compatibility_status(),
        StoredClientProfileCompatibility::Malformed
    );

    let mut malformed_binding = unsupported;
    malformed_binding.stored_profile_schema_version = STORED_CLIENT_PROFILE_SCHEMA_VERSION;
    malformed_binding.auth.channel_binding = Some(AuthChannelBindingConfig {
        enabled: false,
        require: true,
    });
    assert_eq!(
        malformed_binding.compatibility_status(),
        StoredClientProfileCompatibility::Malformed
    );
    Ok(())
}

#[test]
fn current_stored_profile_rejects_invalid_binding_before_secret_read() -> Result<()> {
    let legacy: StoredClientProfile =
        serde_json::from_value(legacy_stored_client_profile_flat_value()?)?;
    let mut current = legacy.migrate_legacy_with_channel_binding(AuthChannelBindingConfig {
        enabled: false,
        require: false,
    })?;
    current.auth.channel_binding = Some(AuthChannelBindingConfig {
        enabled: false,
        require: true,
    });

    assert_eq!(
        current.compatibility_status(),
        StoredClientProfileCompatibility::Malformed
    );
    let err = current
        .to_client_config(&PanicOnSecretReadStore)
        .unwrap_err();
    assert!(err
        .to_string()
        .contains("channel binding cannot be required when channel binding is disabled"));
    assert!(!err.to_string().contains("missing profile secret"));
    Ok(())
}

#[test]
fn contradictory_stored_profile_serialization_rejects_invalid_binding() -> Result<()> {
    let mut profile = current_stored_client_profile()?;
    profile.auth.channel_binding = Some(AuthChannelBindingConfig {
        enabled: false,
        require: true,
    });

    assert_contradictory_stored_profile_serialization_rejected(
        "disabled required channel binding",
        &profile,
    );
    Ok(())
}

#[test]
fn stored_profile_keeps_required_binding_for_current_h3_settings() -> Result<()> {
    for automatic in [false, true] {
        let mut profile = required_channel_binding_profile()?;
        profile.advanced.quiche_h3 = !automatic;
        profile.advanced.auto_h3 = automatic;
        let saved = serde_json::to_vec(&profile)?;
        let restored: StoredClientProfile = serde_json::from_slice(&saved)?;
        assert_eq!(restored.advanced.quiche_h3, !automatic);
        assert_eq!(restored.advanced.auto_h3, automatic);
        assert!(restored
            .auth
            .channel_binding
            .is_some_and(|b| b.enabled && b.require));
    }
    Ok(())
}

#[test]
fn contradictory_stored_profile_serialization_rejects_required_binding_with_retired_h3(
) -> Result<()> {
    let mut profile = required_channel_binding_profile()?;
    profile.advanced.experimental_h3 = true;

    assert_contradictory_stored_profile_serialization_rejected(
        "required channel binding with retired H3",
        &profile,
    );
    Ok(())
}

#[test]
fn contradictory_stored_profile_serialization_rejects_required_binding_with_legacy_cdn_flag(
) -> Result<()> {
    let mut profile = required_channel_binding_profile()?;
    profile.advanced.experimental_cloudflare_ws = true;

    assert_contradictory_stored_profile_serialization_rejected(
        "required channel binding with the legacy CDN flag",
        &profile,
    );
    Ok(())
}

#[test]
fn contradictory_stored_profile_serialization_rejects_required_binding_with_cdn_fronting(
) -> Result<()> {
    let mut profile = required_channel_binding_profile()?;
    profile.advanced.stealth.cdn_fronting.enabled = true;
    profile
        .advanced
        .stealth
        .cdn_fronting
        .trusted_tls_terminating_provider = true;

    assert_contradictory_stored_profile_serialization_rejected(
        "required channel binding with first-class CDN fronting",
        &profile,
    );
    Ok(())
}

#[test]
fn malformed_current_json_cannot_be_reserialized_as_a_current_envelope() -> Result<()> {
    let mut json = current_stored_client_profile_envelope_value()?;
    json["profile"]["auth"]["channel_binding"] = serde_json::json!({
        "enabled": false,
        "require": true,
    });
    let profile: StoredClientProfile = serde_json::from_value(json)?;

    assert_contradictory_stored_profile_serialization_rejected(
        "structurally complete malformed current JSON",
        &profile,
    );
    Ok(())
}

#[test]
fn contradictory_stored_profile_serialization_error_is_fixed_private_and_bounded() -> Result<()> {
    let private_marker = "SYNTHETIC_PRIVATE_SERIALIZATION_MARKER_DO_NOT_ECHO";
    let private_value = format!("{private_marker}\n\u{1b}[31m{}", "L".repeat(4_096));
    let mut profile = current_stored_client_profile()?;
    profile.auth.channel_binding = Some(AuthChannelBindingConfig {
        enabled: false,
        require: true,
    });
    profile.profile_name = private_value.clone();
    profile.server.address = format!("{private_value}:443");
    profile.server.server_name = private_value.clone();
    profile.server.secret_ref.service = private_value.clone();
    profile.server.secret_ref.account = private_value;

    let error = serde_json::to_string(&profile).unwrap_err();
    let rendered = error.to_string();
    assert_fixed_stored_profile_serialization_error(&error);
    assert!(!rendered.contains(private_marker));
    assert_contradictory_stored_profile_serialization_rejected(
        "malformed metadata containing private strings",
        &profile,
    );
    Ok(())
}

#[test]
fn stored_profile_serialization_preserves_error_priority_and_text() -> Result<()> {
    let legacy: StoredClientProfile =
        serde_json::from_value(legacy_stored_client_profile_flat_value()?)?;
    let mut schema_two_missing = current_stored_client_profile()?;
    schema_two_missing.stored_profile_schema_version = STORED_CLIENT_PROFILE_SCHEMA_VERSION + 1;
    schema_two_missing.auth.channel_binding = None;
    let mut schema_two_contradictory = schema_two_missing.clone();
    schema_two_contradictory.auth.channel_binding = Some(AuthChannelBindingConfig {
        enabled: false,
        require: true,
    });
    let mut current_missing = current_stored_client_profile()?;
    current_missing.auth.channel_binding = None;
    let mut current_contradictory = current_stored_client_profile()?;
    current_contradictory.auth.channel_binding = Some(AuthChannelBindingConfig {
        enabled: false,
        require: true,
    });

    let cases = [
        (
            "legacy",
            legacy,
            "only the current stored client profile schema can be serialized",
        ),
        (
            "unsupported schema with missing binding",
            schema_two_missing,
            "only the current stored client profile schema can be serialized",
        ),
        (
            "unsupported schema with contradictory binding",
            schema_two_contradictory,
            "only the current stored client profile schema can be serialized",
        ),
        (
            "current schema with missing binding",
            current_missing,
            "current stored client profile schema requires auth.channel_binding data",
        ),
        (
            "current schema with contradictory binding",
            current_contradictory,
            INVALID_STORED_CLIENT_PROFILE_METADATA,
        ),
    ];

    for (case_name, profile, expected) in cases {
        assert_eq!(
            serde_json::to_string(&profile).unwrap_err().to_string(),
            expected,
            "{case_name} changed stored-profile serialization error priority"
        );
    }
    Ok(())
}

#[test]
fn current_stored_profile_serialization_preserves_fixture_shape_and_order() -> Result<()> {
    let expected = current_stored_client_profile_envelope_value()?;
    let profile: StoredClientProfile = serde_json::from_value(expected.clone())?;
    assert_eq!(
        profile.compatibility_status(),
        StoredClientProfileCompatibility::Current
    );

    let rendered = serde_json::to_string(&profile)?;
    assert!(
        rendered.starts_with("{\"stored_profile_schema_version\":1,\"profile\":{\"profile_name\":"),
        "stored-profile envelope and payload field order changed"
    );
    let actual: serde_json::Value = serde_json::from_str(&rendered)?;
    assert_eq!(actual, expected);
    let round_trip: StoredClientProfile = serde_json::from_value(actual)?;
    assert_eq!(
        round_trip.compatibility_status(),
        StoredClientProfileCompatibility::Current
    );
    Ok(())
}

#[test]
fn current_stored_profile_preserves_downstream_writer_errors() -> Result<()> {
    let profile = current_stored_client_profile()?;
    assert_eq!(
        profile.compatibility_status(),
        StoredClientProfileCompatibility::Current
    );
    let mut writer = FailingWriter::default();
    let error = serde_json::to_writer(&mut writer, &profile).unwrap_err();

    assert_eq!(writer.calls, 1);
    assert!(error.is_io());
    assert_eq!(error.to_string(), "synthetic downstream writer failure");
    assert_ne!(error.to_string(), INVALID_STORED_CLIENT_PROFILE_METADATA);
    Ok(())
}

#[test]
fn optional_binding_allows_h3_and_cdn_metadata_serialization() -> Result<()> {
    let mut profile = current_stored_client_profile()?;
    profile.auth.channel_binding = Some(AuthChannelBindingConfig {
        enabled: true,
        require: false,
    });
    profile.advanced.experimental_h3 = true;
    profile.advanced.experimental_cloudflare_ws = true;
    profile.advanced.stealth.cdn_fronting.enabled = true;
    profile
        .advanced
        .stealth
        .cdn_fronting
        .trusted_tls_terminating_provider = true;

    assert_eq!(
        profile.compatibility_status(),
        StoredClientProfileCompatibility::Current
    );
    let envelope = serde_json::to_value(&profile)?;
    assert_eq!(
        envelope["profile"]["auth"]["channel_binding"]["require"],
        serde_json::json!(false)
    );
    assert_eq!(
        envelope["profile"]["advanced"]["experimental_h3"],
        serde_json::json!(true)
    );
    assert_eq!(
        envelope["profile"]["advanced"]["experimental_cloudflare_ws"],
        serde_json::json!(true)
    );
    assert_eq!(
        envelope["profile"]["advanced"]["stealth"]["cdn_fronting"]["enabled"],
        serde_json::json!(true)
    );
    let round_trip: StoredClientProfile = serde_json::from_value(envelope)?;
    assert_eq!(
        round_trip.compatibility_status(),
        StoredClientProfileCompatibility::Current
    );
    Ok(())
}

#[test]
fn stored_profile_rejects_retired_h3_before_secret_read() -> Result<()> {
    let mut profile = current_stored_client_profile()?;
    profile.advanced.experimental_h3 = true;

    let error = profile
        .to_client_config(&PanicOnSecretReadStore)
        .unwrap_err();

    assert_eq!(
        error.to_string(),
        "configuration error: advanced.experimental_h3=true is retired for config version 1"
    );
    Ok(())
}

#[test]
fn stored_client_profile_migrates_all_bindings_and_preserves_represented_fields() -> Result<()> {
    let legacy_flat = legacy_stored_client_profile_flat_value()?;
    let bindings = [
        AuthChannelBindingConfig {
            enabled: true,
            require: true,
        },
        AuthChannelBindingConfig {
            enabled: true,
            require: false,
        },
        AuthChannelBindingConfig {
            enabled: false,
            require: false,
        },
    ];

    for binding in bindings {
        let legacy: StoredClientProfile = serde_json::from_value(legacy_flat.clone())?;
        let migrated = legacy.migrate_legacy_with_channel_binding(binding)?;
        let envelope = serde_json::to_value(&migrated)?;

        let mut expected_payload = legacy_flat.clone();
        expected_payload["auth"]["channel_binding"] = serde_json::json!({
            "enabled": binding.enabled,
            "require": binding.require,
        });
        assert_eq!(
            envelope["stored_profile_schema_version"],
            serde_json::json!(STORED_CLIENT_PROFILE_SCHEMA_VERSION)
        );
        assert_eq!(envelope["profile"], expected_payload);

        let round_trip: StoredClientProfile = serde_json::from_value(envelope)?;
        assert_eq!(
            round_trip.compatibility_status(),
            StoredClientProfileCompatibility::Current
        );
        let round_trip_binding = round_trip.auth.channel_binding.unwrap();
        assert_eq!(round_trip_binding.enabled, binding.enabled);
        assert_eq!(round_trip_binding.require, binding.require);

        assert_eq!(
            legacy.compatibility_status(),
            StoredClientProfileCompatibility::LegacyNeedsExplicitChannelBindingMigration
        );
        assert!(legacy.auth.channel_binding.is_none());
        assert_eq!(legacy.stored_profile_schema_version, 0);
    }
    Ok(())
}

#[test]
fn stored_client_profile_rejects_nonlegacy_migration_with_typed_errors() -> Result<()> {
    let legacy: StoredClientProfile =
        serde_json::from_value(legacy_stored_client_profile_flat_value()?)?;
    let binding = AuthChannelBindingConfig {
        enabled: true,
        require: true,
    };
    let current = legacy.migrate_legacy_with_channel_binding(binding)?;
    assert_eq!(
        current
            .migrate_legacy_with_channel_binding(binding)
            .unwrap_err(),
        StoredClientProfileMigrationError::AlreadyCurrent
    );

    let mut unsupported = current.clone();
    unsupported.stored_profile_schema_version = STORED_CLIENT_PROFILE_SCHEMA_VERSION + 1;
    assert_eq!(
        unsupported
            .migrate_legacy_with_channel_binding(binding)
            .unwrap_err(),
        StoredClientProfileMigrationError::UnsupportedSchema {
            schema_version: STORED_CLIENT_PROFILE_SCHEMA_VERSION + 1
        }
    );

    let mut malformed = current;
    malformed.auth.channel_binding = None;
    assert_eq!(
        malformed
            .migrate_legacy_with_channel_binding(binding)
            .unwrap_err(),
        StoredClientProfileMigrationError::MalformedProfile
    );
    Ok(())
}

#[test]
fn stored_client_profile_rejects_invalid_migration_without_partial_change() -> Result<()> {
    let legacy_flat = legacy_stored_client_profile_flat_value()?;
    let legacy: StoredClientProfile = serde_json::from_value(legacy_flat.clone())?;

    assert_eq!(
        legacy
            .migrate_legacy_with_channel_binding(AuthChannelBindingConfig {
                enabled: false,
                require: true,
            })
            .unwrap_err(),
        StoredClientProfileMigrationError::InvalidChannelBinding
    );
    assert_eq!(
        legacy.compatibility_status(),
        StoredClientProfileCompatibility::LegacyNeedsExplicitChannelBindingMigration
    );
    assert_eq!(legacy.stored_profile_schema_version, 0);
    assert!(legacy.auth.channel_binding.is_none());

    let mut unchanged = serde_json::to_value(StoredClientProfilePayload::from(&legacy))?;
    unchanged["auth"]
        .as_object_mut()
        .unwrap()
        .remove("channel_binding");
    assert_eq!(unchanged, legacy_flat);
    Ok(())
}

#[test]
fn stored_client_profile_rejects_required_binding_with_cdn_fronting() -> Result<()> {
    let mut legacy: StoredClientProfile =
        serde_json::from_value(legacy_stored_client_profile_flat_value()?)?;
    legacy.advanced.stealth.cdn_fronting.enabled = true;
    legacy
        .advanced
        .stealth
        .cdn_fronting
        .trusted_tls_terminating_provider = true;
    let before = serde_json::to_value(StoredClientProfilePayload::from(&legacy))?;

    assert_eq!(
        legacy
            .migrate_legacy_with_channel_binding(AuthChannelBindingConfig {
                enabled: true,
                require: true,
            })
            .unwrap_err(),
        StoredClientProfileMigrationError::RequiredChannelBindingUnsupportedByStoredTransport
    );
    assert_eq!(
        legacy.compatibility_status(),
        StoredClientProfileCompatibility::LegacyNeedsExplicitChannelBindingMigration
    );
    assert_eq!(
        serde_json::to_value(StoredClientProfilePayload::from(&legacy))?,
        before
    );

    let mut incompatible_current = legacy.clone();
    incompatible_current.stored_profile_schema_version = STORED_CLIENT_PROFILE_SCHEMA_VERSION;
    incompatible_current.auth.channel_binding = Some(AuthChannelBindingConfig {
        enabled: true,
        require: true,
    });
    assert_eq!(
        incompatible_current.compatibility_status(),
        StoredClientProfileCompatibility::Malformed
    );
    let err = incompatible_current
        .to_client_config(&PanicOnSecretReadStore)
        .unwrap_err();
    assert!(err
        .to_string()
        .contains("unsupported by the stored transport metadata"));
    assert!(!err.to_string().contains("missing profile secret"));

    let migrated = legacy.migrate_legacy_with_channel_binding(AuthChannelBindingConfig {
        enabled: false,
        require: false,
    })?;
    assert_eq!(
        migrated.compatibility_status(),
        StoredClientProfileCompatibility::Current
    );
    Ok(())
}

#[test]
fn stored_client_profile_rejects_required_binding_with_experimental_h3() -> Result<()> {
    let mut legacy: StoredClientProfile =
        serde_json::from_value(legacy_stored_client_profile_flat_value()?)?;
    legacy.advanced.experimental_h3 = true;
    let before = serde_json::to_value(StoredClientProfilePayload::from(&legacy))?;

    assert_eq!(
        legacy
            .migrate_legacy_with_channel_binding(AuthChannelBindingConfig {
                enabled: true,
                require: true,
            })
            .unwrap_err(),
        StoredClientProfileMigrationError::RequiredChannelBindingUnsupportedByStoredTransport
    );
    assert_eq!(
        legacy.compatibility_status(),
        StoredClientProfileCompatibility::LegacyNeedsExplicitChannelBindingMigration
    );
    assert_eq!(
        serde_json::to_value(StoredClientProfilePayload::from(&legacy))?,
        before
    );

    let mut incompatible_current = legacy.clone();
    incompatible_current.stored_profile_schema_version = STORED_CLIENT_PROFILE_SCHEMA_VERSION;
    incompatible_current.auth.channel_binding = Some(AuthChannelBindingConfig {
        enabled: true,
        require: true,
    });
    assert_eq!(
        incompatible_current.compatibility_status(),
        StoredClientProfileCompatibility::Malformed
    );
    let err = incompatible_current
        .to_client_config(&PanicOnSecretReadStore)
        .unwrap_err();
    assert_eq!(
        err.to_string(),
        "configuration error: advanced.experimental_h3=true is retired for config version 1"
    );
    assert!(!err.to_string().contains("missing profile secret"));

    let migrated = legacy.migrate_legacy_with_channel_binding(AuthChannelBindingConfig {
        enabled: false,
        require: false,
    })?;
    assert_eq!(
        migrated.compatibility_status(),
        StoredClientProfileCompatibility::Current
    );
    Ok(())
}

#[test]
fn stored_client_profile_beta1_fixture_accepts_legacy_and_rejects_envelope() -> Result<()> {
    let legacy_flat = legacy_stored_client_profile_flat_value()?;
    assert!(
        serde_json::from_value::<Beta1StoredClientProfileReaderFixture>(legacy_flat.clone())
            .is_ok(),
        "the Beta.1 fixture must accept a real legacy flat profile"
    );

    let legacy: StoredClientProfile = serde_json::from_value(legacy_flat)?;
    let migrated = legacy.migrate_legacy_with_channel_binding(AuthChannelBindingConfig {
        enabled: true,
        require: true,
    })?;
    let envelope = serde_json::to_value(migrated)?;
    assert!(
        serde_json::from_value::<Beta1StoredClientProfileReaderFixture>(envelope).is_err(),
        "the Beta.1 fixture must reject the current versioned envelope"
    );
    Ok(())
}

#[test]
fn stored_client_profile_requires_secret_store_to_materialize() -> Result<()> {
    let config = client_config_builder()
        .local_socks5("127.0.0.1:0".parse()?)
        .server_address("127.0.0.1:443")
        .server_name("localhost")
        .credential("u_active", SecretString::generate())
        .build()?;
    let mut store = InMemoryProfileSecretStore::new();
    let profile = StoredClientProfile::store_from_config("primary", &config, &mut store)?;

    store.delete_secret(&profile.server.secret_ref)?;
    let err = profile.to_client_config(&store).unwrap_err();
    assert!(err.to_string().contains("missing profile secret"));
    assert!(!err.to_string().contains("mv1_"));
    Ok(())
}

#[test]
fn native_profile_secret_store_constructs_without_touching_system_store() {
    let store = NativeProfileSecretStore::new();
    let rendered = format!("{store:?}");
    assert_eq!(rendered, "NativeProfileSecretStore");
    assert!(!rendered.contains("mv1_"));
}

#[test]
fn profile_secret_reference_rejects_empty_fields() {
    assert!(ProfileSecretRef::new("", "account").is_err());
    assert!(ProfileSecretRef::new("service", " ").is_err());
}
