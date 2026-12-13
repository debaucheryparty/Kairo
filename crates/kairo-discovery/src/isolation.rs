//! Host isolation-capability probing (ADR-0014).
//!
//! ADR-0014 chooses a desktop-session isolation tier per host capability and
//! never silently: **Tier 0** systemd user scope + `setsid` (cgroup v2
//! accounting, `MemoryMax`/`CPUQuota`/`TasksMax`), **Tier 1** rootless podman
//! (one container per session, needs unprivileged user namespaces), **Tier 2**
//! rootful podman / per-session microVM (needs operator-granted root).
//!
//! This module only *reads* host state: files under `/proc` and `/sys`, PATH
//! lookups, and strictly bounded `systemctl`/`podman` queries. It never spawns
//! a workload and never mutates host configuration. The functional
//! `systemd-run --user --scope` probe that actually launches a transient unit
//! lives in `kairo-core::scope`, so discovery stays read-only.

use std::fs;
use std::path::{Path, PathBuf};

use crate::process_util::run_with_timeout;
use std::process::Command;
use std::time::Duration;

const PROBE_TIMEOUT: Duration = Duration::from_millis(750);
const PODMAN_PROBE_TIMEOUT: Duration = Duration::from_millis(1500);

/// Raw namespace/cgroup capabilities plus the resolved ADR-0014 isolation
/// tiers for this host.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct IsolationReport {
    pub cgroup_v2: bool,
    pub cgroup_v1: bool,
    pub cgroup_controllers: Vec<String>,
    pub user_namespaces: bool,
    pub pid_namespaces: bool,
    pub mount_namespaces: bool,
    pub network_namespaces: bool,
    pub unprivileged_user_namespaces_allowed: bool,
    pub restriction_reason: String,
    /// `systemd-run` (or `systemd-run` on PATH) is installed.
    pub systemd_run_available: bool,
    /// A systemd *user* manager is reachable for this session.
    pub systemd_user_manager: bool,
    /// `systemd-run --user --scope` prerequisites are satisfied (Tier 0).
    pub systemd_user_scope_available: bool,
    /// Controllers are delegated to the user's cgroup subtree.
    pub cgroup_delegated: bool,
    /// The `memory` controller is available for `MemoryMax=`.
    pub cgroup_memory_controller: bool,
    /// `podman` is installed.
    pub podman_available: bool,
    /// `podman info` reports a rootless runtime.
    pub podman_rootless: bool,
    /// Tier 0 (systemd user scope) can be used on this host.
    pub tier0_available: bool,
    /// Tier 0 can enforce `MemoryMax` (cgroup v2 memory delegation present).
    pub tier0_enforces_memory_limits: bool,
    /// Human-readable Tier 0 status, including what is missing when down.
    pub tier0_detail: String,
    /// Tier 1 (rootless podman) can be used on this host.
    pub tier1_available: bool,
    /// Human-readable Tier 1 status, including what is missing when down.
    pub tier1_detail: String,
    /// Tier 2 (rootful podman / per-session microVM) availability.
    pub tier2_available: bool,
    /// Exact reason Tier 2 is unavailable/deferred on this host.
    pub tier2_detail: String,
    /// Best isolation tier for *untrusted desktop sessions* (`Some(1)` rootless
    /// podman, `Some(0)` systemd scope, `None` = shared process group only).
    pub preferred_tier: Option<u8>,
}

impl IsolationReport {
    /// Probes the host. Never fails: every missing file, restricted path or
    /// timed-out subcommand degrades to an honest `false` plus a reason.
    #[must_use]
    pub fn probe() -> Self {
        if !cfg!(target_os = "linux") {
            let mut report = IsolationReport {
                restriction_reason: "Platform does not use Linux namespaces or cgroups".to_string(),
                ..Default::default()
            };
            report.resolve_tiers();
            return report;
        }

        let (cgroup_v2, cgroup_v1, cgroup_controllers) = detect_cgroups();
        let (user_namespaces, pid_namespaces, mount_namespaces, network_namespaces) =
            detect_namespaces();
        let (unprivileged_user_namespaces_allowed, restriction_reason) =
            detect_unprivileged_userns_restrictions(user_namespaces);

        let systemd_run_available = find_in_path("systemd-run").is_some();
        // The liveness probe may materialize the per-user socket, so it runs
        // before the socket check.
        let user_manager_probe = systemd_run_available && probe_systemd_user_scope();
        let systemd_user_manager = detect_systemd_user_manager() || user_manager_probe;
        let systemd_user_scope_available =
            systemd_run_available && systemd_user_manager && user_manager_probe;
        let cgroup_delegated = detect_cgroup_delegation(cgroup_v2);
        let cgroup_memory_controller = cgroup_controllers.iter().any(|c| c == "memory");
        let podman_available = find_in_path("podman").is_some();
        let podman_rootless = podman_available && detect_podman_rootless();

        let mut report = IsolationReport {
            cgroup_v2,
            cgroup_v1,
            cgroup_controllers,
            user_namespaces,
            pid_namespaces,
            mount_namespaces,
            network_namespaces,
            unprivileged_user_namespaces_allowed,
            restriction_reason,
            systemd_run_available,
            systemd_user_manager,
            systemd_user_scope_available,
            cgroup_delegated,
            cgroup_memory_controller,
            podman_available,
            podman_rootless,
            tier0_available: false,
            tier0_enforces_memory_limits: false,
            tier0_detail: String::new(),
            tier1_available: false,
            tier1_detail: String::new(),
            tier2_available: false,
            tier2_detail: String::new(),
            preferred_tier: None,
        };
        report.resolve_tiers();
        report
    }

    /// Recomputes every derived tier field from the raw probe inputs.
    ///
    /// Pure and deterministic: the same raw booleans always yield the same
    /// tiers and detail strings, which is what lets downgrade reporting be
    /// tested without a matching host.
    pub fn resolve_tiers(&mut self) {
        self.tier2_available = false;
        self.tier2_detail = "Tier 2 (per-session microVM: Firecracker/Cloud Hypervisor) is \
            unavailable and deferred: it requires root-provisioned host-level setup plus \
            /dev/kvm with nested virtualization, which is not exposed on VPS hosts and is a \
            separate approval-gated operation (ADR-0014, SEC-11)"
            .to_string();

        let mut missing_tier0 = Vec::new();
        if !self.systemd_run_available {
            missing_tier0.push("systemd-run is not installed");
        }
        if !self.systemd_user_manager {
            missing_tier0.push("no systemd user manager ($XDG_RUNTIME_DIR/systemd/private absent)");
        }
        if self.systemd_run_available
            && self.systemd_user_manager
            && !self.systemd_user_scope_available
        {
            missing_tier0.push("systemd-run --user --scope probe failed");
        }
        if !self.cgroup_v2 {
            missing_tier0.push("cgroup v2 unified hierarchy is not mounted");
        }
        self.tier0_available = missing_tier0.is_empty();
        self.tier0_enforces_memory_limits =
            self.tier0_available && self.cgroup_memory_controller && self.cgroup_delegated;
        self.tier0_detail = if self.tier0_available {
            if self.tier0_enforces_memory_limits {
                "Tier 0 available: transient systemd user scopes enforce \
                 MemoryMax/CPUQuota/TasksMax through delegated cgroup v2"
                    .to_string()
            } else {
                "Tier 0 available with best-effort limits: systemd user scopes are usable but \
                 cgroup v2 memory delegation is missing, so MemoryMax/CPUQuota are \
                 best-effort while TasksMax and tree teardown still apply (ADR-0014)"
                    .to_string()
            }
        } else {
            format!("Tier 0 unavailable: {}", missing_tier0.join("; "))
        };

        let tier1_detail = if !self.podman_available {
            "Tier 1 unavailable: podman is not installed".to_string()
        } else if !self.podman_rootless {
            "Tier 1 unavailable: podman is installed but not rootless (rootful podman is Tier 2 \
             and requires operator-granted root)"
                .to_string()
        } else if !self.unprivileged_user_namespaces_allowed {
            format!(
                "Tier 1 unavailable: unprivileged user namespaces are blocked ({})",
                self.restriction_reason
            )
        } else {
            "Tier 1 available: rootless podman with unprivileged user namespaces \
             (fuse-overlayfs may be required below kernel 5.13)"
                .to_string()
        };
        self.tier1_available = self.podman_available
            && self.podman_rootless
            && self.unprivileged_user_namespaces_allowed;
        self.tier1_detail = tier1_detail;

        // ADR-0014 prefers a container per desktop session (Tier 1) and falls
        // back to a systemd user scope (Tier 0) where user namespaces are
        // blocked. `None` means only a shared process group is available.
        self.preferred_tier = if self.tier1_available {
            Some(1)
        } else if self.tier0_available {
            Some(0)
        } else {
            None
        };
    }

    /// Stable label for the preferred tier; used in capability reports.
    #[must_use]
    pub fn preferred_tier_label(&self) -> &'static str {
        match self.preferred_tier {
            Some(1) => "tier1-rootless-podman",
            Some(0) => "tier0-systemd-user-scope",
            _ => "process-group-fallback",
        }
    }

    /// Whether the chosen tier can enforce memory/cpu limits, as opposed to
    /// merely accounting for them (ADR-0014 requires this to be stated).
    #[must_use]
    pub fn limits_are_enforced(&self) -> bool {
        match self.preferred_tier {
            Some(1) => self.tier1_available,
            Some(0) => self.tier0_enforces_memory_limits,
            _ => false,
        }
    }
}

/// Probes the host and returns the isolation report.
#[must_use]
pub fn detect() -> IsolationReport {
    IsolationReport::probe()
}

fn detect_cgroups() -> (bool, bool, Vec<String>) {
    let controllers_file = Path::new("/sys/fs/cgroup/cgroup.controllers");
    if controllers_file.exists() {
        let controllers = fs::read_to_string(controllers_file)
            .map(|s| s.split_whitespace().map(String::from).collect())
            .unwrap_or_default();
        return (true, false, controllers);
    }

    let cgroup_v1_legacy = Path::new("/sys/fs/cgroup/memory").exists()
        || Path::new("/sys/fs/cgroup/cpu").exists()
        || Path::new("/proc/cgroups").exists();

    (false, cgroup_v1_legacy, Vec::new())
}

fn detect_namespaces() -> (bool, bool, bool, bool) {
    let ns_dir = Path::new("/proc/self/ns");
    if !ns_dir.exists() {
        return (false, false, false, false);
    }

    let user = ns_dir.join("user").exists();
    let pid = ns_dir.join("pid").exists();
    let mnt = ns_dir.join("mnt").exists();
    let net = ns_dir.join("net").exists();

    (user, pid, mnt, net)
}

fn detect_unprivileged_userns_restrictions(user_ns_supported: bool) -> (bool, String) {
    if !user_ns_supported {
        return (false, "Kernel lacks CONFIG_USER_NS".to_string());
    }

    // Debian / hardened kernel restriction check
    if let Ok(val) = fs::read_to_string("/proc/sys/kernel/unprivileged_userns_clone")
        && val.trim() == "0"
    {
        return (
            false,
            "Disabled via kernel.unprivileged_userns_clone sysctl".to_string(),
        );
    }

    // Zero limit restriction check
    if let Ok(val) = fs::read_to_string("/proc/sys/user/max_user_namespaces")
        && val.trim() == "0"
    {
        return (
            false,
            "Disabled via user.max_user_namespaces sysctl (limit is 0)".to_string(),
        );
    }

    // Ubuntu 24.04+ AppArmor unprivileged user namespace restriction
    if let Ok(val) = fs::read_to_string("/proc/sys/kernel/apparmor_restrict_unprivileged_userns")
        && val.trim() == "1"
    {
        return (
            false,
            "Restricted by AppArmor unprivileged userns policy".to_string(),
        );
    }

    (true, String::new())
}

/// Resolves `bin` on `PATH` without spawning a shell.
fn find_in_path(bin: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|dir| dir.join(bin))
        .find(|candidate| is_executable(candidate))
}

fn is_executable(path: &Path) -> bool {
    let Ok(metadata) = fs::metadata(path) else {
        return false;
    };
    if !metadata.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        metadata.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        true
    }
}

fn detect_systemd_user_manager() -> bool {
    let Some(runtime_dir) = std::env::var_os("XDG_RUNTIME_DIR") else {
        return false;
    };
    if runtime_dir.is_empty() {
        return false;
    }
    Path::new(&runtime_dir)
        .join("systemd")
        .join("private")
        .exists()
}

/// Read-only liveness check for the user manager: `systemctl --user
/// show-environment` needs a working user instance but launches nothing.
fn probe_systemd_user_scope() -> bool {
    let mut cmd = Command::new("systemctl");
    cmd.args(["--user", "show-environment"]);
    run_with_timeout(cmd, PROBE_TIMEOUT).is_some_and(|out| out.status.success())
}

/// cgroup v2 delegates controllers into the user's subtree; if
/// `cgroup.controllers` is non-empty for our own cgroup, the user manager can
/// apply `MemoryMax`/`CPUQuota` to transient scopes.
fn detect_cgroup_delegation(cgroup_v2: bool) -> bool {
    if !cgroup_v2 {
        return false;
    }
    let Ok(contents) = fs::read_to_string("/proc/self/cgroup") else {
        return false;
    };
    let Some(relative) = contents.lines().find_map(|line| line.strip_prefix("0::")) else {
        return false;
    };
    let base = Path::new("/sys/fs/cgroup").join(relative.trim_start_matches('/'));
    fs::read_to_string(base.join("cgroup.controllers"))
        .map(|value| !value.trim().is_empty())
        .unwrap_or(false)
}

fn detect_podman_rootless() -> bool {
    let mut cmd = Command::new("podman");
    cmd.args(["info", "--format", "{{.Host.Security.Rootless}}"]);
    run_with_timeout(cmd, PODMAN_PROBE_TIMEOUT).is_some_and(|out| {
        out.status.success() && String::from_utf8_lossy(&out.stdout).trim() == "true"
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn both_tiers_report() -> IsolationReport {
        IsolationReport {
            cgroup_v2: true,
            user_namespaces: true,
            unprivileged_user_namespaces_allowed: true,
            systemd_run_available: true,
            systemd_user_manager: true,
            systemd_user_scope_available: true,
            cgroup_delegated: true,
            cgroup_memory_controller: true,
            cgroup_controllers: vec!["memory".to_string(), "pids".to_string()],
            podman_available: true,
            podman_rootless: true,
            ..Default::default()
        }
    }

    #[test]
    fn test_detect_does_not_panic() {
        let rep = detect();
        // Tier 2 is permanently deferred by ADR-0014.
        assert!(!rep.tier2_available);
        assert!(rep.tier2_detail.contains("microVM"));
    }

    #[test]
    fn test_unprivileged_userns_restrictions_with_no_support() {
        let (allowed, reason) = detect_unprivileged_userns_restrictions(false);
        assert!(!allowed);
        assert!(reason.contains("CONFIG_USER_NS"));
    }

    #[test]
    fn test_unprivileged_userns_parsing_logic() {
        assert_eq!(
            detect_unprivileged_userns_restrictions(false),
            (false, "Kernel lacks CONFIG_USER_NS".to_string())
        );
    }

    #[test]
    fn resolve_prefers_rootless_podman_then_scope() {
        let mut rep = both_tiers_report();
        rep.resolve_tiers();
        assert!(rep.tier0_available);
        assert!(rep.tier1_available);
        assert_eq!(rep.preferred_tier, Some(1));
        assert_eq!(rep.preferred_tier_label(), "tier1-rootless-podman");

        let mut no_userns = both_tiers_report();
        no_userns.unprivileged_user_namespaces_allowed = false;
        no_userns.restriction_reason = "Restricted by AppArmor unprivileged userns policy".into();
        no_userns.resolve_tiers();
        assert!(!no_userns.tier1_available);
        assert!(no_userns.tier1_detail.contains("AppArmor"));
        assert!(no_userns.tier0_available);
        assert_eq!(no_userns.preferred_tier, Some(0));
    }

    #[test]
    fn resolve_reports_downgrade_reasons() {
        let mut rep = both_tiers_report();
        rep.systemd_user_manager = false;
        rep.cgroup_v2 = false;
        rep.podman_available = false;
        rep.podman_rootless = false;
        rep.resolve_tiers();
        assert!(!rep.tier0_available);
        assert!(rep.tier0_detail.contains("systemd user manager"));
        assert!(rep.tier0_detail.contains("cgroup v2"));
        assert!(!rep.tier1_available);
        assert!(rep.tier1_detail.contains("not installed"));
        assert_eq!(rep.preferred_tier, None);
        assert_eq!(rep.preferred_tier_label(), "process-group-fallback");
        assert!(!rep.limits_are_enforced());
    }

    #[test]
    fn tier0_without_delegation_is_best_effort() {
        let mut rep = both_tiers_report();
        rep.cgroup_delegated = false;
        rep.resolve_tiers();
        assert!(rep.tier0_available);
        assert!(!rep.tier0_enforces_memory_limits);
        assert!(rep.tier0_detail.contains("best-effort"));
    }
}
