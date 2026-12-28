//! Exercise the host's recovery decision using only private test data.
//! A fresh process can resume from the selection, test store and receipt.
//! The original YAML and any unselected proposal are deliberately absent.
use anyhow::{bail, ensure, Context, Result};
use maverick_sdk::{
    ClientConfig, ClientNextCredentialConfig, InMemoryProfileSecretStore, ProfileSecretRef,
    ProfileSecretStore, ProxyConnector, SecretString, StoredClientProfile,
};
use std::{
    fs::{self, File},
    io::Write,
    path::Path,
};

struct Saved {
    selected: StoredClientProfile,
    history: Vec<StoredClientProfile>,
    keys: TestStore,
    pending: Option<Vec<ProfileSecretRef>>,
    uncertain: Option<ProfileSecretRef>,
}

#[derive(Default)]
struct TestStore {
    keys: InMemoryProfileSecretStore,
    // Record actual backend mutations separately from the host's receipt.
    live: Vec<ProfileSecretRef>,
    denied: Option<ProfileSecretRef>,
}

impl ProfileSecretStore for TestStore {
    fn put_secret(&mut self, key: &ProfileSecretRef, value: &SecretString) -> Result<()> {
        ensure!(!self.live.contains(key), "reference already in use");
        self.keys.put_secret(key, value)?;
        self.live.push(key.clone());
        Ok(())
    }

    fn get_secret(&self, key: &ProfileSecretRef) -> Result<SecretString> {
        if self.denied.as_ref() == Some(key) {
            return Err(std::io::Error::from(std::io::ErrorKind::PermissionDenied).into());
        }
        self.keys.get_secret(key)
    }

    fn delete_secret(&mut self, key: &ProfileSecretRef) -> Result<()> {
        self.keys.delete_secret(key)?;
        self.live.retain(|entry| entry != key);
        Ok(())
    }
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
    keys: &'a mut TestStore,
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

fn interrupt(saved: &mut Saved, stop: Stop, proposal: &ClientConfig) -> Result<()> {
    ensure!(saved.pending.is_none() && saved.uncertain.is_none());
    let mut attempt = Attempt {
        keys: &mut saved.keys,
        written: saved.pending.insert(Vec::new()),
        uncertain: &mut saved.uncertain,
        stop,
        injected: false,
    };
    let staged = StoredClientProfile::store_from_config("local", proposal, &mut attempt);
    if stop != Stop::BeforeSelection {
        ensure!(
            attempt.injected && staged.is_err(),
            "expected write failure"
        );
        if stop == Stop::LostConfirmation {
            let key = attempt.uncertain.as_ref().context("missing intent")?;
            let next = proposal
                .auth
                .rotation
                .next
                .as_ref()
                .context("missing proposal")?;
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
        let expected = proposal
            .auth
            .rotation
            .next
            .as_ref()
            .context("missing proposal")?;
        ensure!(scheduled.secret == expected.secret, "next slot");
        // Model two retained revisions that share only the proposed scheduled
        // entry. Removing one revision must leave the other usable.
        let mut archived = saved.selected.clone();
        archived.auth.rotation = staged.auth.rotation;
        let mut renamed = archived.clone();
        renamed.profile_name = "renamed".into();
        saved.history = vec![archived, renamed];
        // Simulate interruption before publishing the new metadata.
    }
    Ok(())
}

// Check the entire receipt before the first removal. Keep unprocessed
// references on deletion failure. The host supplies all retained history.
fn discard_attempt(saved: &mut Saved, refuse: Option<&ProfileSecretRef>) -> Result<()> {
    ensure!(saved.uncertain.is_none(), "unresolved credential write");
    let refs = saved.pending.as_mut().context("missing receipt")?;
    for profile in std::iter::once(&saved.selected).chain(&saved.history) {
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

fn check_history(saved: &mut Saved) -> Result<()> {
    let receipt = saved.pending.clone().context("missing receipt")?;
    ensure!(receipt.len() == 2 && saved.history.len() == 2);
    let scheduled = saved.keys.get_secret(&receipt[1])?;
    for remaining in [2, 1] {
        ensure!(saved.history.len() == remaining);
        ensure!(discard_attempt(saved, None).is_err());
        ensure!(saved.pending.as_ref() == Some(&receipt));
        saved.keys.get_secret(&receipt[0])?;
        let config = saved.history[0].to_client_config(&saved.keys)?;
        let next = config.auth.rotation.next.context("missing shared entry")?;
        ensure!(next.secret == scheduled, "retained entry changed");
        // Only the fixture owner can release a historical reference.
        saved.history.pop();
    }
    Ok(())
}

// Save only references and slot numbers. The test driver retains the
// actual values across process exit, independently of all three records.
fn checkpoint(saved: &Saved, case: &str, slots: &[&SecretString]) -> Result<()> {
    let dir = Path::new("recovery").join(case);
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(&dir)?;
    let mut store = Vec::new();
    for key in &saved.keys.live {
        let value = saved.keys.get_secret(key)?;
        let slot = slots
            .iter()
            .position(|entry| **entry == value)
            .context("unexpected stored value")?;
        store.push((key, slot));
    }
    let pending = saved.pending.as_ref().context("missing receipt")?;
    let index = serde_json::to_vec(&(&saved.selected, &saved.history))?;
    let receipt = serde_json::to_vec(&(pending, &saved.uncertain))?;
    let vault = serde_json::to_vec(&store)?;
    for (name, data) in [("selected", index), ("receipt", receipt), ("store", vault)] {
        let text = std::str::from_utf8(&data)?;
        for slot in slots {
            ensure!(
                !text.contains(slot.expose_secret()),
                "private value in metadata"
            );
        }
        let mut options = File::options();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(dir.join(name))?;
        file.write_all(&data)?;
        file.sync_all()?;
    }
    Ok(())
}

// Compare the recovered selection and intent to the backend's original
// writes, never the other way round. Cases are chosen by the driver.
fn check_records(case: &str, saved: &Saved) -> Result<()> {
    let refs = &saved.keys.live;
    let expected = match case {
        "committed" | "shared" | "unselected" | "unconfirmed" => 4,
        "partial" | "cleanup" => 3,
        "before" => 2,
        _ => bail!("unknown checkpoint"),
    };
    ensure!(refs.len() == expected);
    let matches = |profile: &StoredClientProfile, active: usize, scheduled: usize| {
        profile.server.secret_ref == refs[active]
            && profile
                .auth
                .rotation
                .next
                .as_ref()
                .is_some_and(|slot| slot.secret_ref == refs[scheduled])
    };
    if case == "committed" {
        ensure!(matches(&saved.selected, 2, 3));
        ensure!(saved.history.len() == 1 && matches(&saved.history[0], 0, 1));
    } else {
        ensure!(matches(&saved.selected, 0, 1));
        if case == "shared" {
            ensure!(saved.history.len() == 2 && saved.history.iter().all(|p| matches(p, 0, 3)));
        } else {
            ensure!(saved.history.is_empty());
        }
    }
    let confirmed = if case == "unconfirmed" {
        ensure!(saved.uncertain.as_ref() == Some(&refs[3]));
        &refs[2..3]
    } else {
        ensure!(saved.uncertain.is_none());
        &refs[2..]
    };
    ensure!(saved.pending.as_deref() == Some(confirmed));
    Ok(())
}

pub(super) async fn resume() -> Result<()> {
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(5);
    let (selected, history): (StoredClientProfile, Vec<StoredClientProfile>) =
        serde_json::from_reader(File::open("selected")?)?;
    let (pending, uncertain): (Vec<ProfileSecretRef>, Option<ProfileSecretRef>) =
        serde_json::from_reader(File::open("receipt")?)?;
    let (case, entries): (String, Vec<(ProfileSecretRef, SecretString)>) =
        serde_json::from_reader(std::io::stdin().lock())?;
    let mut keys = TestStore::default();
    for (key, secret) in &entries {
        keys.put_secret(key, secret)?;
    }
    let next = selected
        .auth
        .rotation
        .next
        .as_ref()
        .context("missing scheduled reference")?;
    let slots = [selected.server.secret_ref.clone(), next.secret_ref.clone()];
    let mut saved = Saved {
        selected,
        history,
        keys,
        pending: Some(pending),
        uncertain,
    };
    if check_records(&case, &saved).is_err() {
        // Only this fixed refusal can satisfy the negative control.
        eprintln!("Recovery record mismatch");
        bail!("inconsistent recovery input");
    }
    // Denial of either selected slot must stop cleanup before any removal.
    for key in slots {
        saved.keys.denied = Some(key);
        let receipt = saved.pending.clone();
        let intent = saved.uncertain.clone();
        let error = finish(&mut saved).err().context("accepted denied access")?;
        ensure!(error
            .downcast_ref::<std::io::Error>()
            .is_some_and(|e| e.kind() == std::io::ErrorKind::PermissionDenied));
        ensure!(saved.pending == receipt && saved.uncertain == intent);
        saved.keys.denied = None;
        for (key, expected) in &entries {
            ensure!(saved.keys.get_secret(key)? == *expected);
        }
    }
    let before = saved.selected.to_client_config(&saved.keys)?;
    let active = if case == "committed" { 2 } else { 0 };
    let next = before
        .auth
        .rotation
        .next
        .as_ref()
        .context("missing future credential")?;
    ensure!(before.server.secret == entries[active].1);
    ensure!(next.secret == entries[active + 1].1 && next.id == "retained");
    if case == "shared" {
        check_history(&mut saved)?;
    } else {
        finish(&mut saved)?;
    }
    let retained = matches!(case.as_str(), "committed" | "shared" | "unconfirmed");
    let keep = if retained { entries.len() } else { 2 };
    ensure!(saved.keys.live.len() == keep);
    for (key, expected) in &entries[..keep] {
        ensure!(saved.keys.get_secret(key)? == *expected);
    }
    let recovered = check_selection(&saved, &before)?;
    super::check_endpoint(&recovered)?;
    let connector = ProxyConnector::new(recovered)?;
    let (tcp, udp) = super::with_shutdown(
        deadline,
        async { Ok((super::tcp(&connector).await?, super::udp(&connector).await?)) },
        connector.close_and_wait(super::CLOSE_TIMEOUT),
    )
    .await?;
    writeln!(
        std::io::stdout(),
        "Recovered TCP {} UDP {} OK",
        tcp.as_str(),
        udp.as_str()
    )?;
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
    saved.selected.to_client_config(&saved.keys)?;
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
        ensure!(discard_attempt(saved, None).is_err());
        ensure!(saved.pending.as_ref() == Some(&receipt));
        saved.pending = None;
    } else if let Some(key) = saved.uncertain.clone() {
        // Presence alone cannot establish who wrote this entry. Preserve
        // both the unresolved intent and the earlier confirmed reference.
        ensure!(discard_attempt(saved, None).is_err());
        ensure!(saved.uncertain.as_ref() == Some(&key));
        ensure!(saved.pending.as_ref() == Some(&receipt));
        saved.keys.get_secret(&key)?;
        for key in receipt {
            saved.keys.get_secret(&key)?;
        }
    } else {
        discard_attempt(saved, None)?;
        ensure!(saved.pending.is_none());
        for key in receipt {
            ensure!(saved.keys.get_secret(&key).is_err());
        }
    }
    Ok(())
}

fn initial(original: &ClientConfig, previous: Option<&ClientConfig>) -> Result<Saved> {
    let mut keys = TestStore::default();
    let mut history = Vec::new();
    if let Some(old) = previous {
        history.push(StoredClientProfile::store_from_config(
            "local", old, &mut keys,
        )?);
    }
    let mut written = Vec::new();
    let mut uncertain = None;
    let selected = StoredClientProfile::store_from_config(
        "local",
        original,
        &mut Attempt {
            keys: &mut keys,
            written: &mut written,
            uncertain: &mut uncertain,
            stop: Stop::AfterSelection,
            injected: false,
        },
    )?;
    ensure!(uncertain.is_none());
    let saved = Saved {
        selected,
        history,
        keys,
        pending: previous.map(|_| written),
        uncertain,
    };
    check_selection(&saved, original)?;
    Ok(saved)
}

pub(super) fn exercise(
    original: ClientConfig,
    alternate: Option<[SecretString; 2]>,
) -> Result<ClientConfig> {
    let fixture = alternate.is_some();
    let [active, scheduled] =
        alternate.unwrap_or_else(|| std::array::from_fn(|_| SecretString::generate()));
    let mut proposal = original.clone();
    proposal.server.secret = active.clone();
    let id = if original.server.credential_id == "scheduled" {
        "scheduled-alternate"
    } else {
        "scheduled"
    };
    proposal.auth.rotation.next_credential_id = Some(id.into());
    proposal.auth.rotation.next = Some(ClientNextCredentialConfig {
        id: id.into(),
        secret: scheduled.clone(),
        not_before: "2100-01-01T00:00:00Z".into(),
    });
    // Direct invocations stay in memory. The driver supplies the isolated
    // directory and private test credentials only for the two-slot case.
    let save = |saved: &Saved, case: &str| -> Result<()> {
        if fixture {
            let next = original
                .auth
                .rotation
                .next
                .as_ref()
                .context("missing second slot")?;
            checkpoint(
                saved,
                case,
                &[&original.server.secret, &next.secret, &active, &scheduled],
            )?;
        }
        Ok(())
    };
    if fixture {
        // Here the old revision is unusable and the newly committed one
        // can authenticate. All other cases have the opposite ordering.
        let mut committed = initial(&original, Some(&proposal))?;
        save(&committed, "committed")?;
        finish(&mut committed)?;
        ensure!(committed.pending.is_none());
        check_selection(&committed, &original)?;
    }
    let mut saved = initial(&original, None)?;
    for (stop, confirmed, case) in [
        (Stop::BeforeWrite(0), 0, "before"),
        (Stop::BeforeWrite(1), 1, "partial"),
        (Stop::BeforeSelection, 2, "cleanup"),
        (Stop::LostConfirmation, 1, "unconfirmed"),
    ] {
        interrupt(&mut saved, stop, &proposal)?;
        check_selection(&saved, &original)?;
        let receipt = saved.pending.clone().context("missing operation")?;
        ensure!(receipt.len() == confirmed);
        ensure!(saved.uncertain.is_some() == (stop == Stop::LostConfirmation));
        if stop == Stop::BeforeSelection {
            save(&saved, "shared")?;
            check_history(&mut saved)?;
            save(&saved, "unselected")?;
            // The scheduled entry is retired, then the active removal fails.
            ensure!(discard_attempt(&mut saved, Some(&receipt[0])).is_err());
            ensure!(saved.pending.as_deref() == Some(&receipt[..1]));
            ensure!(saved.keys.get_secret(&receipt[1]).is_err());
            saved.keys.get_secret(&receipt[0])?;
        }
        save(&saved, case)?;
        finish(&mut saved)?;
        check_selection(&saved, &original)?;
    }
    saved.selected.to_client_config(&saved.keys)
}
