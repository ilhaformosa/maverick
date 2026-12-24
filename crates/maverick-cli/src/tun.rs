//! Existing TUN planning and guarded helper commands. Loading the CLI or
//! parsing arguments does not start any operation.
use super::random_id;
use std::env;
use std::fs;
use std::io::Write;
use std::net::{IpAddr, Ipv4Addr};
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result};
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use maverick_core::{
    build_tun_runtime_plan, evaluate_tun_apply_safety, TunApplySafetyContext,
    TunApplySafetyDecision, TunRoute, TunRoutePlan, TunRuntimeAction, TunRuntimePlan,
    TunRuntimeRollbackAction,
};
use sha2::{Digest, Sha256};

#[derive(Debug, clap::Args)]
pub(super) struct TunPlanOptions {
    #[arg(long, default_value = "maverick0")]
    device: String,
    #[arg(long = "include-route", required = true)]
    include_routes: Vec<String>,
    #[arg(long = "exclude-route")]
    exclude_routes: Vec<String>,
    #[arg(long = "dns-server")]
    dns_servers: Vec<IpAddr>,
    #[arg(long)]
    abstract_runtime_plan: bool,
}

pub(super) fn plan(options: TunPlanOptions) -> Result<()> {
    for line in tun_plan_report(
        &options.device,
        &options.include_routes,
        &options.exclude_routes,
        &options.dns_servers,
        options.abstract_runtime_plan,
    )? {
        println!("{line}");
    }
    Ok(())
}

fn tun_plan_report(
    device: &str,
    include_routes: &[String],
    exclude_routes: &[String],
    dns_servers: &[IpAddr],
    abstract_runtime_plan: bool,
) -> Result<Vec<String>> {
    let plan = TunRoutePlan {
        enabled: true,
        device_name: device.to_owned(),
        include_routes: parse_tun_routes(include_routes)?,
        exclude_routes: parse_tun_routes(exclude_routes)?,
        dns_servers: dns_servers.to_vec(),
    };
    let dry_run_steps = plan.dry_run_steps()?;
    let safety = evaluate_tun_apply_safety(
        &plan,
        TunApplySafetyContext {
            dry_run_completed: true,
            ..TunApplySafetyContext::default()
        },
    )?;

    let mut report = vec![
        "tun-plan".to_owned(),
        "system_apply: false".to_owned(),
        format!("device: {}", plan.device_name),
        format!("include_routes: {}", plan.include_routes.len()),
        format!("exclude_routes: {}", plan.exclude_routes.len()),
        format!("dns_servers: {}", plan.dns_servers.len()),
    ];
    for step in dry_run_steps {
        report.push(format!("dry_run_step: {step}"));
    }
    report.push(format!("apply_allowed: {}", safety.is_allowed()));
    for blocker in safety.blockers {
        report.push(format!("apply_blocker: {blocker:?}"));
    }

    if !abstract_runtime_plan {
        report.push("abstract_runtime_plan: not_requested".to_owned());
        return Ok(report);
    }

    let runtime_plan = build_tun_runtime_plan(&plan, abstract_tun_apply_context())?;
    report.push("abstract_runtime_plan: available".to_owned());
    report.push("abstract_runtime_plan_system_apply: false".to_owned());
    report.push("abstract_runtime_plan_context: planning_only_all_gates_assumed".to_owned());
    for action in &runtime_plan.apply_actions {
        report.push(format!(
            "abstract_apply_action: {}",
            describe_tun_runtime_action(action)
        ));
    }
    for action in &runtime_plan.rollback_actions {
        report.push(format!(
            "abstract_rollback_action: {}",
            describe_tun_runtime_rollback_action(action)
        ));
    }
    Ok(report)
}

const TUN_HELPER_APPROVAL_ENV: &str = "MAVERICK_TUN_HELPER_APPROVED";
const TUN_HELPER_DEFAULT_ROUTE: &str = "192.0.2.0/24";
const TUN_HELPER_DEFAULT_ADDR: &str = "10.255.0.1/30";
const TUN_HELPER_ROUTE_METRIC: &str = "4271";
const APPROVED_TUN_HELPER_HOST_LABEL: &str = "approved-linux-vm";

#[derive(Clone, Debug, Eq, PartialEq, clap::Args)]
pub(super) struct TunHelperSmokeOptions {
    #[arg(long)]
    apply: bool,
    #[arg(long, default_value = "mavtun0")]
    device: String,
    #[arg(long = "include-route", default_value = TUN_HELPER_DEFAULT_ROUTE)]
    include_route: String,
    #[arg(long, default_value = TUN_HELPER_DEFAULT_ADDR)]
    tun_addr: String,
    #[arg(long)]
    approved_host_label: Option<String>,
    #[arg(long)]
    proxy_vpn_conflict_checked: bool,
    #[arg(long)]
    rollback_journal: Option<PathBuf>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct TunHelperSmokeEnvironment {
    operator_approved: bool,
    platform_supported: bool,
    privileges_confirmed: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct TunHelperSmokeReport {
    lines: Vec<String>,
    decision: TunApplySafetyDecision,
    runtime_plan: Option<TunRuntimePlan>,
}

#[derive(Clone, Debug, Eq, PartialEq, clap::Args)]
pub(super) struct TunHelperPreflightOptions {
    #[arg(long, default_value = "mavtun0")]
    device: String,
    #[arg(long = "include-route", default_value = TUN_HELPER_DEFAULT_ROUTE)]
    include_route: String,
    #[arg(long, default_value = TUN_HELPER_DEFAULT_ADDR)]
    tun_addr: String,
    #[arg(long)]
    approved_host_label: Option<String>,
    #[arg(long)]
    rollback_journal: Option<PathBuf>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum TunHelperPreflightBlocker {
    ApprovedHostRequired,
    UnsupportedPlatform,
    IpCommandUnavailable,
    PrivilegesRequired,
    ExistingDevice,
    ExistingRoute,
    RollbackJournalUnavailable,
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct TunHelperPreflightReport {
    lines: Vec<String>,
    blockers: Vec<TunHelperPreflightBlocker>,
}

#[derive(Clone, Debug, Eq, PartialEq, clap::Args)]
pub(super) struct TunHelperRollbackOptions {
    #[arg(long)]
    apply: bool,
    #[arg(long)]
    rollback_journal: PathBuf,
    #[arg(long)]
    approved_host_label: Option<String>,
    #[arg(long)]
    proxy_vpn_conflict_checked: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct TunHelperRollbackJournal {
    device: String,
    device_identity: String,
    include_route: String,
    tun_addr: String,
    route_probe: String,
    approved_host_label: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct TunHelperRollbackReport {
    lines: Vec<String>,
    decision: TunApplySafetyDecision,
    journal: TunHelperRollbackJournal,
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct TunHelperGlobalBaseline {
    default_route_digest: String,
    resolv_conf_digest: String,
}

pub(super) fn smoke(options: TunHelperSmokeOptions) -> Result<()> {
    let environment = detect_tun_helper_smoke_environment(&options);
    let report = tun_helper_smoke_report(&options, environment)?;
    for line in &report.lines {
        println!("{line}");
    }

    if !options.apply {
        return Ok(());
    }
    if !report.decision.is_allowed() {
        anyhow::bail!("tun helper smoke blocked by safety gate");
    }
    let runtime_plan = report
        .runtime_plan
        .as_ref()
        .context("tun helper smoke runtime plan missing after safety gate")?;
    for line in run_linux_tun_helper_smoke(&options, runtime_plan)? {
        println!("{line}");
    }
    Ok(())
}

pub(super) fn preflight(options: TunHelperPreflightOptions) -> Result<()> {
    for line in tun_helper_preflight_report(&options)?.lines {
        println!("{line}");
    }
    Ok(())
}

pub(super) fn rollback(options: TunHelperRollbackOptions) -> Result<()> {
    let environment = detect_tun_helper_rollback_environment(&options);
    let report = tun_helper_rollback_report(&options, environment)?;
    for line in &report.lines {
        println!("{line}");
    }

    if !options.apply {
        return Ok(());
    }
    if !report.decision.is_allowed() {
        anyhow::bail!("tun helper rollback blocked by safety gate");
    }
    for line in run_linux_tun_helper_rollback(&options.rollback_journal, &report.journal)? {
        println!("{line}");
    }
    Ok(())
}

fn detect_tun_helper_smoke_environment(
    options: &TunHelperSmokeOptions,
) -> TunHelperSmokeEnvironment {
    let operator_approved = env::var(TUN_HELPER_APPROVAL_ENV).is_ok_and(|value| value == "1");
    let platform_supported = cfg!(target_os = "linux");
    let privileges_confirmed = options.apply
        && operator_approved
        && platform_supported
        && command_success("sudo", &["-n", "true"]);

    TunHelperSmokeEnvironment {
        operator_approved,
        platform_supported,
        privileges_confirmed,
    }
}

fn detect_tun_helper_rollback_environment(
    options: &TunHelperRollbackOptions,
) -> TunHelperSmokeEnvironment {
    let operator_approved = env::var(TUN_HELPER_APPROVAL_ENV).is_ok_and(|value| value == "1");
    let platform_supported = cfg!(target_os = "linux");
    let privileges_confirmed = options.apply
        && operator_approved
        && platform_supported
        && command_success("sudo", &["-n", "true"]);

    TunHelperSmokeEnvironment {
        operator_approved,
        platform_supported,
        privileges_confirmed,
    }
}

fn tun_helper_smoke_report(
    options: &TunHelperSmokeOptions,
    environment: TunHelperSmokeEnvironment,
) -> Result<TunHelperSmokeReport> {
    validate_linux_phase_a_device(&options.device)?;
    let route = parse_tun_route(&options.include_route)?;
    validate_phase_a_documentation_route(&route)?;
    validate_phase_a_tun_addr(&options.tun_addr)?;
    let rollback_journal_path = tun_helper_rollback_journal_path(options);
    let approved_host = options
        .approved_host_label
        .as_deref()
        .is_some_and(is_approved_host_label);
    let rollback_plan_writable =
        !options.apply || rollback_journal_path_available(&rollback_journal_path);

    let plan = TunRoutePlan {
        enabled: true,
        device_name: options.device.clone(),
        include_routes: vec![route],
        exclude_routes: Vec::new(),
        dns_servers: Vec::new(),
    };
    let context = TunApplySafetyContext {
        dry_run_completed: true,
        operator_approved: options.apply && environment.operator_approved,
        approved_host,
        platform_supported: environment.platform_supported,
        privileges_confirmed: environment.privileges_confirmed,
        proxy_vpn_conflict_checked: options.proxy_vpn_conflict_checked,
        rollback_plan_writable,
    };
    let decision = evaluate_tun_apply_safety(&plan, context)?;
    let runtime_plan = if decision.is_allowed() {
        Some(build_tun_runtime_plan(&plan, context)?)
    } else {
        None
    };

    let mut lines = vec![
        "tun-helper-smoke".to_owned(),
        format!("system_apply: {}", options.apply),
        "scope: phase_a_temporary_tun_documentation_route".to_owned(),
        format!("approval_env: {TUN_HELPER_APPROVAL_ENV}"),
        format!(
            "approved_host_label: {}",
            options.approved_host_label.as_deref().unwrap_or("absent")
        ),
        format!("device: {}", options.device),
        format!("include_route: {}", options.include_route),
        format!("tun_addr: {}", options.tun_addr),
        format!("rollback_journal: {}", rollback_journal_path.display()),
        format!(
            "proxy_vpn_conflict_checked: {}",
            options.proxy_vpn_conflict_checked
        ),
        "default_route: not_touched".to_owned(),
        "global_dns: not_touched".to_owned(),
        "firewall: not_touched".to_owned(),
        "rollback: required".to_owned(),
        format!("apply_allowed: {}", decision.is_allowed()),
    ];
    for blocker in &decision.blockers {
        lines.push(format!("apply_blocker: {blocker:?}"));
    }
    if runtime_plan.is_some() {
        lines.push("runtime_plan: available".to_owned());
        lines.push("runtime_plan_scope: helper_phase_a_only".to_owned());
    } else {
        lines.push("runtime_plan: blocked".to_owned());
    }

    Ok(TunHelperSmokeReport {
        lines,
        decision,
        runtime_plan,
    })
}

fn tun_helper_preflight_report(
    options: &TunHelperPreflightOptions,
) -> Result<TunHelperPreflightReport> {
    validate_linux_phase_a_device(&options.device)?;
    let route = parse_tun_route(&options.include_route)?;
    validate_phase_a_documentation_route(&route)?;
    validate_phase_a_tun_addr(&options.tun_addr)?;
    let approved_host = options
        .approved_host_label
        .as_deref()
        .is_some_and(is_approved_host_label);
    let rollback_journal_path = tun_helper_preflight_rollback_journal_path(options);
    let rollback_journal_available = rollback_journal_path_available(&rollback_journal_path);
    let platform_linux = cfg!(target_os = "linux");

    let mut blockers = Vec::new();
    if !approved_host {
        blockers.push(TunHelperPreflightBlocker::ApprovedHostRequired);
    }
    if !platform_linux {
        blockers.push(TunHelperPreflightBlocker::UnsupportedPlatform);
    }
    let mut ip_command_available = false;
    let mut sudo_noninteractive_available = false;
    let mut existing_device = "skipped_non_linux".to_owned();
    let mut existing_route = "skipped_non_linux".to_owned();
    if platform_linux {
        ip_command_available = command_success("ip", &["-V"]);
        if !ip_command_available {
            blockers.push(TunHelperPreflightBlocker::IpCommandUnavailable);
        }
        sudo_noninteractive_available = command_success("sudo", &["-n", "true"]);
        if !sudo_noninteractive_available {
            blockers.push(TunHelperPreflightBlocker::PrivilegesRequired);
        }
        if ip_command_available {
            let device_present = command_success("ip", &["link", "show", "dev", &options.device]);
            existing_device = if device_present { "present" } else { "absent" }.to_owned();
            if device_present {
                blockers.push(TunHelperPreflightBlocker::ExistingDevice);
            }
            let route_output = command_stdout("ip", &["route", "show", &options.include_route])
                .unwrap_or_default();
            let route_present = route_output.contains(&options.device) || !route_output.is_empty();
            existing_route = if route_present { "present" } else { "absent" }.to_owned();
            if route_present {
                blockers.push(TunHelperPreflightBlocker::ExistingRoute);
            }
        }
    }
    if !rollback_journal_available {
        blockers.push(TunHelperPreflightBlocker::RollbackJournalUnavailable);
    }

    let mut lines = vec![
        "tun-helper-preflight".to_owned(),
        "system_apply: false".to_owned(),
        "scope: phase_a_temporary_tun_documentation_route".to_owned(),
        format!(
            "approved_host_label: {}",
            options.approved_host_label.as_deref().unwrap_or("absent")
        ),
        format!("device: {}", options.device),
        format!("include_route: {}", options.include_route),
        format!("tun_addr: {}", options.tun_addr),
        format!("rollback_journal: {}", rollback_journal_path.display()),
        format!("platform_linux: {platform_linux}"),
        format!("ip_command_available: {ip_command_available}"),
        format!("privileges_confirmed: {sudo_noninteractive_available}"),
        format!("existing_device: {existing_device}"),
        format!("existing_route: {existing_route}"),
        "default_route: not_touched".to_owned(),
        "global_dns: not_touched".to_owned(),
        "firewall: not_touched".to_owned(),
        format!("preflight_ready: {}", blockers.is_empty()),
    ];
    for blocker in &blockers {
        lines.push(format!("preflight_blocker: {blocker:?}"));
    }

    Ok(TunHelperPreflightReport { lines, blockers })
}

fn tun_helper_rollback_report(
    options: &TunHelperRollbackOptions,
    environment: TunHelperSmokeEnvironment,
) -> Result<TunHelperRollbackReport> {
    let journal = read_tun_helper_rollback_journal(&options.rollback_journal)?;
    let route = parse_tun_route(&journal.include_route)?;
    validate_phase_a_documentation_route(&route)?;
    validate_phase_a_tun_addr(&journal.tun_addr)?;
    validate_linux_phase_a_device(&journal.device)?;
    anyhow::ensure!(
        is_approved_host_label(&journal.approved_host_label)
            && options.approved_host_label.as_deref() == Some(journal.approved_host_label.as_str()),
        "TUN helper rollback journal approved_host_label does not match the approved request"
    );
    anyhow::ensure!(
        phase_a_route_probe(&journal.include_route)? == journal.route_probe,
        "TUN helper rollback journal route_probe does not match include_route"
    );
    let approved_host = options
        .approved_host_label
        .as_deref()
        .is_some_and(is_approved_host_label);
    let plan = TunRoutePlan {
        enabled: true,
        device_name: journal.device.clone(),
        include_routes: vec![route],
        exclude_routes: Vec::new(),
        dns_servers: Vec::new(),
    };
    let context = TunApplySafetyContext {
        dry_run_completed: true,
        operator_approved: options.apply && environment.operator_approved,
        approved_host,
        platform_supported: environment.platform_supported,
        privileges_confirmed: environment.privileges_confirmed,
        proxy_vpn_conflict_checked: options.proxy_vpn_conflict_checked,
        rollback_plan_writable: options.rollback_journal.is_file(),
    };
    let decision = evaluate_tun_apply_safety(&plan, context)?;
    let mut lines = vec![
        "tun-helper-rollback".to_owned(),
        format!("system_apply: {}", options.apply),
        "scope: phase_a_temporary_tun_documentation_route".to_owned(),
        format!("approval_env: {TUN_HELPER_APPROVAL_ENV}"),
        format!(
            "approved_host_label: {}",
            options.approved_host_label.as_deref().unwrap_or("absent")
        ),
        format!("rollback_journal: {}", options.rollback_journal.display()),
        format!("device: {}", journal.device),
        format!("include_route: {}", journal.include_route),
        format!("tun_addr: {}", journal.tun_addr),
        format!("route_probe: {}", journal.route_probe),
        format!(
            "proxy_vpn_conflict_checked: {}",
            options.proxy_vpn_conflict_checked
        ),
        "default_route: not_touched".to_owned(),
        "global_dns: not_touched".to_owned(),
        "firewall: not_touched".to_owned(),
        "rollback: idempotent_cleanup".to_owned(),
        format!("apply_allowed: {}", decision.is_allowed()),
    ];
    for blocker in &decision.blockers {
        lines.push(format!("apply_blocker: {blocker:?}"));
    }
    Ok(TunHelperRollbackReport {
        lines,
        decision,
        journal,
    })
}

fn validate_linux_phase_a_device(device: &str) -> Result<()> {
    let plan = TunRoutePlan {
        enabled: true,
        device_name: device.to_owned(),
        include_routes: vec![TunRoute::new(IpAddr::V4(Ipv4Addr::new(192, 0, 2, 0)), 24)],
        exclude_routes: Vec::new(),
        dns_servers: Vec::new(),
    };
    plan.validate()?;
    anyhow::ensure!(
        device.len() <= 15,
        "Linux TUN helper smoke device name must be at most 15 characters"
    );
    Ok(())
}

fn validate_phase_a_documentation_route(route: &TunRoute) -> Result<()> {
    let allowed = matches!(
        (route.network, route.prefix_len),
        (IpAddr::V4(addr), 24)
            if addr == Ipv4Addr::new(192, 0, 2, 0)
                || addr == Ipv4Addr::new(198, 51, 100, 0)
                || addr == Ipv4Addr::new(203, 0, 113, 0)
    );
    anyhow::ensure!(
        allowed,
        "TUN helper smoke is limited to RFC 5737 documentation /24 routes"
    );
    Ok(())
}

fn validate_phase_a_tun_addr(raw: &str) -> Result<()> {
    anyhow::ensure!(
        raw == TUN_HELPER_DEFAULT_ADDR,
        "TUN helper smoke currently allows only {TUN_HELPER_DEFAULT_ADDR}"
    );
    let (addr, prefix) = raw
        .split_once('/')
        .context("TUN helper smoke address must be CIDR formatted")?;
    let parsed: IpAddr = addr
        .parse()
        .with_context(|| format!("parse TUN helper smoke address: {raw}"))?;
    let prefix_len: u8 = prefix
        .parse()
        .with_context(|| format!("parse TUN helper smoke address prefix: {raw}"))?;
    anyhow::ensure!(
        matches!(parsed, IpAddr::V4(_)) && prefix_len == 30,
        "TUN helper smoke address must be IPv4 /30"
    );
    Ok(())
}

fn is_approved_host_label(value: &str) -> bool {
    value == APPROVED_TUN_HELPER_HOST_LABEL
}

fn tun_helper_rollback_journal_path(options: &TunHelperSmokeOptions) -> PathBuf {
    options.rollback_journal.clone().unwrap_or_else(|| {
        env::temp_dir().join(format!(
            "maverick-tun-helper-{}-rollback.json",
            options.device
        ))
    })
}

fn tun_helper_preflight_rollback_journal_path(options: &TunHelperPreflightOptions) -> PathBuf {
    options.rollback_journal.clone().unwrap_or_else(|| {
        env::temp_dir().join(format!(
            "maverick-tun-helper-{}-rollback.json",
            options.device
        ))
    })
}

fn rollback_journal_path_available(path: &Path) -> bool {
    path.parent().is_some_and(Path::is_dir) && !path.exists()
}

fn write_tun_helper_rollback_journal(
    options: &TunHelperSmokeOptions,
    runtime_plan: &TunRuntimePlan,
    path: &Path,
    route_probe: &str,
    device_identity: &str,
) -> Result<()> {
    let parent = path
        .parent()
        .context("TUN helper rollback journal path must have a parent directory")?;
    anyhow::ensure!(
        parent.is_dir(),
        "TUN helper rollback journal parent directory does not exist: {}",
        parent.display()
    );
    let journal = serde_json::json!({
        "version": 2,
        "scope": "phase_a_temporary_tun_documentation_route",
        "status": "pending_rollback",
        "device": &options.device,
        "device_identity": device_identity,
        "include_route": &options.include_route,
        "tun_addr": &options.tun_addr,
        "route_probe": route_probe,
        "route_metric": TUN_HELPER_ROUTE_METRIC,
        "approved_host_label": options.approved_host_label.as_deref().unwrap_or("absent"),
        "default_route": "not_touched",
        "global_dns": "not_touched",
        "firewall": "not_touched",
        "runtime_plan": runtime_plan,
        "cleanup_policy": "remove_on_success_retain_on_failed_cleanup"
    });
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options
        .open(path)
        .with_context(|| format!("create {}", path.display()))?;
    serde_json::to_writer_pretty(&mut file, &journal)
        .with_context(|| format!("serialize {}", path.display()))?;
    file.write_all(b"\n")
        .with_context(|| format!("finish {}", path.display()))?;
    Ok(())
}

fn read_tun_helper_rollback_journal(path: &Path) -> Result<TunHelperRollbackJournal> {
    validate_tun_helper_rollback_journal_metadata(path)?;
    let raw = fs::read_to_string(path).with_context(|| format!("read {}", path.display()))?;
    let value: serde_json::Value =
        serde_json::from_str(&raw).with_context(|| format!("parse {}", path.display()))?;
    require_json_u64(&value, "version", path, 2)?;
    require_json_string(
        &value,
        "scope",
        path,
        Some("phase_a_temporary_tun_documentation_route"),
    )?;
    require_json_string(&value, "status", path, Some("pending_rollback"))?;
    require_json_string(&value, "route_metric", path, Some(TUN_HELPER_ROUTE_METRIC))?;
    require_json_string(&value, "default_route", path, Some("not_touched"))?;
    require_json_string(&value, "global_dns", path, Some("not_touched"))?;
    require_json_string(&value, "firewall", path, Some("not_touched"))?;

    Ok(TunHelperRollbackJournal {
        device: require_json_string(&value, "device", path, None)?,
        device_identity: require_json_string(&value, "device_identity", path, None)?,
        include_route: require_json_string(&value, "include_route", path, None)?,
        tun_addr: require_json_string(&value, "tun_addr", path, None)?,
        route_probe: require_json_string(&value, "route_probe", path, None)?,
        approved_host_label: require_json_string(&value, "approved_host_label", path, None)?,
    })
}

fn validate_tun_helper_rollback_journal_metadata(path: &Path) -> Result<()> {
    let metadata = fs::symlink_metadata(path)
        .with_context(|| format!("inspect TUN helper rollback journal {}", path.display()))?;
    anyhow::ensure!(
        metadata.file_type().is_file() && !metadata.file_type().is_symlink(),
        "TUN helper rollback journal must be a regular file"
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};

        let mode = metadata.permissions().mode() & 0o777;
        anyhow::ensure!(
            mode & 0o077 == 0,
            "TUN helper rollback journal must not be accessible by group or other users"
        );
        let current_uid: u32 = command_stdout("id", &["-u"])
            .context("read current user id")?
            .trim()
            .parse()
            .context("parse current user id")?;
        anyhow::ensure!(
            metadata.uid() == current_uid,
            "TUN helper rollback journal must be owned by the current user"
        );
    }
    Ok(())
}

fn require_json_u64(
    value: &serde_json::Value,
    field: &str,
    path: &Path,
    expected: u64,
) -> Result<()> {
    let actual = value
        .get(field)
        .and_then(serde_json::Value::as_u64)
        .with_context(|| format!("{} missing numeric {field}", path.display()))?;
    anyhow::ensure!(
        actual == expected,
        "{} field {field} must be {expected}, got {actual}",
        path.display()
    );
    Ok(())
}

fn require_json_string(
    value: &serde_json::Value,
    field: &str,
    path: &Path,
    expected: Option<&str>,
) -> Result<String> {
    let actual = value
        .get(field)
        .and_then(serde_json::Value::as_str)
        .with_context(|| format!("{} missing string {field}", path.display()))?;
    if let Some(expected) = expected {
        anyhow::ensure!(
            actual == expected,
            "{} field {field} must be {expected:?}, got {actual:?}",
            path.display()
        );
    }
    Ok(actual.to_owned())
}

fn capture_linux_tun_helper_global_baseline() -> Result<TunHelperGlobalBaseline> {
    let default_route = command_stdout("ip", &["route", "show", "default"])
        .context("capture default route baseline")?;
    let resolv_conf = fs::read("/etc/resolv.conf").context("capture DNS resolver baseline")?;
    Ok(TunHelperGlobalBaseline {
        default_route_digest: digest_bytes(default_route.as_bytes()),
        resolv_conf_digest: digest_bytes(&resolv_conf),
    })
}

fn verify_linux_tun_helper_global_baseline(before: &TunHelperGlobalBaseline) -> Result<()> {
    let after = capture_linux_tun_helper_global_baseline()?;
    anyhow::ensure!(
        before.default_route_digest == after.default_route_digest,
        "TUN helper changed the default route baseline"
    );
    anyhow::ensure!(
        before.resolv_conf_digest == after.resolv_conf_digest,
        "TUN helper changed the global DNS resolver baseline"
    );
    Ok(())
}

fn digest_bytes(bytes: &[u8]) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(bytes))
}

fn run_linux_tun_helper_smoke(
    options: &TunHelperSmokeOptions,
    runtime_plan: &TunRuntimePlan,
) -> Result<Vec<String>> {
    anyhow::ensure!(
        cfg!(target_os = "linux"),
        "TUN helper smoke apply requires Linux"
    );
    let route_probe = phase_a_route_probe(&options.include_route)?;
    let user = command_stdout("id", &["-un"]).context("read current user")?;
    let device_identity = format!("maverick-tun-helper:{}", random_id());
    let rollback_journal_path = tun_helper_rollback_journal_path(options);
    let global_baseline = capture_linux_tun_helper_global_baseline()?;

    if command_success("ip", &["link", "show", "dev", &options.device]) {
        anyhow::bail!(
            "TUN helper smoke refusing to touch existing device {}",
            options.device
        );
    }
    let existing_route = command_stdout("ip", &["route", "show", &options.include_route])
        .context("check existing documentation route")?;
    anyhow::ensure!(
        existing_route.trim().is_empty(),
        "TUN helper smoke refusing to touch existing route {}",
        options.include_route
    );
    write_tun_helper_rollback_journal(
        options,
        runtime_plan,
        &rollback_journal_path,
        &route_probe,
        &device_identity,
    )
    .with_context(|| {
        format!(
            "write TUN helper rollback journal {}",
            rollback_journal_path.display()
        )
    })?;

    let mut created_device = false;
    let mut added_route = false;
    let result = (|| -> Result<Vec<String>> {
        let mut lines = vec![format!(
            "rollback_journal: wrote {}",
            rollback_journal_path.display()
        )];
        lines.push("global_baseline: captured".to_owned());
        run_checked(
            "sudo",
            &[
                "-n",
                "ip",
                "tuntap",
                "add",
                "dev",
                &options.device,
                "mode",
                "tun",
                "user",
                &user,
            ],
        )
        .context("create temporary TUN device")?;
        created_device = true;
        lines.push(format!("apply: created_tun_device {}", options.device));

        run_checked(
            "sudo",
            &[
                "-n",
                "ip",
                "link",
                "set",
                "dev",
                &options.device,
                "alias",
                &device_identity,
            ],
        )
        .context("bind temporary TUN device identity")?;
        verify_linux_tun_device_identity(&options.device, &device_identity)?;
        lines.push("apply: bound_tun_device_identity".to_owned());

        run_checked(
            "sudo",
            &[
                "-n",
                "ip",
                "addr",
                "add",
                &options.tun_addr,
                "dev",
                &options.device,
            ],
        )
        .context("assign temporary TUN address")?;
        lines.push(format!("apply: assigned_tun_addr {}", options.tun_addr));

        run_checked("sudo", &["-n", "ip", "link", "set", &options.device, "up"])
            .context("bring temporary TUN device up")?;
        lines.push(format!("apply: brought_tun_device_up {}", options.device));

        run_checked(
            "sudo",
            &[
                "-n",
                "ip",
                "route",
                "add",
                &options.include_route,
                "dev",
                &options.device,
                "metric",
                TUN_HELPER_ROUTE_METRIC,
            ],
        )
        .context("add documentation-prefix route")?;
        added_route = true;
        lines.push(format!(
            "apply: added_documentation_route {}",
            options.include_route
        ));

        let probe = command_stdout("ip", &["route", "get", &route_probe])
            .context("probe documentation-prefix route")?;
        anyhow::ensure!(
            probe.contains(&format!("dev {}", options.device)),
            "documentation route probe did not use {}: {}",
            options.device,
            probe.trim()
        );
        lines.push(format!(
            "verify: route_probe {} via {}",
            route_probe, options.device
        ));

        Ok(lines)
    })();

    let mut lines = match result {
        Ok(lines) => lines,
        Err(err) => {
            let cleanup_errors = cleanup_linux_tun_helper_smoke(
                &options.device,
                &options.include_route,
                added_route,
                created_device,
                &device_identity,
            );
            if cleanup_errors.is_empty() {
                let _ = fs::remove_file(&rollback_journal_path);
                return Err(err);
            }
            anyhow::bail!(
                "{err}; cleanup also reported: {}; rollback journal retained at {}",
                cleanup_errors.join("; "),
                rollback_journal_path.display()
            );
        }
    };

    let rollback_errors = cleanup_linux_tun_helper_smoke(
        &options.device,
        &options.include_route,
        added_route,
        created_device,
        &device_identity,
    );
    if !rollback_errors.is_empty() {
        anyhow::bail!(
            "TUN helper smoke rollback failed: {}; rollback journal retained at {}",
            rollback_errors.join("; "),
            rollback_journal_path.display()
        );
    }
    if added_route {
        lines.push(format!(
            "rollback: deleted_documentation_route {}",
            options.include_route
        ));
    }
    if created_device {
        lines.push(format!("rollback: deleted_tun_device {}", options.device));
    }
    fs::remove_file(&rollback_journal_path).with_context(|| {
        format!(
            "remove TUN helper rollback journal {}",
            rollback_journal_path.display()
        )
    })?;
    lines.push(format!(
        "rollback_journal: removed {}",
        rollback_journal_path.display()
    ));
    verify_linux_tun_helper_residue(&options.device, &options.include_route)?;
    verify_linux_tun_helper_global_baseline(&global_baseline)?;
    lines.push("residue_check: ok".to_owned());
    lines.push("default_route_unchanged: true".to_owned());
    lines.push("global_dns_unchanged: true".to_owned());
    lines.push("tun_helper_smoke=ok".to_owned());
    Ok(lines)
}

fn cleanup_linux_tun_helper_smoke(
    device: &str,
    route: &str,
    added_route: bool,
    created_device: bool,
    device_identity: &str,
) -> Vec<String> {
    let mut errors = Vec::new();
    let identity_verified = if created_device {
        match verify_linux_tun_device_identity(device, device_identity) {
            Ok(()) => true,
            Err(err) => {
                errors.push(format!("verify temporary TUN device identity: {err}"));
                false
            }
        }
    } else {
        false
    };
    if added_route && identity_verified {
        if let Err(err) = run_checked("sudo", &["-n", "ip", "route", "del", route, "dev", device]) {
            errors.push(format!("delete documentation route: {err}"));
        }
    }
    if created_device && identity_verified {
        if let Err(err) = run_checked("sudo", &["-n", "ip", "link", "del", device]) {
            errors.push(format!("delete TUN device: {err}"));
        }
    }
    errors
}

fn run_linux_tun_helper_rollback(
    journal_path: &Path,
    journal: &TunHelperRollbackJournal,
) -> Result<Vec<String>> {
    anyhow::ensure!(
        cfg!(target_os = "linux"),
        "TUN helper rollback apply requires Linux"
    );
    let global_baseline = capture_linux_tun_helper_global_baseline()?;
    let mut lines = vec!["global_baseline: captured".to_owned()];
    let device_present = command_success("ip", &["link", "show", "dev", &journal.device]);
    if device_present {
        verify_linux_tun_device_identity(&journal.device, &journal.device_identity)?;
        lines.push("rollback: verified_tun_device_identity".to_owned());
    }
    let route_output = command_stdout("ip", &["route", "show", &journal.include_route])
        .context("check retained documentation route")?;
    if route_output.contains(&journal.device) {
        anyhow::ensure!(
            device_present,
            "rollback route references a TUN device whose identity cannot be verified"
        );
        run_checked(
            "sudo",
            &[
                "-n",
                "ip",
                "route",
                "del",
                &journal.include_route,
                "dev",
                &journal.device,
            ],
        )
        .context("rollback retained documentation route")?;
        lines.push(format!(
            "rollback: deleted_documentation_route {}",
            journal.include_route
        ));
    } else {
        lines.push(format!(
            "rollback: documentation_route_absent {}",
            journal.include_route
        ));
    }

    if device_present {
        run_checked("sudo", &["-n", "ip", "link", "del", &journal.device])
            .context("rollback retained TUN device")?;
        lines.push(format!("rollback: deleted_tun_device {}", journal.device));
    } else {
        lines.push(format!("rollback: tun_device_absent {}", journal.device));
    }

    verify_linux_tun_helper_residue(&journal.device, &journal.include_route)?;
    verify_linux_tun_helper_global_baseline(&global_baseline)?;
    fs::remove_file(journal_path).with_context(|| {
        format!(
            "remove TUN helper rollback journal {}",
            journal_path.display()
        )
    })?;
    lines.push(format!(
        "rollback_journal: removed {}",
        journal_path.display()
    ));
    lines.push("residue_check: ok".to_owned());
    lines.push("default_route_unchanged: true".to_owned());
    lines.push("global_dns_unchanged: true".to_owned());
    lines.push("tun_helper_rollback=ok".to_owned());
    Ok(lines)
}

fn verify_linux_tun_device_identity(device: &str, expected_identity: &str) -> Result<()> {
    validate_linux_phase_a_device(device)?;
    anyhow::ensure!(
        expected_identity.starts_with("maverick-tun-helper:")
            && expected_identity.len() > "maverick-tun-helper:".len(),
        "TUN helper device identity is invalid"
    );
    let sysfs = Path::new("/sys/class/net").join(device);
    let alias = fs::read_to_string(sysfs.join("ifalias"))
        .with_context(|| format!("read TUN device identity for {device}"))?;
    anyhow::ensure!(
        alias.trim() == expected_identity,
        "TUN device identity does not match rollback journal"
    );
    let flags = fs::read_to_string(sysfs.join("tun_flags"))
        .with_context(|| format!("verify {device} is a TUN device"))?;
    let flags = u32::from_str_radix(flags.trim().trim_start_matches("0x"), 16)
        .with_context(|| format!("parse TUN flags for {device}"))?;
    anyhow::ensure!(
        flags & 0x0001 != 0 && flags & 0x0002 == 0,
        "rollback target is not a TUN device"
    );
    Ok(())
}

fn verify_linux_tun_helper_residue(device: &str, route: &str) -> Result<()> {
    anyhow::ensure!(
        !command_success("ip", &["link", "show", "dev", device]),
        "TUN helper smoke residue remains for device {device}"
    );
    let route_output =
        command_stdout("ip", &["route", "show", route]).context("check route residue")?;
    anyhow::ensure!(
        !route_output.contains(device),
        "TUN helper smoke route residue remains for {route}"
    );
    Ok(())
}

fn phase_a_route_probe(route: &str) -> Result<String> {
    match route {
        "192.0.2.0/24" => Ok("192.0.2.1".to_owned()),
        "198.51.100.0/24" => Ok("198.51.100.1".to_owned()),
        "203.0.113.0/24" => Ok("203.0.113.1".to_owned()),
        _ => anyhow::bail!("TUN helper smoke route probe requires documentation /24 route"),
    }
}

fn command_success(program: &str, args: &[&str]) -> bool {
    Command::new(program)
        .args(args)
        .output()
        .is_ok_and(|output| output.status.success())
}

fn command_stdout(program: &str, args: &[&str]) -> Result<String> {
    let output = Command::new(program)
        .args(args)
        .output()
        .with_context(|| format!("run {program}"))?;
    if !output.status.success() {
        anyhow::bail!(
            "{} failed: {}",
            program,
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

fn run_checked(program: &str, args: &[&str]) -> Result<()> {
    command_stdout(program, args).map(|_| ())
}

fn parse_tun_routes(raw_routes: &[String]) -> Result<Vec<TunRoute>> {
    raw_routes.iter().map(|raw| parse_tun_route(raw)).collect()
}

fn parse_tun_route(raw: &str) -> Result<TunRoute> {
    let (addr, prefix) = raw
        .split_once('/')
        .ok_or_else(|| anyhow::anyhow!("tun route must be CIDR formatted: {raw}"))?;
    let network: IpAddr = addr
        .parse()
        .with_context(|| format!("parse TUN route address: {raw}"))?;
    let prefix_len: u8 = prefix
        .parse()
        .with_context(|| format!("parse TUN route prefix length: {raw}"))?;
    Ok(TunRoute::new(network, prefix_len))
}

fn abstract_tun_apply_context() -> TunApplySafetyContext {
    TunApplySafetyContext {
        dry_run_completed: true,
        operator_approved: true,
        approved_host: true,
        platform_supported: true,
        privileges_confirmed: true,
        proxy_vpn_conflict_checked: true,
        rollback_plan_writable: true,
    }
}

fn describe_tun_runtime_action(action: &TunRuntimeAction) -> String {
    match action {
        TunRuntimeAction::RecordRollbackPlan {
            rollback_action_count,
        } => format!("record rollback plan with {rollback_action_count} actions"),
        TunRuntimeAction::CreateTunDevice { device_name } => {
            format!("create tun device {device_name}")
        }
        TunRuntimeAction::BringDeviceUp { device_name } => {
            format!("bring tun device up {device_name}")
        }
        TunRuntimeAction::PreserveRoute { cidr } => format!("preserve route {cidr}"),
        TunRuntimeAction::AddRoute { cidr, device_name } => {
            format!("add route {cidr} via {device_name}")
        }
        TunRuntimeAction::SetDnsServers { servers } => {
            format!("set dns servers {}", servers.join(","))
        }
    }
}

fn describe_tun_runtime_rollback_action(action: &TunRuntimeRollbackAction) -> String {
    match action {
        TunRuntimeRollbackAction::RestoreDnsServers => "restore dns servers".to_owned(),
        TunRuntimeRollbackAction::RestoreRoute { cidr } => format!("restore route {cidr}"),
        TunRuntimeRollbackAction::DeleteRoute { cidr, device_name } => {
            format!("delete route {cidr} via {device_name}")
        }
        TunRuntimeRollbackAction::DeleteTunDevice { device_name } => {
            format!("delete tun device {device_name}")
        }
    }
}

#[cfg(test)]
mod tests;
