use super::*;
use crate::{Cli, Commands};
use clap::Parser;

#[test]
fn tun_helper_label_accepts_only_fixed_approved_host() {
    assert!(is_approved_host_label("approved-linux-vm"));
    assert!(!is_approved_host_label("anything"));
    assert!(!is_approved_host_label("localhost"));
}

#[test]
fn tun_plan_command_parses_routes_without_apply() {
    let cli = Cli::try_parse_from([
        "maverick",
        "tun-plan",
        "--device",
        "mavtun0",
        "--include-route",
        "10.0.0.0/8",
        "--include-route",
        "fd00::/8",
        "--exclude-route",
        "127.0.0.0/8",
        "--dns-server",
        "9.9.9.9",
    ])
    .unwrap();
    match cli.command {
        Commands::TunPlan(TunPlanOptions {
            device,
            include_routes,
            exclude_routes,
            dns_servers,
            abstract_runtime_plan,
        }) => {
            assert_eq!(device, "mavtun0");
            assert_eq!(include_routes, vec!["10.0.0.0/8", "fd00::/8"]);
            assert_eq!(exclude_routes, vec!["127.0.0.0/8"]);
            assert_eq!(dns_servers, vec!["9.9.9.9".parse::<IpAddr>().unwrap()]);
            assert!(!abstract_runtime_plan);
        }
        _ => panic!("expected tun-plan command"),
    }
}

#[test]
fn tun_plan_report_is_local_only_and_lists_apply_blockers() {
    let report =
        tun_plan_report("mavtun0", &[String::from("10.0.0.0/8")], &[], &[], false).unwrap();
    let rendered = report.join("\n");
    assert!(rendered.contains("system_apply: false"));
    assert!(rendered.contains("dry_run_step: create tun device mavtun0"));
    assert!(rendered.contains("dry_run_step: record rollback plan"));
    assert!(rendered.contains("apply_allowed: false"));
    assert!(rendered.contains("apply_blocker: OperatorApprovalRequired"));
    assert!(rendered.contains("abstract_runtime_plan: not_requested"));
    assert!(!rendered.contains("sudo"));
    assert!(!rendered.contains(" ip "));
}

#[test]
fn tun_plan_report_can_emit_abstract_runtime_plan() {
    let report = tun_plan_report("mavtun0", &[String::from("10.0.0.0/8")], &[], &[], true).unwrap();
    let rendered = report.join("\n");
    assert!(rendered.contains("abstract_runtime_plan: available"));
    assert!(rendered.contains("abstract_runtime_plan_system_apply: false"));
    assert!(rendered.contains("abstract_runtime_plan_context: planning_only_all_gates_assumed"));
    assert!(rendered.contains("abstract_apply_action: create tun device mavtun0"));
    assert!(rendered.contains("abstract_apply_action: add route 10.0.0.0/8 via mavtun0"));
    assert!(rendered.contains("abstract_rollback_action: delete route 10.0.0.0/8 via mavtun0"));
    assert!(rendered.contains("abstract_rollback_action: delete tun device mavtun0"));
    assert!(!rendered.contains("sudo"));
    assert!(!rendered.contains(" ip "));
}

#[test]
fn tun_plan_report_rejects_abstract_dns_and_exclude_apply() {
    let dns_err = tun_plan_report(
        "mavtun0",
        &[String::from("10.0.0.0/8")],
        &[],
        &["9.9.9.9".parse::<IpAddr>().unwrap()],
        true,
    )
    .unwrap_err()
    .to_string();
    assert!(dns_err.contains("GlobalDnsPolicyMissing"));

    let exclude_err = tun_plan_report(
        "mavtun0",
        &[String::from("10.0.0.0/8")],
        &[String::from("127.0.0.0/8")],
        &[],
        true,
    )
    .unwrap_err()
    .to_string();
    assert!(exclude_err.contains("RouteExclusionPolicyMissing"));
}

#[test]
fn tun_runtime_action_descriptions_cover_policy_actions() {
    assert_eq!(
        describe_tun_runtime_action(&TunRuntimeAction::PreserveRoute {
            cidr: "198.18.0.1/32".into()
        }),
        "preserve route 198.18.0.1/32"
    );
    assert_eq!(
        describe_tun_runtime_action(&TunRuntimeAction::SetDnsServers {
            servers: vec!["9.9.9.9".into(), "149.112.112.112".into()]
        }),
        "set dns servers 9.9.9.9,149.112.112.112"
    );
    assert_eq!(
        describe_tun_runtime_rollback_action(&TunRuntimeRollbackAction::RestoreDnsServers),
        "restore dns servers"
    );
    assert_eq!(
        describe_tun_runtime_rollback_action(&TunRuntimeRollbackAction::RestoreRoute {
            cidr: "198.18.0.1/32".into()
        }),
        "restore route 198.18.0.1/32"
    );
}

#[test]
fn tun_helper_smoke_command_parses_phase_a_flags() {
    let cli = Cli::try_parse_from([
        "maverick",
        "tun-helper-smoke",
        "--apply",
        "--device",
        "mavtun1",
        "--include-route",
        "192.0.2.0/24",
        "--tun-addr",
        "10.255.0.1/30",
        "--approved-host-label",
        "approved-linux-vm",
        "--proxy-vpn-conflict-checked",
        "--rollback-journal",
        "/tmp/maverick-test-rollback.json",
    ])
    .unwrap();
    match cli.command {
        Commands::TunHelperSmoke(TunHelperSmokeOptions {
            apply,
            device,
            include_route,
            tun_addr,
            approved_host_label,
            proxy_vpn_conflict_checked,
            rollback_journal,
        }) => {
            assert!(apply);
            assert_eq!(device, "mavtun1");
            assert_eq!(include_route, "192.0.2.0/24");
            assert_eq!(tun_addr, "10.255.0.1/30");
            assert_eq!(approved_host_label.as_deref(), Some("approved-linux-vm"));
            assert!(proxy_vpn_conflict_checked);
            assert_eq!(
                rollback_journal.as_deref(),
                Some(Path::new("/tmp/maverick-test-rollback.json"))
            );
        }
        _ => panic!("expected tun-helper-smoke command"),
    }
}

#[test]
fn tun_helper_preflight_command_parses_phase_a_flags() {
    let cli = Cli::try_parse_from([
        "maverick",
        "tun-helper-preflight",
        "--device",
        "mavtun1",
        "--include-route",
        "192.0.2.0/24",
        "--tun-addr",
        "10.255.0.1/30",
        "--approved-host-label",
        "approved-linux-vm",
        "--rollback-journal",
        "/tmp/maverick-preflight-rollback.json",
    ])
    .unwrap();
    match cli.command {
        Commands::TunHelperPreflight(TunHelperPreflightOptions {
            device,
            include_route,
            tun_addr,
            approved_host_label,
            rollback_journal,
        }) => {
            assert_eq!(device, "mavtun1");
            assert_eq!(include_route, "192.0.2.0/24");
            assert_eq!(tun_addr, "10.255.0.1/30");
            assert_eq!(approved_host_label.as_deref(), Some("approved-linux-vm"));
            assert_eq!(
                rollback_journal.as_deref(),
                Some(Path::new("/tmp/maverick-preflight-rollback.json"))
            );
        }
        _ => panic!("expected tun-helper-preflight command"),
    }
}

#[test]
fn tun_helper_preflight_report_is_read_only() {
    let dir = tempfile::tempdir().unwrap();
    let report =
        tun_helper_preflight_report(&phase_a_preflight_options(dir.path().join("rollback.json")))
            .unwrap();
    let rendered = report.lines.join("\n");
    assert!(rendered.contains("tun-helper-preflight"));
    assert!(rendered.contains("system_apply: false"));
    assert!(rendered.contains("rollback_journal:"));
    assert!(rendered.contains("default_route: not_touched"));
    assert!(rendered.contains("global_dns: not_touched"));
    assert!(rendered.contains("firewall: not_touched"));
    assert!(rendered.contains("preflight_ready:"));
    assert!(!rendered.contains(" ip "));
    assert!(!rendered.contains("sudo"));
}

#[test]
fn tun_helper_preflight_blocks_existing_rollback_journal() {
    let dir = tempfile::tempdir().unwrap();
    let journal = dir.path().join("rollback.json");
    fs::write(&journal, "{}\n").unwrap();
    let report = tun_helper_preflight_report(&phase_a_preflight_options(journal)).unwrap();
    assert!(report
        .blockers
        .contains(&TunHelperPreflightBlocker::RollbackJournalUnavailable));
    assert!(report
        .lines
        .join("\n")
        .contains("preflight_blocker: RollbackJournalUnavailable"));
}

#[cfg(not(target_os = "linux"))]
#[test]
fn tun_helper_preflight_blocks_non_linux_platforms() {
    let dir = tempfile::tempdir().unwrap();
    let report =
        tun_helper_preflight_report(&phase_a_preflight_options(dir.path().join("rollback.json")))
            .unwrap();
    assert!(report
        .blockers
        .contains(&TunHelperPreflightBlocker::UnsupportedPlatform));
}

#[test]
fn tun_helper_rollback_command_parses_phase_a_flags() {
    let cli = Cli::try_parse_from([
        "maverick",
        "tun-helper-rollback",
        "--apply",
        "--rollback-journal",
        "/tmp/maverick-phase-a-rollback.json",
        "--approved-host-label",
        "approved-linux-vm",
        "--proxy-vpn-conflict-checked",
    ])
    .unwrap();
    match cli.command {
        Commands::TunHelperRollback(TunHelperRollbackOptions {
            apply,
            rollback_journal,
            approved_host_label,
            proxy_vpn_conflict_checked,
        }) => {
            assert!(apply);
            assert_eq!(
                rollback_journal,
                PathBuf::from("/tmp/maverick-phase-a-rollback.json")
            );
            assert_eq!(approved_host_label.as_deref(), Some("approved-linux-vm"));
            assert!(proxy_vpn_conflict_checked);
        }
        _ => panic!("expected tun-helper-rollback command"),
    }
}

#[test]
fn tun_helper_smoke_blocks_apply_without_operator_env() {
    let report = tun_helper_smoke_report(
        &phase_a_helper_options(true),
        TunHelperSmokeEnvironment {
            operator_approved: false,
            platform_supported: true,
            privileges_confirmed: true,
        },
    )
    .unwrap();
    let rendered = report.lines.join("\n");
    assert!(!report.decision.is_allowed());
    assert!(report.runtime_plan.is_none());
    assert!(rendered.contains("system_apply: true"));
    assert!(rendered.contains("apply_blocker: OperatorApprovalRequired"));
    assert!(rendered.contains("runtime_plan: blocked"));
    assert!(!rendered.contains("sudo"));
}

#[test]
fn tun_helper_smoke_report_is_local_only_without_apply() {
    let report = tun_helper_smoke_report(
        &phase_a_helper_options(false),
        TunHelperSmokeEnvironment {
            operator_approved: false,
            platform_supported: cfg!(target_os = "linux"),
            privileges_confirmed: false,
        },
    )
    .unwrap();
    let rendered = report.lines.join("\n");
    assert!(rendered.contains("system_apply: false"));
    assert!(rendered.contains("rollback_journal:"));
    assert!(rendered.contains("default_route: not_touched"));
    assert!(rendered.contains("global_dns: not_touched"));
    assert!(rendered.contains("firewall: not_touched"));
    assert!(!rendered.contains("sudo"));
}

#[test]
fn tun_helper_smoke_rejects_non_documentation_routes() {
    let mut options = phase_a_helper_options(true);
    options.include_route = "10.0.0.0/8".into();
    let err = tun_helper_smoke_report(
        &options,
        TunHelperSmokeEnvironment {
            operator_approved: true,
            platform_supported: true,
            privileges_confirmed: true,
        },
    )
    .unwrap_err()
    .to_string();
    assert!(err.contains("documentation"));
}

#[test]
fn tun_helper_smoke_allows_phase_a_plan_when_all_gates_pass() {
    let report = tun_helper_smoke_report(
        &phase_a_helper_options(true),
        TunHelperSmokeEnvironment {
            operator_approved: true,
            platform_supported: true,
            privileges_confirmed: true,
        },
    )
    .unwrap();
    let rendered = report.lines.join("\n");
    assert!(report.decision.is_allowed());
    assert!(report.runtime_plan.is_some());
    assert!(rendered.contains("apply_allowed: true"));
    assert!(rendered.contains("runtime_plan: available"));
    assert!(rendered.contains("runtime_plan_scope: helper_phase_a_only"));
}

#[test]
fn tun_helper_smoke_blocks_apply_when_rollback_journal_exists() {
    let dir = tempfile::tempdir().unwrap();
    let journal = dir.path().join("rollback.json");
    fs::write(&journal, "{}\n").unwrap();
    let mut options = phase_a_helper_options(true);
    options.rollback_journal = Some(journal);
    let report = tun_helper_smoke_report(
        &options,
        TunHelperSmokeEnvironment {
            operator_approved: true,
            platform_supported: true,
            privileges_confirmed: true,
        },
    )
    .unwrap();
    let rendered = report.lines.join("\n");
    assert!(!report.decision.is_allowed());
    assert!(rendered.contains("apply_blocker: RollbackPlanRequired"));
}

#[test]
fn tun_helper_smoke_writes_structured_rollback_journal() {
    let dir = tempfile::tempdir().unwrap();
    let journal = dir.path().join("rollback.json");
    let mut options = phase_a_helper_options(true);
    options.rollback_journal = Some(journal.clone());
    let report = tun_helper_smoke_report(
        &options,
        TunHelperSmokeEnvironment {
            operator_approved: true,
            platform_supported: true,
            privileges_confirmed: true,
        },
    )
    .unwrap();
    let runtime_plan = report.runtime_plan.as_ref().unwrap();
    write_tun_helper_rollback_journal(
        &options,
        runtime_plan,
        &journal,
        "192.0.2.1",
        "maverick-tun-helper:test-identity",
    )
    .unwrap();
    let raw = fs::read_to_string(&journal).unwrap();
    let parsed: serde_json::Value = serde_json::from_str(&raw).unwrap();
    assert_eq!(parsed["version"], 2);
    assert_eq!(parsed["status"], "pending_rollback");
    assert_eq!(parsed["device"], "mavtun0");
    assert_eq!(
        parsed["device_identity"],
        "maverick-tun-helper:test-identity"
    );
    assert_eq!(parsed["include_route"], TUN_HELPER_DEFAULT_ROUTE);
    assert_eq!(parsed["default_route"], "not_touched");
    assert_eq!(parsed["global_dns"], "not_touched");
    assert_eq!(parsed["firewall"], "not_touched");
    assert_eq!(
        parsed["cleanup_policy"],
        "remove_on_success_retain_on_failed_cleanup"
    );
    assert!(parsed["runtime_plan"]["rollback_actions"].is_array());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            fs::metadata(&journal).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }
}

#[test]
fn tun_helper_rollback_report_is_local_only_without_apply() {
    let dir = tempfile::tempdir().unwrap();
    let journal = write_phase_a_test_journal(dir.path());
    let report = tun_helper_rollback_report(
        &phase_a_rollback_options(false, journal),
        TunHelperSmokeEnvironment {
            operator_approved: false,
            platform_supported: cfg!(target_os = "linux"),
            privileges_confirmed: false,
        },
    )
    .unwrap();
    let rendered = report.lines.join("\n");
    assert!(rendered.contains("tun-helper-rollback"));
    assert!(rendered.contains("system_apply: false"));
    assert!(rendered.contains("rollback: idempotent_cleanup"));
    assert!(rendered.contains("apply_blocker: OperatorApprovalRequired"));
    assert!(rendered.contains("default_route: not_touched"));
    assert!(!rendered.contains("sudo"));
}

#[test]
fn tun_helper_rollback_allows_phase_a_plan_when_all_gates_pass() {
    let dir = tempfile::tempdir().unwrap();
    let journal = write_phase_a_test_journal(dir.path());
    let report = tun_helper_rollback_report(
        &phase_a_rollback_options(true, journal),
        TunHelperSmokeEnvironment {
            operator_approved: true,
            platform_supported: true,
            privileges_confirmed: true,
        },
    )
    .unwrap();
    let rendered = report.lines.join("\n");
    assert!(report.decision.is_allowed());
    assert!(rendered.contains("apply_allowed: true"));
    assert!(rendered.contains("route_probe: 192.0.2.1"));
}

#[test]
fn tun_helper_rollback_rejects_journal_that_touches_default_route() {
    let dir = tempfile::tempdir().unwrap();
    let journal = write_phase_a_test_journal(dir.path());
    let mut parsed: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&journal).unwrap()).unwrap();
    parsed["default_route"] = serde_json::Value::String("modified".into());
    fs::write(&journal, serde_json::to_string_pretty(&parsed).unwrap()).unwrap();
    let err = tun_helper_rollback_report(
        &phase_a_rollback_options(false, journal),
        TunHelperSmokeEnvironment {
            operator_approved: false,
            platform_supported: true,
            privileges_confirmed: false,
        },
    )
    .unwrap_err()
    .to_string();
    assert!(err.contains("default_route"));
}

#[cfg(unix)]
#[test]
fn tun_helper_rollback_rejects_group_readable_journal() {
    use std::os::unix::fs::PermissionsExt;

    let dir = tempfile::tempdir().unwrap();
    let journal = write_phase_a_test_journal(dir.path());
    fs::set_permissions(&journal, fs::Permissions::from_mode(0o640)).unwrap();
    let err = tun_helper_rollback_report(
        &phase_a_rollback_options(false, journal),
        TunHelperSmokeEnvironment {
            operator_approved: false,
            platform_supported: true,
            privileges_confirmed: false,
        },
    )
    .unwrap_err()
    .to_string();
    assert!(err.contains("group or other"));
}

#[cfg(unix)]
#[test]
fn tun_helper_rollback_rejects_symlink_journal() {
    use std::os::unix::fs::symlink;

    let dir = tempfile::tempdir().unwrap();
    let journal = write_phase_a_test_journal(dir.path());
    let link = dir.path().join("rollback-link.json");
    symlink(&journal, &link).unwrap();
    let err = tun_helper_rollback_report(
        &phase_a_rollback_options(false, link),
        TunHelperSmokeEnvironment {
            operator_approved: false,
            platform_supported: true,
            privileges_confirmed: false,
        },
    )
    .unwrap_err()
    .to_string();
    assert!(err.contains("regular file"));
}

#[test]
fn tun_helper_rollback_binds_journal_to_approved_label() {
    let dir = tempfile::tempdir().unwrap();
    let journal = write_phase_a_test_journal(dir.path());
    let mut options = phase_a_rollback_options(false, journal);
    options.approved_host_label = None;
    let err = tun_helper_rollback_report(
        &options,
        TunHelperSmokeEnvironment {
            operator_approved: false,
            platform_supported: true,
            privileges_confirmed: false,
        },
    )
    .unwrap_err()
    .to_string();
    assert!(err.contains("approved_host_label"));
}

fn phase_a_helper_options(apply: bool) -> TunHelperSmokeOptions {
    TunHelperSmokeOptions {
        apply,
        device: "mavtun0".into(),
        include_route: TUN_HELPER_DEFAULT_ROUTE.into(),
        tun_addr: TUN_HELPER_DEFAULT_ADDR.into(),
        approved_host_label: Some("approved-linux-vm".into()),
        proxy_vpn_conflict_checked: true,
        rollback_journal: Some(
            env::temp_dir().join(format!("maverick-test-{}-rollback.json", random_id())),
        ),
    }
}

fn phase_a_preflight_options(journal: PathBuf) -> TunHelperPreflightOptions {
    TunHelperPreflightOptions {
        device: "mavtun0".into(),
        include_route: TUN_HELPER_DEFAULT_ROUTE.into(),
        tun_addr: TUN_HELPER_DEFAULT_ADDR.into(),
        approved_host_label: Some("approved-linux-vm".into()),
        rollback_journal: Some(journal),
    }
}

fn phase_a_rollback_options(apply: bool, journal: PathBuf) -> TunHelperRollbackOptions {
    TunHelperRollbackOptions {
        apply,
        rollback_journal: journal,
        approved_host_label: Some("approved-linux-vm".into()),
        proxy_vpn_conflict_checked: true,
    }
}

fn write_phase_a_test_journal(dir: &Path) -> PathBuf {
    let journal = dir.join("rollback.json");
    let mut options = phase_a_helper_options(true);
    options.rollback_journal = Some(journal.clone());
    let report = tun_helper_smoke_report(
        &options,
        TunHelperSmokeEnvironment {
            operator_approved: true,
            platform_supported: true,
            privileges_confirmed: true,
        },
    )
    .unwrap();
    write_tun_helper_rollback_journal(
        &options,
        report.runtime_plan.as_ref().unwrap(),
        &journal,
        "192.0.2.1",
        "maverick-tun-helper:test-identity",
    )
    .unwrap();
    journal
}
