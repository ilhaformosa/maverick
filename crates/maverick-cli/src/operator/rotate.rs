//! A rotation writes separate candidates. The previous key is accepted
//! only by the overlap server. No client has to keep the previous secret.
use super::*;
use maverick_core::{
    config::{PreviousCredentialConfig, UserCredentialRotationConfig},
    SecretString,
};
use maverick_server::users::UserStore;

#[derive(Debug, clap::Args)]
pub(crate) struct Rotate {
    #[arg(long)]
    server: PathBuf,
    /// Limit the original dry run to this user.
    #[arg(long, requires = "dry_run")]
    user: Option<String>,
    #[arg(long, conflicts_with = "prepare")]
    dry_run: bool,
    /// Write private replacements to a new directory, leaving all originals intact.
    #[arg(long, requires = "client", value_name = "NEW_DIRECTORY")]
    prepare: Option<PathBuf>,
    /// Write a replacement handoff and a server excluding the old key. No running access is revoked.
    #[arg(long, requires = "prepare", conflicts_with_all = ["not_before", "not_after"])]
    no_overlap: bool,
    /// Active matching client. The credential selects the server user.
    #[arg(long, requires = "prepare")]
    client: Option<PathBuf>,
    /// First whole second of previous-credential acceptance (RFC3339).
    #[arg(long, requires = "prepare")]
    not_before: Option<String>,
    /// Exclusive end of previous-credential acceptance (RFC3339).
    #[arg(long, requires = "prepare")]
    not_after: Option<String>,
}

impl Rotate {
    pub(crate) fn run(self) -> Result<()> {
        if self.dry_run {
            return crate::inspect_rotation(&self.server, self.user.as_deref());
        }
        let output = self
            .prepare
            .context("choose --dry-run or --prepare with a client")?;
        let (from, window) = if self.no_overlap {
            (OffsetDateTime::now_utc(), None)
        } else {
            let start = self
                .not_before
                .context("supply --not-before and --not-after or use --no-overlap")?;
            let end = self.not_after.context("supply --not-after")?;
            let from = crate::parse_rotation_timestamp(&start)?;
            let until = crate::parse_rotation_timestamp(&end)?;
            ensure!(
                from.nanosecond() == 0
                    && until.nanosecond() == 0
                    && from < until
                    && until > OffsetDateTime::now_utc(),
                "use an ordered whole-second overlap with a future end"
            );
            (from, Some((start, end, until)))
        };
        let (server_yaml, server) = read_server(&self.server)?;
        let (client_yaml, client) = read_client(&self.client.context("supply --client")?)?;
        ensure!(
            client.auth.rotation.next.is_none()
                && client.auth.rotation.next_credential_id.is_none(),
            "resolve the client's existing rotation before preparing another"
        );
        let index = server
            .users
            .iter()
            .position(|u| {
                u.enabled && u.id == client.server.credential_id && u.secret == client.server.secret
            })
            .context("supply the active client of an enabled user")?;
        ensure!(
            server.users[index]
                .rotation
                .as_ref()
                .is_none_or(|r| r.previous.is_empty() && r.next.is_none()),
            "resolve the selected user's existing rotation before preparing another"
        );
        ensure_outside_public(&server, &output)?;
        preflight(&server, from)?;
        pair(&server, &client, from)?;
        let mut c = editable(&client_yaml)?;
        let mut s = editable(&server_yaml)?;

        let id = format!("u_{}", crate::random_id());
        let secret = SecretString::generate();
        let old = &server.users[index];
        let mut replacement = client.clone();
        replacement.server.credential_id = id.clone();
        replacement.server.secret = secret.clone();
        c["server"]["credential_id"] = json!(id);
        c["server"]["secret"] = json!(secret.expose_secret());
        let mut retirement = server.clone();
        retirement.users[index].id = id.clone();
        retirement.users[index].secret = secret.clone();
        s["users"][index]["id"] = json!(id);
        s["users"][index]["secret"] = json!(secret.expose_secret());
        let retired = render_server(&s, &retirement)?;
        ensure!(
            UserStore::new(&retirement.users)
                .map_err(|_| anyhow!("invalid retirement"))?
                .get(&old.id)
                .is_none(),
            "retired user is still active"
        );
        ensure!(
            UserStore::new(&server.users)
                .map_err(|_| anyhow!("invalid original"))?
                .lookup_secret(&id, from.unix_timestamp())
                .is_none(),
            "replacement already accepted by the original"
        );
        let write_replacement = || -> Result<()> {
            create_output(&output)?;
            handoff(&output, &serde_json::to_string_pretty(&c)?, &replacement)?;
            write(&output, "retired.yaml", &retired)
        };
        let Some((start, end, until)) = window else {
            // A unique ID does not guarantee a unique secret. A candidate
            // for emergency use must exclude the exposed value entirely.
            ensure!(
                retirement.users.iter().all(|user| {
                    user.secret != old.secret
                        && user.rotation.as_ref().is_none_or(|schedule| {
                            schedule.previous.iter().all(|key| key.secret != old.secret)
                        })
                }),
                "the exposed credential is also used by another account. Keep the service stopped. Follow the shared credential recovery steps in docs/OPERATOR.md before preparing any replacement"
            );
            pair(&retirement, &replacement, from)?;
            write_replacement()?;
            write(
                &output,
                "RECOVERY.txt",
                "No overlap. These files alone change no running access.
Stop affected services and close existing sessions. Keep them stopped until safe to restart.
Check retired.yaml with the new client from the original service working directory.
Check that the old credential is excluded. A file or certificate error cannot prove retirement.
Install only a checked configuration excluding exposed access. Confirm the old sessions ended.
Never restore an exposed credential. An older executable still needs the safe configuration.
Verify the recipient independently and deliver only the private client directory.
Check a fresh connection and reply. If verification fails, stop and issue fresh access.
",
            )?;
            println!("Prepared a replacement without overlap. Nothing deployed or revoked. Stop affected services, close sessions and read RECOVERY.txt privately.");
            return Ok(());
        };
        let mut overlap = retirement.clone();
        let previous = PreviousCredentialConfig {
            id: old.id.clone(),
            secret: old.secret.clone(),
            not_before: start.clone(),
            not_after: end.clone(),
        };
        overlap.users[index].rotation = Some(UserCredentialRotationConfig {
            previous: vec![previous],
            next: None,
        });
        s["users"][index]["rotation"] = json!({"previous":[{
            "id":old.id,"secret":old.secret.expose_secret(),"not_before":start,"not_after":end
        }]});
        let transition = render_server(&s, &overlap)?;

        // Check the original, both credentials at cutover, exact retirement,
        // and the replacement after retirement. Keep credentials out of output.
        check_config::compare(&client, &overlap, Some(from), false)?;
        check_config::compare(&replacement, &overlap, Some(from), false)?;
        let users = UserStore::new(&overlap.users).map_err(|_| anyhow!("invalid overlap"))?;
        ensure!(
            users
                .lookup_secret(&old.id, from.unix_timestamp() - 1)
                .is_none()
                && users
                    .lookup_secret(&old.id, until.unix_timestamp() - 1)
                    .is_some()
                && users
                    .lookup_secret(&old.id, until.unix_timestamp())
                    .is_none(),
            "unexpected previous-credential window"
        );
        println!("Checking the replacement at the exclusive end of the previous key window.");
        // A terminating intermediary can leave the offered server chain
        // outside the identity check. Inspect all offered dates again.
        preflight(&retirement, until)?;
        pair(&retirement, &replacement, until)?;
        write_replacement()?;
        write(&output, "overlap.yaml", &transition)?;
        write(&output,"RECOVERY.txt",&format!("Keep the original working server, client, TLS files and any CAs together in a protected backup.
Use the original server working directory for both candidates. Recheck each pair there.
Install overlap.yaml only during [{start}, {end}). The replacement is active immediately on installation.
Deliver only the private client directory. Test a new connection and a real reply before retirement.
At {end} the previous key stops opening new sessions. Install retired.yaml and restart to close old sessions.
To undo a routine update, stop both programs and restore the matching original set only if still authorized.
If any secret is exposed, do not re-enable it. Issue a fresh credential instead.
No file was deployed. Certificate renewal, service restarts and client delivery are separate decisions.
"))?;
        println!("Checked original, overlap, exclusive end, retirement and recovery offline. Read RECOVERY.txt privately. Nothing deployed.");
        Ok(())
    }
}

// Only edit an actual v1 document. Validate both rendered candidates.
fn editable(yaml: &str) -> Result<Value> {
    let data =
        material::document(yaml).map_err(|_| anyhow!("cannot preserve this YAML document"))?;
    ensure!(data["version"] == 1, "prepare requires version 1 YAML");
    Ok(data)
}

fn render_server(document: &Value, expected: &ServerConfig) -> Result<String> {
    let yaml = serde_json::to_string_pretty(document)?;
    let parsed = ServerConfig::from_yaml_str(&yaml)
        .map_err(|_| anyhow!("replacement server configuration rejected"))?;
    // Serialization redacts active and previous secrets. Check both directly.
    ensure!(
        serde_json::to_value(&parsed)? == serde_json::to_value(expected)?
            && parsed
                .users
                .iter()
                .zip(&expected.users)
                .all(|(a, b)| a.secret == b.secret
                    && a.rotation
                        .iter()
                        .flat_map(|r| &r.previous)
                        .zip(b.rotation.iter().flat_map(|r| &r.previous))
                        .all(|(x, y)| x.secret == y.secret)),
        "rotation would change unrelated server settings"
    );
    Ok(yaml)
}
