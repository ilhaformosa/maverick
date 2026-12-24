//! Exercise the host's recovery decision using only private test data.
//! The selected metadata, store and receipt survive a simulated restart.
//! No candidate or open connection is needed to recover the selection.
use anyhow::{bail, ensure, Context, Result};
use maverick_sdk::{
    ClientConfig, ClientNextCredentialConfig, InMemoryProfileSecretStore, ProfileSecretRef,
    ProfileSecretStore, SecretString, StoredClientProfile,
};

struct Saved {
    selected: StoredClientProfile,
    keys: InMemoryProfileSecretStore,
    pending: Option<Vec<ProfileSecretRef>>,
}

// One new revision. Record only successful writes, even if the SDK cannot
// return the profile because a later write fails.
struct Attempt<'a> {
    keys: &'a mut InMemoryProfileSecretStore,
    written: &'a mut Vec<ProfileSecretRef>,
    fail_after: usize,
    injected: bool,
}

impl ProfileSecretStore for Attempt<'_> {
    fn put_secret(&mut self, key: &ProfileSecretRef, value: &SecretString) -> Result<()> {
        if self.written.len() == self.fail_after {
            self.injected = true;
            bail!("simulated write error")
        }
        // This memory store reports only absence on read failure.
        ensure!(
            self.keys.get_secret(key).is_err(),
            "reference already in use"
        );
        self.keys.put_secret(key, value)?;
        self.written.push(key.clone());
        Ok(())
    }

    fn get_secret(&self, key: &ProfileSecretRef) -> Result<SecretString> {
        self.keys.get_secret(key)
    }

    fn delete_secret(&mut self, _: &ProfileSecretRef) -> Result<()> {
        bail!("staging cannot retire credentials")
    }
}

fn interrupt(saved: &mut Saved, writes: usize) -> Result<()> {
    ensure!(saved.pending.is_none());
    let mut proposal = saved.selected.to_client_config(&saved.keys)?;
    proposal.server.secret = SecretString::generate();
    let id = if proposal.server.credential_id == "scheduled" {
        "scheduled-alternate"
    } else {
        "scheduled"
    };
    proposal.auth.rotation.next_credential_id = Some(id.into());
    proposal.auth.rotation.next = Some(ClientNextCredentialConfig {
        id: id.into(),
        secret: SecretString::generate(),
        not_before: "2030-01-01T00:00:00Z".into(),
    });
    let mut attempt = Attempt {
        keys: &mut saved.keys,
        written: saved.pending.insert(Vec::new()),
        fail_after: writes,
        injected: false,
    };
    let staged = StoredClientProfile::store_from_config("local", &proposal, &mut attempt);
    if writes < 2 {
        ensure!(
            attempt.injected && staged.is_err(),
            "expected write failure"
        );
    } else {
        let restored = staged?.to_client_config(&attempt)?;
        ensure!(
            restored.server.secret == proposal.server.secret,
            "active slot"
        );
        let scheduled = restored.auth.rotation.next.context("missing next slot")?;
        let expected = proposal.auth.rotation.next.context("missing proposal")?;
        ensure!(scheduled.secret == expected.secret, "next slot");
        // Simulate interruption before publishing the new metadata.
    }
    Ok(())
}

// The operator explicitly chooses to discard this attempt. This example
// retains only the selected revision. Check every retained revision in an
// application with history. Keep unprocessed receipts on deletion failure.
fn discard_attempt(saved: &mut Saved) -> Result<()> {
    let refs = saved.pending.as_mut().context("missing receipt")?;
    let active = &saved.selected.server.secret_ref;
    let next = saved.selected.auth.rotation.next.as_ref();
    for key in refs.iter() {
        ensure!(
            key != active && next.is_none_or(|n| &n.secret_ref != key),
            "credential still selected"
        );
    }
    while let Some(key) = refs.last() {
        saved.keys.delete_secret(key)?;
        refs.pop();
    }
    saved.pending = None;
    Ok(())
}

pub(super) fn exercise(original: ClientConfig) -> Result<ClientConfig> {
    let mut keys = InMemoryProfileSecretStore::new();
    let selected = StoredClientProfile::store_from_config("local", &original, &mut keys)?;
    let mut saved = Saved {
        selected,
        keys,
        pending: None,
    };
    // Fail on the active slot, the next slot, then after both writes.
    for writes in 0..=2 {
        interrupt(&mut saved, writes)?;
        // The old selection works before cleanup. A receipt can be empty.
        let restored = saved.selected.to_client_config(&saved.keys)?;
        ensure!(restored.server.secret == original.server.secret, "rollback");
        let before = original.auth.rotation.next.as_ref().map(|n| &n.secret);
        let after = restored.auth.rotation.next.as_ref().map(|n| &n.secret);
        ensure!(before == after, "scheduled credential changed");
        ensure!(
            restored.auth.rotation.next_credential_id == original.auth.rotation.next_credential_id,
            "scheduled reference changed"
        );
        let abandoned = saved.pending.clone().context("missing operation")?;
        ensure!(abandoned.len() == writes);
        // A separate, explicit discard is now safe for this attempt.
        discard_attempt(&mut saved)?;
        for key in abandoned {
            ensure!(saved.keys.get_secret(&key).is_err());
        }
    }
    // Use the actual recovered profile for the subsequent TCP and UDP cases.
    saved.selected.to_client_config(&saved.keys)
}
