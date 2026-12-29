//! Existing local inventories and dry runs. Keep their CLI output stable.
use crate::{parse_rotation_timestamp, warn_if_config_permissions_loose};
use anyhow::{Context, Result};
use maverick_core::{util::redact_id, ClientConfig, ServerConfig};
use std::{fs, io::Write, path::Path};
use time::OffsetDateTime;

pub(crate) fn key_inventory(path: &Path, kind: &str) -> Result<()> {
    warn_if_config_permissions_loose(path)?;
    let input = fs::read_to_string(path).with_context(|| format!("read {}", path.display()))?;
    let report = key_inventory_report(kind, &input)?;
    let mut out = std::io::stdout().lock();
    writeln!(out, "key-inventory")?;
    writeln!(out, "kind: {kind}")?;
    writeln!(out, "config: {}", path.display())?;
    for item in report {
        writeln!(out, "{item}")?;
    }
    Ok(())
}

pub(crate) fn key_inventory_report(kind: &str, input: &str) -> Result<Vec<String>> {
    match kind {
        "client" => {
            let cfg = ClientConfig::from_yaml_str(input)?;
            let outer_pin = if cfg.server.cert_pin.is_some() {
                "configured"
            } else {
                "absent"
            };
            let origin_pin = if cfg.advanced.end_to_end.is_some() {
                "configured"
            } else {
                "not applicable"
            };
            Ok(vec![
                format!("credential_id: {}", redact_id(&cfg.server.credential_id)),
                "credential_secret: [REDACTED]".into(),
                format!("cert_pin: {outer_pin}"),
                format!("outer_cert_pin: {outer_pin}"),
                format!("origin_cert_pin: {origin_pin}"),
                format!(
                    "auth_v2: {}",
                    if cfg.auth.v2.enabled {
                        "enabled"
                    } else {
                        "disabled"
                    }
                ),
                format!(
                    "rotation_active_epoch: {}",
                    cfg.auth
                        .rotation
                        .active_epoch
                        .as_deref()
                        .unwrap_or("absent")
                ),
                format!(
                    "rotation_next_credential_id: {}",
                    cfg.auth
                        .rotation
                        .next_credential_id
                        .as_deref()
                        .map(redact_id)
                        .unwrap_or_else(|| "absent".into())
                ),
                format!("rotation_auto_switch: {}", cfg.auth.rotation.auto_switch),
                format!(
                    "rotation_next_secret: {}",
                    if cfg.auth.rotation.next.is_some() {
                        "[REDACTED]"
                    } else {
                        "absent"
                    }
                ),
            ])
        }
        "server" => {
            let cfg = ServerConfig::from_yaml_str(input)?;
            let mut report = vec![
                "tls_certificate: configured".into(),
                "tls_private_key: configured".into(),
                format!("user_count: {}", cfg.users.len()),
                format!(
                    "auth_v2: {}",
                    if cfg.auth.v2.enabled {
                        "enabled"
                    } else {
                        "disabled"
                    }
                ),
            ];
            for user in cfg.users {
                let previous_count = user
                    .rotation
                    .as_ref()
                    .map(|rotation| rotation.previous.len())
                    .unwrap_or(0);
                let next = user
                    .rotation
                    .as_ref()
                    .and_then(|rotation| rotation.next.as_ref())
                    .map(|next| redact_id(&next.id))
                    .unwrap_or_else(|| "absent".into());
                report.push(format!(
                    "user: {} enabled={} active_secret=[REDACTED] previous_credentials={} next_credential_id={}",
                    redact_id(&user.id),
                    user.enabled,
                    previous_count,
                    next
                ));
                if let Some(rotation) = user.rotation {
                    for previous in rotation.previous {
                        report.push(format!(
                            "previous_credential: {} window={}..{} secret=[REDACTED]",
                            redact_id(&previous.id),
                            previous.not_before,
                            previous.not_after
                        ));
                    }
                }
            }
            Ok(report)
        }
        _ => anyhow::bail!("kind must be client or server"),
    }
}

pub(crate) fn inspect_rotation(path: &Path, user: Option<&str>) -> Result<()> {
    warn_if_config_permissions_loose(path)?;
    let input = fs::read_to_string(path).with_context(|| format!("read {}", path.display()))?;
    let cfg = ServerConfig::from_yaml_str(&input)?;
    let report = rotation_lint_report(&cfg, user, OffsetDateTime::now_utc())?;
    let mut out = std::io::stdout().lock();
    writeln!(out, "rotate-credential dry-run")?;
    writeln!(out, "server: {}", path.display())?;
    if let Some(user_id) = user {
        writeln!(out, "user: {}", redact_id(user_id))?;
    }
    for item in report {
        writeln!(out, "{item}")?;
    }
    Ok(())
}

pub(crate) fn rotation_lint_report(
    cfg: &ServerConfig,
    requested_user: Option<&str>,
    now: OffsetDateTime,
) -> Result<Vec<String>> {
    let users = if let Some(user_id) = requested_user {
        let matched: Vec<_> = cfg.users.iter().filter(|user| user.id == user_id).collect();
        anyhow::ensure!(
            !matched.is_empty(),
            "user not found: {}",
            redact_id(user_id)
        );
        matched
    } else {
        cfg.users.iter().collect()
    };

    let now = now.unix_timestamp();
    let mut fractional = false;
    let mut warnings = 0usize;
    let mut report = Vec::new();
    for user in users {
        let Some(rotation) = &user.rotation else {
            report.push(format!(
                "user: {} enabled={} rotation=absent",
                redact_id(&user.id),
                user.enabled
            ));
            continue;
        };

        let next_id = rotation
            .next
            .as_ref()
            .map(|next| redact_id(&next.id))
            .unwrap_or_else(|| "absent".into());
        report.push(format!(
            "user: {} enabled={} previous_credentials={} next_credential_id={}",
            redact_id(&user.id),
            user.enabled,
            rotation.previous.len(),
            next_id
        ));
        if !user.enabled {
            warnings += 1;
            report.push(format!(
                "warning: disabled_user_has_rotation_state user={}",
                redact_id(&user.id)
            ));
            report.push("This account is disabled. Window states describe timing only. Neither an overlap nor a promotion reminder permits login.".into());
        }

        for previous in &rotation.previous {
            let not_before = parse_rotation_timestamp(&previous.not_before)?;
            let not_after = parse_rotation_timestamp(&previous.not_after)?;
            fractional |= not_before.nanosecond() != 0 || not_after.nanosecond() != 0;
            let start = not_before.unix_timestamp();
            let end = not_after.unix_timestamp();
            let state = if start == end {
                warnings += 1;
                "empty_window"
            } else if now < start {
                "pending"
            } else if now >= end {
                warnings += 1;
                "expired"
            } else {
                "active_overlap"
            };
            report.push(format!(
                "previous_credential: {} state={} window={}..{} secret=[REDACTED]",
                redact_id(&previous.id),
                state,
                previous.not_before,
                previous.not_after
            ));
            if state == "empty_window" {
                report.push(format!(
                    "warning: previous_credential_empty_window user={} credential={} no login second in this window",
                    redact_id(&user.id),
                    redact_id(&previous.id)
                ));
            } else if state == "expired" {
                report.push(format!(
                    "warning: previous_credential_expired user={} credential={} not_after={}",
                    redact_id(&user.id),
                    redact_id(&previous.id),
                    previous.not_after
                ));
            }
        }

        if let Some(next) = &rotation.next {
            let not_before = parse_rotation_timestamp(&next.not_before)?;
            fractional |= not_before.nanosecond() != 0;
            let state = if now >= not_before.unix_timestamp() {
                warnings += 1;
                "ready_for_promotion"
            } else {
                "scheduled"
            };
            report.push(format!(
                "next_credential: {} state={} not_before={} secret_material=operator_supplied",
                redact_id(&next.id),
                state,
                next.not_before
            ));
            if state == "ready_for_promotion" {
                report.push(format!(
                    "warning: next_credential_ready_for_promotion user={} credential={} not_before={}",
                    redact_id(&user.id),
                    redact_id(&next.id),
                    next.not_before
                ));
            }
        } else {
            report.push("next_credential: absent".into());
        }
    }
    if fractional {
        report.push(
            "Rotation uses the start of each stated second. The end second is excluded.".into(),
        );
    }
    report.insert(0, format!("warnings: {warnings}"));
    Ok(report)
}
