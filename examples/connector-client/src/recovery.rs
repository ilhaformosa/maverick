//! Exercise the host's recovery decision using only private test data.
//! A fresh process can resume from the selection, test store and receipt.
//! The original YAML and any unselected proposal are deliberately absent.
use anyhow::{bail, ensure, Context, Result};
use maverick_sdk::{
    ClientConfig, ClientNextCredentialConfig, InMemoryProfileSecretStore, ProfileSecretRef,
    ProfileSecretStore, ProxyConnector, SecretString, StoredClientProfile,
};
use std::process::{Command, Stdio};

struct Saved {
    selected: StoredClientProfile,
    keys: InMemoryProfileSecretStore,
    pending: Option<Vec<ProfileSecretRef>>,
    uncertain: Option<ProfileSecretRef>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Stop {
    BeforeWrite(usize),
    LostConfirmation,
    BeforeSelection,
    AfterSelection,
}

// Record the intended reference before calling the backend. Only a
// confirmed write can move from "uncertain" to the discard list.
struct Attempt<'a> {
    keys: &'a mut InMemoryProfileSecretStore,
    written: &'a mut Vec<ProfileSecretRef>,
    uncertain: &'a mut Option<ProfileSecretRef>,
    stop: Stop,
    injected: bool,
}

impl ProfileSecretStore for Attempt<'_> {
    fn put_secret(&mut self, key: &ProfileSecretRef, value: &SecretString) -> Result<()> {
        if self.stop == Stop::BeforeWrite(self.written.len()) {
            self.injected = true;
            bail!("simulated write error")
        }
        // This memory store reports only absence on read failure.
        ensure!(
            self.keys.get_secret(key).is_err(),
            "reference already in use"
        );
        *self.uncertain = Some(key.clone());
        self.keys.put_secret(key, value)?;
        if self.stop == Stop::LostConfirmation && self.written.len() == 1 {
            self.injected = true;
            bail!("write took effect but acknowledgement was lost")
        }
        self.written
            .push(self.uncertain.take().context("missing intent")?);
        Ok(())
    }

    fn get_secret(&self, key: &ProfileSecretRef) -> Result<SecretString> {
        self.keys.get_secret(key)
    }

    fn delete_secret(&mut self, _: &ProfileSecretRef) -> Result<()> {
        bail!("staging cannot retire credentials")
    }
}

fn interrupt(saved: &mut Saved, stop: Stop) -> Result<()> {
    ensure!(saved.pending.is_none() && saved.uncertain.is_none());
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
        uncertain: &mut saved.uncertain,
        stop,
        injected: false,
    };
    let staged = StoredClientProfile::store_from_config("local", &proposal, &mut attempt);
    if stop != Stop::BeforeSelection {
        ensure!(
            attempt.injected && staged.is_err(),
            "expected write failure"
        );
        if stop == Stop::LostConfirmation {
            let key = attempt.uncertain.as_ref().context("missing intent")?;
            let next = proposal.auth.rotation.next.context("missing proposal")?;
            ensure!(attempt.get_secret(key)? == next.secret, "lost write");
        }
    } else {
        let staged = staged?;
        let restored = staged.to_client_config(&attempt)?;
        ensure!(
            restored.server.secret == proposal.server.secret,
            "active slot"
        );
        let scheduled = restored.auth.rotation.next.context("missing next slot")?;
        let expected = proposal.auth.rotation.next.context("missing proposal")?;
        ensure!(scheduled.secret == expected.secret, "next slot");
        // Model two retained revisions that share only the proposed scheduled
        // entry. Removing one revision must leave the other usable.
        let mut archived = saved.selected.clone();
        archived.auth.rotation = staged.auth.rotation;
        let mut renamed = archived.clone();
        renamed.profile_name = "renamed".into();
        let history = [archived, renamed];
        let receipt = saved.pending.clone();
        for retained in [&history[..], &history[1..]] {
            ensure!(discard_attempt(saved, retained, None).is_err());
            ensure!(saved.pending == receipt);
            let config = retained[0].to_client_config(&saved.keys)?;
            let next = config
                .auth
                .rotation
                .next
                .context("missing retained entry")?;
            ensure!(next.secret == expected.secret, "retained entry changed");
        }
        // Simulate interruption before publishing the new metadata.
    }
    Ok(())
}

// Check the entire receipt before the first removal. Keep unprocessed
// references on deletion failure. The host supplies all retained history.
fn discard_attempt(
    saved: &mut Saved,
    history: &[StoredClientProfile],
    refuse: Option<&ProfileSecretRef>,
) -> Result<()> {
    ensure!(saved.uncertain.is_none(), "unresolved credential write");
    let refs = saved.pending.as_mut().context("missing receipt")?;
    for profile in std::iter::once(&saved.selected).chain(history) {
        ensure!(
            !refs.contains(&profile.server.secret_ref)
                && profile
                    .auth
                    .rotation
                    .next
                    .as_ref()
                    .is_none_or(|n| !refs.contains(&n.secret_ref)),
            "credential still referenced"
        );
    }
    while let Some(key) = refs.last() {
        ensure!(Some(key) != refuse, "simulated deletion refusal");
        saved.keys.delete_secret(key)?;
        refs.pop();
    }
    saved.pending = None;
    Ok(())
}

// Only the synthetic two-slot fixture needs a second process. The private
// stdin pipe stands in for two separate persistent records. No credential
// goes into the profile JSON, command line, environment or a file.
fn restart(saved: &Saved) -> Result<()> {
    let next = saved
        .selected
        .auth
        .rotation
        .next
        .as_ref()
        .context("missing selected next slot")?;
    let pending = saved.pending.as_ref().context("missing receipt")?;
    let mut entries = Vec::new();
    for key in [&saved.selected.server.secret_ref, &next.secret_ref]
        .into_iter()
        .chain(pending)
        .chain(&saved.uncertain)
    {
        if !entries.iter().any(|(known, _)| *known == key) {
            entries.push((key, saved.keys.get_secret(key)?));
        }
    }
    let test_store: Vec<_> = entries
        .iter()
        .map(|(key, value)| (*key, value.expose_secret()))
        .collect();
    let mut child = Command::new(std::env::current_exe()?)
        .arg("--resume")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let sent = serde_json::to_writer(
        child.stdin.take().context("missing recovery pipe")?,
        &(&saved.selected, pending, &saved.uncertain, test_store),
    );
    let output = child.wait_with_output()?;
    sent?;
    ensure!(output.status.success(), "recovery process failed");
    ensure!(
        output.stdout == b"Recovered TCP h2 UDP h2_reliable OK\n" && output.stderr.is_empty(),
        "missing or unexpected recovery receipt"
    );
    Ok(())
}

type RecoveryInput = (
    StoredClientProfile,
    Vec<ProfileSecretRef>,
    Option<ProfileSecretRef>,
    Vec<(ProfileSecretRef, SecretString)>,
);

pub(super) async fn resume() -> Result<()> {
    let (selected, pending, uncertain, entries): RecoveryInput =
        serde_json::from_reader(std::io::stdin().lock())?;
    let mut keys = InMemoryProfileSecretStore::new();
    for (key, secret) in entries {
        keys.put_secret(&key, &secret)?;
    }
    let before = selected.to_client_config(&keys)?;
    ensure!(before.auth.rotation.next.is_some());
    let mut saved = Saved {
        selected,
        keys,
        pending: Some(pending),
        uncertain,
    };
    finish(&mut saved)?;
    let recovered = check_selection(&saved, &before)?;
    super::check_endpoint(&recovered)?;
    let connector = ProxyConnector::new(recovered)?;
    let tcp = super::tcp(&connector).await?;
    let udp = super::udp(&connector).await?;
    connector.close();
    println!("Recovered TCP {} UDP {} OK", tcp.as_str(), udp.as_str());
    Ok(())
}

fn check_selection(saved: &Saved, original: &ClientConfig) -> Result<ClientConfig> {
    let restored = saved.selected.to_client_config(&saved.keys)?;
    ensure!(restored.server.secret == original.server.secret, "rollback");
    let before = original.auth.rotation.next.as_ref().map(|n| &n.secret);
    let after = restored.auth.rotation.next.as_ref().map(|n| &n.secret);
    ensure!(before == after, "scheduled credential changed");
    ensure!(
        restored.auth.rotation.next_credential_id == original.auth.rotation.next_credential_id,
        "scheduled reference changed"
    );
    Ok(restored)
}

fn finish(saved: &mut Saved) -> Result<()> {
    let receipt = saved.pending.clone().context("missing operation")?;
    if receipt.first() == Some(&saved.selected.server.secret_ref) {
        // The selected metadata was committed before the writer could
        // retire its receipt. Verify both slots before clearing only the
        // operation record. Never delete the selected credentials.
        let next = saved
            .selected
            .auth
            .rotation
            .next
            .as_ref()
            .context("missing next slot")?;
        ensure!(saved.uncertain.is_none() && receipt.len() == 2 && receipt[1] == next.secret_ref);
        saved.selected.to_client_config(&saved.keys)?;
        ensure!(discard_attempt(saved, &[], None).is_err());
        ensure!(saved.pending.as_ref() == Some(&receipt));
        saved.pending = None;
    } else if let Some(key) = saved.uncertain.clone() {
        // Presence alone cannot establish who wrote this entry. Preserve
        // both the unresolved intent and the earlier confirmed reference.
        ensure!(discard_attempt(saved, &[], None).is_err());
        ensure!(saved.uncertain.as_ref() == Some(&key));
        ensure!(saved.pending.as_ref() == Some(&receipt));
        saved.keys.get_secret(&key)?;
        for key in receipt {
            saved.keys.get_secret(&key)?;
        }
    } else {
        discard_attempt(saved, &[], None)?;
        ensure!(saved.pending.is_none());
        for key in receipt {
            ensure!(saved.keys.get_secret(&key).is_err());
        }
    }
    Ok(())
}

pub(super) fn exercise(original: ClientConfig) -> Result<ClientConfig> {
    let mut keys = InMemoryProfileSecretStore::new();
    let mut written = Vec::new();
    let mut uncertain = None;
    let selected = StoredClientProfile::store_from_config(
        "local",
        &original,
        &mut Attempt {
            keys: &mut keys,
            written: &mut written,
            uncertain: &mut uncertain,
            stop: Stop::AfterSelection,
            injected: false,
        },
    )?;
    ensure!(uncertain.is_none());
    let mut saved = Saved {
        selected,
        keys,
        pending: None,
        uncertain: None,
    };
    // Only the browser H2 case receives two selected credentials from the driver.
    let two_slots = cfg!(all(feature = "browser", not(feature = "h3")));
    let mut completed = 0;
    if two_slots {
        // Restart just after selecting the new metadata, with both
        // confirmed writes still present in the operation record.
        ensure!(written.len() == 2);
        saved.pending = Some(written);
        restart(&saved)?;
        completed += 1;
        finish(&mut saved)?;
        ensure!(saved.pending.is_none());
        check_selection(&saved, &original)?;
    }
    for (stop, confirmed) in [
        (Stop::BeforeWrite(0), 0),
        (Stop::BeforeWrite(1), 1),
        (Stop::BeforeSelection, 2),
        (Stop::LostConfirmation, 1),
    ] {
        interrupt(&mut saved, stop)?;
        check_selection(&saved, &original)?;
        let receipt = saved.pending.clone().context("missing operation")?;
        ensure!(receipt.len() == confirmed);
        ensure!(saved.uncertain.is_some() == (stop == Stop::LostConfirmation));
        if stop == Stop::BeforeSelection {
            // The scheduled entry is retired, then the active removal fails.
            ensure!(discard_attempt(&mut saved, &[], Some(&receipt[0])).is_err());
            ensure!(saved.pending.as_deref() == Some(&receipt[..1]));
            ensure!(saved.keys.get_secret(&receipt[1]).is_err());
            saved.keys.get_secret(&receipt[0])?;
        }
        if two_slots {
            restart(&saved)?;
            completed += 1;
        }
        finish(&mut saved)?;
        check_selection(&saved, &original)?;
    }
    ensure!(completed == if two_slots { 5 } else { 0 });
    // The parent independently checks and uses its own copy of the selection.
    saved.selected.to_client_config(&saved.keys)
}
