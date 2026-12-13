//! Isolation tier end-to-end coverage (ADR-0014).
//!
//! Verifies that host capability detection, launch-spec generation for Tier 0
//! (systemd user scope) and Tier 1 (rootless podman), honest downgrade
//! reporting, and teardown cleanup all agree with each other on a real host.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;
use std::time::Duration;

use kairo_core::scope::{
    DEFAULT_TERM_GRACE, IsolationTier, ResourceBounds, ScopeCategory, build_launch_spec,
    build_process_group_spec, build_tier0_spec, build_tier1_spec, host_isolation,
    process_group_members, selected_tier, systemd_user_scope_available, teardown_scoped,
};
use kairo_core::{
    ManagedServiceSpec, ManagedUserspace, RestartPolicy, ServiceState, ServiceSupervisor,
};
use kairo_discovery::IsolationReport;
use tempfile::TempDir;

fn bounded_defaults() -> ResourceBounds {
    ResourceBounds::default()
        .with_memory_max_bytes(256 * 1024 * 1024)
        .with_cpu_quota_percent(50)
        .with_tasks_max(48)
}

/// The report must be internally consistent: a tier may only be advertised as
/// available when every prerequisite it depends on is present.
#[test]
fn detected_tiers_are_internally_consistent() {
    let report = IsolationReport::probe();

    if report.tier0_available {
        assert!(report.systemd_run_available);
        assert!(report.systemd_user_manager);
        assert!(report.systemd_user_scope_available);
        assert!(report.cgroup_v2);
        assert!(report.tier0_detail.contains("Tier 0 available"));
    } else {
        assert!(
            report.tier0_detail.contains("unavailable"),
            "tier0 detail must state the downgrade: {}",
            report.tier0_detail
        );
        assert!(!report.tier0_detail.is_empty());
    }

    if report.tier1_available {
        assert!(report.podman_available);
        assert!(report.podman_rootless);
        assert!(report.unprivileged_user_namespaces_allowed);
        assert!(report.tier1_detail.contains("Tier 1 available"));
    } else {
        assert!(
            report.tier1_detail.contains("unavailable"),
            "tier1 detail must state the downgrade: {}",
            report.tier1_detail
        );
    }

    // Tier 2 is deferred by ADR-0014 and never advertised as available.
    assert!(!report.tier2_available);
    assert!(
        report.tier2_detail.contains("microVM") && report.tier2_detail.contains("deferred"),
        "tier2 must carry its exact deferral reason: {}",
        report.tier2_detail
    );

    // Preference order is rootless podman, then systemd scope, then fallback.
    match report.preferred_tier {
        Some(1) => assert!(report.tier1_available),
        Some(0) => {
            assert!(report.tier0_available);
            assert!(!report.tier1_available);
        }
        _ => assert!(!report.tier0_available && !report.tier1_available),
    }
    assert!(
        report
            .preferred_tier_label()
            .starts_with(if report.tier1_available {
                "tier1"
            } else if report.tier0_available {
                "tier0"
            } else {
                "process-group"
            })
    );
}

/// The cached host report used by core must agree with a fresh probe.
#[test]
fn cached_host_report_matches_probe_shape() {
    let cached = host_isolation();
    assert!(!cached.tier2_available);
    assert!(!cached.preferred_tier_label().is_empty());
    let fresh = IsolationReport::probe();
    assert_eq!(
        cached.preferred_tier_label(),
        fresh.preferred_tier_label(),
        "cached and fresh probes must agree"
    );
}

/// Missing prerequisites must produce explicit, specific downgrade reasons.
#[test]
fn missing_prerequisites_report_exact_downgrade_reasons() {
    let mut report = IsolationReport {
        cgroup_v2: true,
        cgroup_controllers: vec!["memory".to_string(), "pids".to_string()],
        user_namespaces: true,
        unprivileged_user_namespaces_allowed: false,
        restriction_reason: "Restricted by AppArmor unprivileged userns policy".to_string(),
        systemd_run_available: true,
        systemd_user_manager: false,
        systemd_user_scope_available: false,
        cgroup_delegated: false,
        podman_available: true,
        podman_rootless: true,
        ..Default::default()
    };
    report.resolve_tiers();

    assert!(!report.tier0_available);
    assert!(report.tier0_detail.contains("systemd user manager"));
    assert!(
        !report.tier1_available,
        "AppArmor userns block must disable Tier 1"
    );
    assert!(report.tier1_detail.contains("AppArmor"));
    assert_eq!(report.preferred_tier, None);
    assert_eq!(report.preferred_tier_label(), "process-group-fallback");

    // No podman at all is a different, equally explicit reason.
    let mut no_podman = IsolationReport {
        unprivileged_user_namespaces_allowed: true,
        user_namespaces: true,
        ..Default::default()
    };
    no_podman.resolve_tiers();
    assert!(!no_podman.tier1_available);
    assert!(no_podman.tier1_detail.contains("not installed"));
    assert!(
        no_podman
            .tier0_detail
            .contains("systemd-run is not installed")
    );
}

/// Tier 0 specs must carry the resource bounds systemd applies.
#[test]
fn tier0_spec_bounds_are_composed_for_systemd() {
    let bounds = bounded_defaults();
    let spec = build_tier0_spec(
        ScopeCategory::Service,
        "isolation-e2e",
        "/bin/sh",
        &["-c".to_string(), "true".to_string()],
        bounds,
    );

    assert_eq!(spec.tier, IsolationTier::Tier0SystemdScope);
    assert_eq!(spec.program, "systemd-run");
    assert!(spec.args.contains(&"--user".to_string()));
    assert!(spec.args.contains(&"--scope".to_string()));
    assert!(spec.args.contains(&"--collect".to_string()));
    assert!(spec.args.contains(&"MemoryMax=268435456".to_string()));
    assert!(spec.args.contains(&"CPUQuota=50%".to_string()));
    assert!(spec.args.contains(&"TasksMax=48".to_string()));
    assert!(!spec.args.iter().any(|a| a == "--pty"));
    let unit = spec.scope_unit.as_deref().unwrap_or_default();
    assert!(unit.starts_with("kairo-svc-isolation-e2e-"));
    assert!(unit.ends_with(".scope"));

    // The bounds must precede the `--` program separator.
    let separator = spec.args.iter().position(|a| a == "--").unwrap_or(0);
    assert!(separator > 0);
    assert!(spec.args[..separator].contains(&"MemoryMax=268435456".to_string()));
    assert_eq!(
        spec.args[separator + 1..].to_vec(),
        vec!["/bin/sh".to_string(), "-c".to_string(), "true".to_string()]
    );
}

/// Tier 1 specs must stay rootless, disposable, and inside the same bounds.
#[test]
fn tier1_spec_is_rootless_podman_with_bounds() {
    let spec = build_tier1_spec(
        ScopeCategory::App,
        "sway-session",
        "localhost/kairo-desktop:test",
        "sway",
        &["--config".to_string(), "/run/kairo/sway.conf".to_string()],
        bounded_defaults(),
    );

    assert_eq!(spec.tier, IsolationTier::Tier1RootlessPodman);
    assert_eq!(spec.program, "podman");
    assert_eq!(spec.args.first().map(String::as_str), Some("run"));
    assert!(spec.args.contains(&"--rm".to_string()));
    assert!(spec.args.contains(&"--userns=keep-id".to_string()));
    assert!(spec.args.contains(&"--cap-drop=ALL".to_string()));
    assert!(spec.args.contains(&"--memory=268435456".to_string()));
    assert!(spec.args.contains(&"--cpus=0.50".to_string()));
    assert!(spec.args.contains(&"--pids-limit=48".to_string()));
    assert!(
        spec.args
            .iter()
            .any(|a| a == "localhost/kairo-desktop:test")
    );
    assert!(
        spec.scope_unit.is_none(),
        "containers are not systemd units"
    );
    let container = spec.container_name.as_deref().unwrap_or_default();
    assert!(container.starts_with("kairo-app-sway-session-"));
}

/// The default launch path must match the detected capability, never claiming
/// a tier the host cannot provide.
#[test]
fn launch_spec_matches_detected_capability() {
    let spec = build_launch_spec(
        ScopeCategory::Service,
        "auto-tier",
        "/bin/true",
        &[],
        ResourceBounds::default(),
    );

    if systemd_user_scope_available() {
        assert_eq!(selected_tier(), IsolationTier::Tier0SystemdScope);
        assert_eq!(spec.tier, IsolationTier::Tier0SystemdScope);
        assert_eq!(spec.program, "systemd-run");
        assert!(spec.scope_unit.is_some());
        assert!(spec.args.contains(&"TasksMax=256".to_string()));
    } else {
        assert_eq!(selected_tier(), IsolationTier::ProcessGroupFallback);
        assert_eq!(spec.tier, IsolationTier::ProcessGroupFallback);
        assert_eq!(spec.program, "/bin/true");
        assert!(spec.scope_unit.is_none());
        assert_eq!(
            host_isolation().preferred_tier_label(),
            "process-group-fallback"
        );
    }
}

/// A stopped service must leave no process behind in its group or scope.
#[tokio::test]
async fn stop_leaves_no_orphan_processes() {
    let temp = TempDir::new().expect("tempdir");
    let space = Arc::new(ManagedUserspace::init(temp.path()).expect("userspace"));
    let supervisor = Arc::new(
        ServiceSupervisor::new(space, Duration::from_millis(50))
            .with_resource_bounds(bounded_defaults()),
    );
    assert_eq!(supervisor.resource_bounds().tasks_max, 48);

    let spec = ManagedServiceSpec {
        name: "isolation-e2e-orphans".to_string(),
        description: "spawns a background child to prove teardown".to_string(),
        command: "/bin/sh".to_string(),
        args: vec!["-c".to_string(), "sleep 30 & sleep 30 & wait".to_string()],
        working_dir: None,
        env: Vec::new(),
        restart_policy: RestartPolicy::Never,
        autostart: false,
    };
    supervisor.define_service(spec).expect("define service");
    supervisor
        .start_service("isolation-e2e-orphans")
        .await
        .expect("start");

    // Wait for the supervisor to report a live PID.
    let mut pid = None;
    for _ in 0..100 {
        if let Some(status) = supervisor
            .list()
            .into_iter()
            .find(|status| status.name == "isolation-e2e-orphans")
            && status.state == ServiceState::Running
        {
            pid = status.pid;
            if pid.is_some() {
                break;
            }
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let pid = pid.expect("service must report a pid");
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert!(
        !process_group_members(pid).is_empty(),
        "the service must have live group members before teardown"
    );

    supervisor
        .stop_service("isolation-e2e-orphans")
        .await
        .expect("stop");

    assert!(
        process_group_members(pid).is_empty(),
        "stop leaked processes: {:?}",
        process_group_members(pid)
    );
    let status = supervisor
        .list()
        .into_iter()
        .find(|status| status.name == "isolation-e2e-orphans")
        .expect("status");
    assert_eq!(status.pid, None);
    assert!(matches!(
        status.state,
        ServiceState::Stopped | ServiceState::Exited
    ));
}

/// Direct teardown of a bare process group must also be deterministic.
#[tokio::test]
async fn teardown_of_bare_process_group_is_verified() {
    let spec = build_process_group_spec(
        "/bin/sh",
        &["-c".to_string(), "sleep 30 & sleep 30 & wait".to_string()],
        ResourceBounds::default(),
    );
    let mut cmd = spec.to_tokio_command();
    cmd.stdout(std::process::Stdio::null());
    cmd.stderr(std::process::Stdio::null());
    let Ok(mut child) = cmd.spawn() else {
        return;
    };
    let Some(pid) = child.id() else {
        return;
    };
    std::thread::sleep(Duration::from_millis(200));
    assert!(!process_group_members(pid).is_empty());

    let report = teardown_scoped(Some(pid), None, DEFAULT_TERM_GRACE);
    assert!(report.group_addressed);
    assert!(report.group_cleared, "survivors: {:?}", report.survivors);
    assert!(process_group_members(pid).is_empty());

    let _ = child.start_kill();
    let _ = child.try_wait();
}
