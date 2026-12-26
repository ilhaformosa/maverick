//! A failed import must leave both slots of the selected revision usable.
use anyhow::{ensure, Result};
use maverick_sdk::{
    client_config_builder, ClientConfig, ClientCredentialRotationConfig,
    ClientNextCredentialConfig, InMemoryProfileSecretStore, ProfileSecretRef, ProfileSecretStore,
    SecretString, StoredClientProfile,
};

#[derive(Default)]
struct Store {
    inner: InMemoryProfileSecretStore,
    writes: usize,
    fail_at: usize,
    written: Vec<ProfileSecretRef>,
    denied: bool,
    denied_entry: Option<ProfileSecretRef>,
}

impl ProfileSecretStore for Store {
    fn put_secret(&mut self, key: &ProfileSecretRef, value: &SecretString) -> Result<()> {
        self.writes += 1;
        ensure!(self.writes != self.fail_at, "injected write failure");
        self.inner.put_secret(key, value)?;
        self.written.push(key.clone());
        Ok(())
    }

    fn get_secret(&self, key: &ProfileSecretRef) -> Result<SecretString> {
        ensure!(!self.denied, "store unavailable");
        ensure!(self.denied_entry.as_ref() != Some(key), "entry unavailable");
        self.inner.get_secret(key)
    }

    fn delete_secret(&mut self, _: &ProfileSecretRef) -> Result<()> {
        panic!("saving another revision must not delete existing credentials")
    }
}

fn fixture() -> Result<ClientConfig> {
    let mut config = client_config_builder()
        .local_socks5("127.0.0.1:0".parse()?)
        .server_address("127.0.0.1:0")
        .server_name("localhost")
        .credential("active", SecretString::generate())
        .build()?;
    config.auth.rotation = ClientCredentialRotationConfig {
        active_epoch: Some("2026062901".into()),
        next_credential_id: Some("next".into()),
        auto_switch: false,
        next: Some(ClientNextCredentialConfig {
            id: "next".into(),
            secret: SecretString::generate(),
            not_before: "2026-07-01T00:00:00Z".into(),
        }),
    };
    config.validate()?;
    Ok(config)
}

fn restored(bytes: &[u8], store: &Store, expected: &ClientConfig) -> Result<()> {
    let profile: StoredClientProfile = serde_json::from_slice(bytes)?;
    ensure!(profile.profile_name == "home");
    let actual = profile.to_client_config(store)?;
    ensure!(
        actual.server.secret == expected.server.secret,
        "selected active credential changed"
    );
    ensure!(
        actual.auth.rotation.next.unwrap().secret
            == expected.auth.rotation.next.as_ref().unwrap().secret,
        "selected next credential changed"
    );
    Ok(())
}

#[test]
fn same_name_updates_preserve_existing_credentials() -> Result<()> {
    let mut store = Store::default();
    let old = fixture()?;
    let current = StoredClientProfile::store_from_config("home", &old, &mut store)?;
    let saved = serde_json::to_vec(&current)?;
    // A pre-upgrade profile still resolves its named slots.
    let mut legacy = current.clone();
    legacy.server.secret_ref = ProfileSecretRef::client_profile("home", "active")?;
    let next = legacy.auth.rotation.next.as_mut().unwrap();
    next.secret_ref = ProfileSecretRef::client_profile("home", "next")?;
    store.put_secret(&legacy.server.secret_ref, &old.server.secret)?;
    store.put_secret(
        &next.secret_ref,
        &old.auth.rotation.next.as_ref().unwrap().secret,
    )?;
    let original = serde_json::to_vec(&legacy)?;
    let new = fixture()?;
    for position in [1, 2] {
        store.fail_at = store.writes + position;
        ensure!(StoredClientProfile::store_from_config("home", &new, &mut store).is_err());
        restored(&saved, &store, &old)?;
    }

    // Simulate a failed metadata write. No candidate is selected.
    let candidate = StoredClientProfile::store_from_config("home", &new, &mut store)?;
    ensure!(serde_json::to_writer(std::io::Cursor::new([0u8; 1]), &candidate).is_err());
    restored(&saved, &store, &old)?;

    let retry = StoredClientProfile::store_from_config("home", &new, &mut store)?;
    ensure!(retry.server.secret_ref != candidate.server.secret_ref);
    ensure!(retry.server.secret_ref != current.server.secret_ref);
    ensure!(
        retry.auth.rotation.next.as_ref().unwrap().secret_ref
            != candidate.auth.rotation.next.as_ref().unwrap().secret_ref
    );
    let committed = serde_json::to_vec(&retry)?;
    for secret in [
        &new.server.secret,
        &new.auth.rotation.next.as_ref().unwrap().secret,
    ] {
        ensure!(!std::str::from_utf8(&committed)?.contains(secret.expose_secret()));
    }
    restored(&committed, &store, &new)?;
    restored(&saved, &store, &old)?;
    restored(&committed, &store, &new)?;

    restored(&original, &store, &old)?;
    let before = store.writes;
    ensure!(StoredClientProfile::store_from_config("  ", &new, &mut store).is_err());
    let mut invalid = new;
    invalid.advanced.connect_timeout_ms = 0;
    ensure!(StoredClientProfile::store_from_config("home", &invalid, &mut store).is_err());
    ensure!(before == store.writes);
    Ok(())
}

#[test]
fn denied_scheduled_read_preserves_both_revisions() -> Result<()> {
    let mut store = Store::default();
    let old = fixture()?;
    let selected = StoredClientProfile::store_from_config("home", &old, &mut store)?;
    let original = serde_json::to_vec(&selected)?;
    let new = fixture()?;
    // Serializing the runtime configuration redacts both credentials.
    let redacted = serde_json::to_value(&new)?;
    ensure!(
        redacted["server"]["secret"] == "[REDACTED]"
            && redacted["auth"]["rotation"]["next"]["secret"] == "[REDACTED]",
        "runtime configuration exposed a credential"
    );

    let candidate = StoredClientProfile::store_from_config("home", &new, &mut store)?;
    let saved = serde_json::to_vec(&candidate)?;
    let scheduled = candidate.auth.rotation.next.as_ref().unwrap();
    store.denied_entry = Some(scheduled.secret_ref.clone());
    ensure!(store.get_secret(&candidate.server.secret_ref)? == new.server.secret);
    ensure!(candidate.to_client_config(&store).is_err());
    restored(&original, &store, &old)?;
    // Restoring access is sufficient. Neither revision needs a fresh write.
    store.denied_entry = None;
    restored(&saved, &store, &new)?;
    restored(&original, &store, &old)?;
    ensure!(store.writes == 4);
    Ok(())
}

#[test]
fn record_failed_writes_and_retire_only_the_unselected_references() -> Result<()> {
    let mut store = Store::default();
    let previous = fixture()?;
    let selected = StoredClientProfile::store_from_config("home", &previous, &mut store)?;
    let metadata = serde_json::to_vec(&selected)?;
    let saved_count = store.written.len();
    ensure!(saved_count == 2);
    let replacement = fixture()?;
    store.fail_at = store.writes + 2;
    ensure!(StoredClientProfile::store_from_config("home", &replacement, &mut store).is_err());
    // One put succeeded before the second failed. The host owns its
    // retention list and the explicit decision to remove an unused entry.
    ensure!(store.written.len() == saved_count + 1);
    let unselected = store.written[saved_count].clone();
    ensure!(store.get_secret(&unselected)? == replacement.server.secret);
    let candidate = StoredClientProfile::store_from_config("home", &replacement, &mut store)?;
    let checked = serde_json::to_vec(&candidate)?;
    store.denied = true;
    ensure!(candidate.to_client_config(&store).is_err());
    ensure!(selected.to_client_config(&store).is_err());
    store.denied = false;
    restored(&metadata, &store, &previous)?;
    restored(&checked, &store, &replacement)?;
    store.inner.delete_secret(&unselected)?;
    let error = store
        .get_secret(&unselected)
        .err()
        .ok_or_else(|| anyhow::anyhow!("unexpected retained entry"))?;
    ensure!(!error.to_string().contains(&unselected.account));
    ensure!(!error.to_string().contains(&unselected.service));
    restored(&metadata, &store, &previous)?;
    restored(&checked, &store, &replacement)?;
    Ok(())
}
