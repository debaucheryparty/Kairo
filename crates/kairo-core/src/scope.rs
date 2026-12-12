//! Rootless host process scope isolation helpers (ADR-0014).
//!
//! Isolation is chosen per host capability and never silently:
//!
//! * **Tier 0** — `systemd-run --user --scope` transient user scopes with
//!   cgroup accounting and resource bounds (`MemoryMax`, `CPUQuota`,
//!   `TasksMax`) plus `--collect` tree teardown. Used when a systemd user
//!   manager is reachable (`XDG_RUNTIME_DIR/systemd/private`).
//! * **Tier 1** — rootless `podman run --rm --userns=keep-id` one container per
//!   session, usable when unprivileged user namespaces work. Containers are
//!   opt-in because they need an image; [`build_tier1_spec`] produces the
//!   command specification without spawning anything.
//! * **Tier 2** — rootful podman / per-session microVM. Deferred: it requires
//!   operator-granted root, so it is never selected implicitly.
//!
//! When no cgroup-based tier is usable (headless containers, CI, macOS,
//! Windows), workloads fall back to isolated process groups
//! (`process_group(0)`) with `setrlimit(RLIMIT_CORE = 0)` hardening, and
//! [`teardown_scoped`] still guarantees the group is empty before returning.

#[cfg(target_os = "linux")]
use std::path::Path;
#[cfg(target_os = "linux")]
use std::process::{Command as StdCommand, Stdio};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;
#[cfg(target_os = "linux")]
use std::time::Instant;

use tokio::process::Command as TokioCommand;

use kairo_discovery::IsolationReport;

static UNIT_SEQ: AtomicU64 = AtomicU64::new(1);

/// Default task/thread ceiling for a managed workload.
pub const DEFAULT_TASKS_MAX: u64 = 256;

/// Default grace period before escalating from SIGTERM to SIGKILL.
pub const DEFAULT_TERM_GRACE: Duration = Duration::from_millis(1500);

/// Short grace used when cleaning up descendants of a child that already
/// exited, so GUI/PTY teardown paths stay responsive.
pub const CLEANUP_GRACE: Duration = Duration::from_millis(750);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScopeCategory {
    Service,
    Pty,
    App,
}

impl ScopeCategory {
    #[must_use]
    pub fn prefix(self) -> &'static str {
        match self {
            Self::Service => "svc",
            Self::Pty => "pty",
            Self::App => "app",
        }
    }
}

/// ADR-0014 isolation tiers as selectable by Kairo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IsolationTier {
    /// `systemd-run --user --scope` transient user scope.
    Tier0SystemdScope,
    /// Rootless `podman run --rm --userns=keep-id` container.
    Tier1RootlessPodman,
    /// Rootful podman or a per-session microVM; deferred, needs granted root.
    Tier2MicroVm,
    /// Process-group + rlimit fallback with no cgroup accounting.
    ProcessGroupFallback,
}

impl IsolationTier {
    /// Stable label for logs and capability reports.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Tier0SystemdScope => "tier0-systemd-user-scope",
            Self::Tier1RootlessPodman => "tier1-rootless-podman",
            Self::Tier2MicroVm => "tier2-microvm",
            Self::ProcessGroupFallback => "process-group-fallback",
        }
    }

    /// Whether Kairo can use this tier on this host without new privileges.
    #[must_use]
    pub fn is_available(self) -> bool {
        match self {
            Self::Tier0SystemdScope => systemd_user_scope_available(),
            Self::Tier1RootlessPodman => host_isolation().tier1_available,
            Self::Tier2MicroVm | Self::ProcessGroupFallback => false,
        }
    }

    /// Whether the tier needs operator-granted root (approval-gated).
    #[must_use]
    pub fn requires_root(self) -> bool {
        matches!(self, Self::Tier2MicroVm)
    }
}

/// Resource ceiling applied to a managed workload.
///
/// `MemoryMax`/`CPUQuota`/`TasksMax` are systemd properties for Tier 0; the
/// same bounds become `--memory`/`--cpus`/`--pids-limit` for Tier 1.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ResourceBounds {
    pub memory_max_bytes: Option<u64>,
    /// `CPUQuota` percentage; 100 = one full CPU, 250 = 2.5 CPUs.
    pub cpu_quota_percent: Option<u32>,
    pub tasks_max: u64,
}

impl Default for ResourceBounds {
    fn default() -> Self {
        Self {
            memory_max_bytes: None,
            cpu_quota_percent: None,
            tasks_max: DEFAULT_TASKS_MAX,
        }
    }
}

impl ResourceBounds {
    /// Task-ceiling-only bounds, the historical Tier 0 behaviour.
    #[must_use]
    pub fn tasks_only(tasks_max: u64) -> Self {
        Self {
            tasks_max,
            ..Self::default()
        }
    }

    #[must_use]
    pub fn with_memory_max_bytes(mut self, bytes: u64) -> Self {
        if bytes > 0 {
            self.memory_max_bytes = Some(bytes);
        }
        self
    }

    #[must_use]
    pub fn with_cpu_quota_percent(mut self, percent: u32) -> Self {
        if percent > 0 {
            self.cpu_quota_percent = Some(percent);
        }
        self
    }

    #[must_use]
    pub fn with_tasks_max(mut self, tasks_max: u64) -> Self {
        self.tasks_max = tasks_max.max(1);
        self
    }

    /// `-p` values for `systemd-run --user --scope`, in a deterministic order.
    #[must_use]
    pub fn systemd_properties(&self) -> Vec<String> {
        let mut props = Vec::new();
        if let Some(bytes) = self.memory_max_bytes {
            props.push(format!("MemoryMax={bytes}"));
        }
        if let Some(percent) = self.cpu_quota_percent {
            props.push(format!("CPUQuota={percent}%"));
        }
        props.push(format!("TasksMax={}", self.tasks_max.max(1)));
        props
    }

    /// Equivalent limits for `podman run`, in a deterministic order.
    #[must_use]
    pub fn podman_args(&self) -> Vec<String> {
        let mut args = Vec::new();
        if let Some(bytes) = self.memory_max_bytes {
            args.push(format!("--memory={bytes}"));
        }
        if let Some(percent) = self.cpu_quota_percent {
            // CPUQuota percent -> fractional cores, e.g. 250% -> "2.50".
            args.push(format!("--cpus={}.{:02}", percent / 100, percent % 100));
        }
        args.push(format!("--pids-limit={}", self.tasks_max.max(1)));
        args
    }
}

/// A fully resolved launch specification for one managed workload.
///
/// Building a spec never spawns anything, which makes tier selection and
/// resource-bound composition directly testable.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScopedCommandSpec {
    pub tier: IsolationTier,
    pub program: String,
    pub args: Vec<String>,
    /// Transient systemd unit for Tier 0.
    pub scope_unit: Option<String>,
    /// Container name for Tier 1.
    pub container_name: Option<String>,
    pub resource_bounds: ResourceBounds,
}

impl ScopedCommandSpec {
    /// Materializes the spec as a `tokio::process::Command`, applying the Unix
    /// process-group + core-dump hardening that every tier relies on.
    #[must_use]
    pub fn to_tokio_command(&self) -> TokioCommand {
        let mut cmd = TokioCommand::new(&self.program);
        cmd.args(&self.args);
        if self.tier == IsolationTier::Tier0SystemdScope
            && std::env::var_os("DBUS_SESSION_BUS_ADDRESS").is_none()
            && let Some(runtime_dir) = std::env::var_os("XDG_RUNTIME_DIR")
        {
            let socket = std::path::PathBuf::from(runtime_dir).join("bus");
            if let Some(path) = socket.to_str() {
                cmd.env("DBUS_SESSION_BUS_ADDRESS", format!("unix:path={path}"));
            }
        }
        apply_unix_process_fallback(&mut cmd);
        cmd
    }
}

/// Probes the host once per process and caches the ADR-0014 tier report.
#[must_use]
pub fn host_isolation() -> &'static IsolationReport {
    static REPORT: OnceLock<IsolationReport> = OnceLock::new();
    REPORT.get_or_init(IsolationReport::probe)
}

/// The tier used by [`build_launch_spec`] for ordinary (non-container)
/// workloads: Tier 0 where functional, process-group fallback otherwise.
///
/// Tier 1 is never selected implicitly here because it needs a caller-supplied
/// container image; use [`build_tier1_spec`] explicitly for that.
#[must_use]
pub fn selected_tier() -> IsolationTier {
    if systemd_user_scope_available() {
        IsolationTier::Tier0SystemdScope
    } else {
        IsolationTier::ProcessGroupFallback
    }
}

fn sanitize_label(label: &str) -> String {
    let mut clean: String = label
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '-'
            }
        })
        .collect();
    clean = clean.trim_matches('-').to_string();
    if clean.len() > 28 {
        clean.truncate(28);
        clean = clean.trim_end_matches('-').to_string();
    }
    if clean.is_empty() {
        clean = "proc".to_string();
    }
    clean
}

/// Stable, collision-free slug shared by scope units and container names.
#[must_use]
pub fn next_scope_slug(category: ScopeCategory, label: &str) -> String {
    let seq = UNIT_SEQ.fetch_add(1, Ordering::Relaxed);
    format!(
        "kairo-{}-{}-{}-{}",
        category.prefix(),
        sanitize_label(label),
        std::process::id(),
        seq
    )
}

#[must_use]
pub fn next_scope_unit(category: ScopeCategory, label: &str) -> String {
    format!("{}.scope", next_scope_slug(category, label))
}

/// Probes once per process whether `systemd-run --user --scope` is functional.
#[must_use]
pub fn systemd_user_scope_available() -> bool {
    static AVAILABLE: OnceLock<bool> = OnceLock::new();
    *AVAILABLE.get_or_init(probe_systemd_user_scope)
}

fn probe_systemd_user_scope() -> bool {
    #[cfg(not(target_os = "linux"))]
    {
        false
    }
    #[cfg(target_os = "linux")]
    {
        let Some(xdg_runtime) = std::env::var_os("XDG_RUNTIME_DIR") else {
            return false;
        };
        if xdg_runtime.is_empty() {
            return false;
        }
        let systemd_sock = Path::new(&xdg_runtime).join("systemd").join("private");
        if !systemd_sock.exists() {
            return false;
        }

        let unit = next_scope_unit(ScopeCategory::Service, "probe");
        let Ok(mut child) = StdCommand::new("systemd-run")
            .args([
                "--user",
                "--scope",
                "--quiet",
                "--collect",
                &format!("--unit={unit}"),
                "-p",
                "TasksMax=64",
                "--",
                "true",
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
        else {
            return false;
        };

        let deadline = Instant::now() + Duration::from_secs(2);
        loop {
            match child.try_wait() {
                Ok(Some(status)) => return status.success(),
                Ok(None) => {
                    if Instant::now() >= deadline {
                        let _ = child.kill();
                        let _ = child.wait();
                        return false;
                    }
                    std::thread::sleep(Duration::from_millis(10));
                }
                Err(_) => return false,
            }
        }
    }
}

#[cfg(unix)]
#[allow(unsafe_code)]
pub fn apply_unix_process_fallback(cmd: &mut TokioCommand) {
    cmd.process_group(0);
    // Safety: setrlimit is async-signal-safe and only suppresses core dumps here.
    unsafe {
        cmd.pre_exec(|| {
            let core_lim = libc::rlimit {
                rlim_cur: 0,
                rlim_max: 0,
            };
            if libc::setrlimit(libc::RLIMIT_CORE, &core_lim) != 0 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }
}

#[cfg(not(unix))]
pub fn apply_unix_process_fallback(_cmd: &mut TokioCommand) {}

/// Builds a Tier 0 launch spec for `systemd-run --user --scope`.
#[must_use]
pub fn build_tier0_spec(
    category: ScopeCategory,
    label: &str,
    program: &str,
    args: &[String],
    bounds: ResourceBounds,
) -> ScopedCommandSpec {
    let unit = next_scope_unit(category, label);
    let mut cmd_args = vec![
        "--user".to_string(),
        "--scope".to_string(),
        "--quiet".to_string(),
        "--collect".to_string(),
        format!("--unit={unit}"),
    ];
    for prop in bounds.systemd_properties() {
        cmd_args.push("-p".to_string());
        cmd_args.push(prop);
    }
    cmd_args.push("--".to_string());
    cmd_args.push(program.to_string());
    cmd_args.extend(args.iter().cloned());

    ScopedCommandSpec {
        tier: IsolationTier::Tier0SystemdScope,
        program: "systemd-run".to_string(),
        args: cmd_args,
        scope_unit: Some(unit),
        container_name: None,
        resource_bounds: bounds,
    }
}

/// Builds a Tier 1 launch spec: rootless `podman run --rm --userns=keep-id`.
///
/// The container is torn down with `podman rm -f <name>` (see
/// [`teardown_container`]); `--rm` covers the normal exit path.
#[must_use]
pub fn build_tier1_spec(
    category: ScopeCategory,
    label: &str,
    image: &str,
    program: &str,
    args: &[String],
    bounds: ResourceBounds,
) -> ScopedCommandSpec {
    let name = next_scope_slug(category, label);
    let mut cmd_args = vec![
        "run".to_string(),
        "--rm".to_string(),
        "--userns=keep-id".to_string(),
        format!("--name={name}"),
        "--security-opt=no-new-privileges".to_string(),
        "--cap-drop=ALL".to_string(),
    ];
    cmd_args.extend(bounds.podman_args());
    cmd_args.push(image.to_string());
    if !program.is_empty() {
        cmd_args.push("--".to_string());
        cmd_args.push(program.to_string());
        cmd_args.extend(args.iter().cloned());
    }

    ScopedCommandSpec {
        tier: IsolationTier::Tier1RootlessPodman,
        program: "podman".to_string(),
        args: cmd_args,
        scope_unit: None,
        container_name: Some(name),
        resource_bounds: bounds,
    }
}

/// Builds the process-group fallback spec (no cgroup accounting).
#[must_use]
pub fn build_process_group_spec(
    program: &str,
    args: &[String],
    bounds: ResourceBounds,
) -> ScopedCommandSpec {
    ScopedCommandSpec {
        tier: IsolationTier::ProcessGroupFallback,
        program: program.to_string(),
        args: args.to_vec(),
        scope_unit: None,
        container_name: None,
        resource_bounds: bounds,
    }
}

/// Builds the launch spec for the best available non-container tier.
#[must_use]
pub fn build_launch_spec(
    category: ScopeCategory,
    label: &str,
    program: &str,
    args: &[String],
    bounds: ResourceBounds,
) -> ScopedCommandSpec {
    match selected_tier() {
        IsolationTier::Tier0SystemdScope => {
            build_tier0_spec(category, label, program, args, bounds)
        }
        _ => build_process_group_spec(program, args, bounds),
    }
}

/// Builds a `tokio::process::Command` wrapped in a transient `systemd-run
/// --user --scope` unit when available, or with Unix process-group + resource
/// limit fallback.
#[must_use]
pub fn build_scoped_tokio_command(
    category: ScopeCategory,
    label: &str,
    program: &str,
    args: &[String],
    tasks_max: u64,
) -> (TokioCommand, Option<String>) {
    build_scoped_tokio_command_with_mode(
        category,
        label,
        program,
        args,
        tasks_max,
        systemd_user_scope_available(),
    )
}

#[must_use]
pub fn build_scoped_tokio_command_with_mode(
    category: ScopeCategory,
    label: &str,
    program: &str,
    args: &[String],
    tasks_max: u64,
    use_systemd_scope: bool,
) -> (TokioCommand, Option<String>) {
    let bounds = ResourceBounds::tasks_only(tasks_max);
    let spec = if use_systemd_scope {
        build_tier0_spec(category, label, program, args, bounds)
    } else {
        build_process_group_spec(program, args, bounds)
    };
    let scope_unit = spec.scope_unit.clone();
    (spec.to_tokio_command(), scope_unit)
}

/// Returns `(program, args, scope_unit)` for spawning a shell inside
/// `portable-pty`.
///
/// Crucially, this NEVER passes `--pty` to `systemd-run`, because
/// `portable-pty` owns the master/slave PTY file descriptors directly.
#[must_use]
pub fn build_pty_scope_command(
    shell: &str,
    tasks_max: u64,
) -> (String, Vec<String>, Option<String>) {
    build_pty_scope_command_with_mode(shell, tasks_max, systemd_user_scope_available())
}

#[must_use]
pub fn build_pty_scope_command_with_mode(
    shell: &str,
    tasks_max: u64,
    use_systemd_scope: bool,
) -> (String, Vec<String>, Option<String>) {
    if use_systemd_scope {
        let spec = build_tier0_spec(
            ScopeCategory::Pty,
            shell,
            shell,
            &[],
            ResourceBounds::tasks_only(tasks_max),
        );
        (spec.program, spec.args, spec.scope_unit)
    } else {
        (shell.to_string(), Vec::new(), None)
    }
}

fn spawn_systemctl_best_effort(args: Vec<String>) {
    #[cfg(target_os = "linux")]
    {
        std::thread::spawn(move || {
            if let Ok(mut child) = StdCommand::new("systemctl")
                .args(&args)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
            {
                let _ = child.wait();
            }
        });
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = args;
    }
}

pub fn signal_terminate_scoped(pid: Option<u32>, scope_unit: Option<&str>) {
    #[cfg(unix)]
    if let Some(pid) = pid {
        signal_group(pid, libc::SIGTERM);
    }
    #[cfg(not(unix))]
    let _ = pid;

    if let Some(unit) = scope_unit {
        spawn_systemctl_best_effort(vec![
            "--user".to_string(),
            "kill".to_string(),
            "--signal=SIGTERM".to_string(),
            unit.to_string(),
        ]);
    }
}

pub fn signal_kill_scoped(pid: Option<u32>, scope_unit: Option<&str>) {
    #[cfg(unix)]
    if let Some(pid) = pid {
        signal_group(pid, libc::SIGKILL);
    }
    #[cfg(not(unix))]
    let _ = pid;

    if let Some(unit) = scope_unit {
        spawn_systemctl_best_effort(vec![
            "--user".to_string(),
            "kill".to_string(),
            "--signal=SIGKILL".to_string(),
            unit.to_string(),
        ]);
    }
}

/// Outcome of a deterministic teardown. `group_cleared` is only `true` when
/// the teardown verified that no process of the group survives.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TeardownReport {
    /// A process group was signalled.
    pub group_addressed: bool,
    /// The group was observed empty before returning.
    pub group_cleared: bool,
    /// SIGKILL was needed after the grace period elapsed.
    pub forced_kill: bool,
    /// Processes still in the group when verification gave up.
    pub survivors: Vec<u32>,
    /// The systemd user unit was stopped (Tier 0) or removed (Tier 1).
    pub unit_stopped: bool,
}

/// Deterministically tears a scoped workload down: stop the transient unit,
/// SIGTERM the process group, wait `grace`, escalate to SIGKILL, then verify
/// the group is empty. Blocking; call from `spawn_blocking` in async code.
#[must_use]
pub fn teardown_scoped(
    pid: Option<u32>,
    scope_unit: Option<&str>,
    grace: Duration,
) -> TeardownReport {
    let mut report = TeardownReport {
        unit_stopped: stop_scope_unit(scope_unit, grace),
        ..TeardownReport::default()
    };

    let Some(pid) = pid.filter(|pid| *pid > 1) else {
        report.group_cleared = true;
        return report;
    };
    report.group_addressed = true;

    #[cfg(unix)]
    signal_group(pid, libc::SIGTERM);

    if wait_for_group_exit(pid, grace) {
        report.group_cleared = true;
        return report;
    }

    report.forced_kill = true;
    #[cfg(unix)]
    signal_group(pid, libc::SIGKILL);
    report.survivors = wait_for_group_exit_collect(pid, grace);
    report.group_cleared = report.survivors.is_empty();
    report
}

/// Tear down the remaining workers of an already-exited supervisor child.
///
/// Signals the process group only: a reaped child's numeric PID no longer
/// identifies the original process, but its process-group ID does while any
/// member survives. Blocks for at most [`CLEANUP_GRACE`] so callers on an
/// async runtime are not stalled by a stubborn workload.
pub fn cleanup_scoped_descendants(pid: u32, scope_unit: Option<&str>) {
    let report = teardown_scoped(Some(pid), scope_unit, CLEANUP_GRACE);
    if !report.group_cleared {
        tracing::warn!(
            pid,
            survivors = ?report.survivors,
            "scoped process group still has members after teardown"
        );
    }
}

/// Force-removes a Tier 1 container and reports whether podman succeeded.
#[must_use]
pub fn teardown_container(container_name: &str) -> bool {
    #[cfg(target_os = "linux")]
    {
        run_bounded(
            "podman",
            &[
                "rm".to_string(),
                "-f".to_string(),
                container_name.to_string(),
            ],
            Duration::from_secs(5),
        )
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = container_name;
        false
    }
}

fn stop_scope_unit(scope_unit: Option<&str>, grace: Duration) -> bool {
    let Some(unit) = scope_unit else {
        return false;
    };
    #[cfg(target_os = "linux")]
    {
        // `--collect` makes the transient unit disappear once stopped, so a
        // failure here is normal for an already-collected unit.
        run_bounded(
            "systemctl",
            &["--user".to_string(), "stop".to_string(), unit.to_string()],
            grace.max(Duration::from_millis(250)),
        )
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (unit, grace);
        false
    }
}

/// Lists live members of a process group by scanning `/proc`.
///
/// Linux only; other platforms return an empty vector (no `/proc`).
#[must_use]
pub fn process_group_members(pgid: u32) -> Vec<u32> {
    #[cfg(target_os = "linux")]
    {
        let mut members = Vec::new();
        let Ok(entries) = std::fs::read_dir("/proc") else {
            return members;
        };
        let own_pid = std::process::id();
        for entry in entries.flatten() {
            let Some(pid) = entry
                .file_name()
                .to_str()
                .and_then(|name| name.parse::<u32>().ok())
            else {
                continue;
            };
            if pid == own_pid {
                continue;
            }
            // Zombies are already dead; an unreaped one only means the host's
            // init is slow, not that a workload survived.
            if let Some((state, group)) = process_state_and_group(pid)
                && group == pgid
                && state != 'Z'
                && state != 'X'
            {
                members.push(pid);
            }
        }
        members.sort_unstable();
        members
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = pgid;
        Vec::new()
    }
}

/// Reads `(state, process-group)` from `/proc/<pid>/stat`, tolerating a
/// process that exited mid-scan.
#[cfg(target_os = "linux")]
fn process_state_and_group(pid: u32) -> Option<(char, u32)> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    // "pid (comm) state ppid pgrp ..." — comm may contain spaces and ')', so
    // split after the last ')'.
    let tail = stat.rsplit_once(')').map(|(_, tail)| tail)?;
    let mut fields = tail.split_whitespace();
    let state = fields.next()?.chars().next()?;
    let _ppid = fields.next()?;
    let group = fields.next()?.parse::<u32>().ok()?;
    Some((state, group))
}

fn wait_for_group_exit(pgid: u32, grace: Duration) -> bool {
    wait_for_group_exit_collect(pgid, grace).is_empty()
}

fn wait_for_group_exit_collect(pgid: u32, grace: Duration) -> Vec<u32> {
    #[cfg(target_os = "linux")]
    {
        let deadline = Instant::now() + grace;
        loop {
            let members = process_group_members(pgid);
            if members.is_empty() || Instant::now() >= deadline {
                return members;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (pgid, grace);
        std::thread::sleep(Duration::from_millis(100));
        Vec::new()
    }
}

#[cfg(target_os = "linux")]
fn run_bounded(program: &str, args: &[String], timeout: Duration) -> bool {
    let Ok(mut child) = StdCommand::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    else {
        return false;
    };
    let deadline = Instant::now() + timeout;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return status.success(),
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    return false;
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            Err(_) => return false,
        }
    }
}

#[cfg(unix)]
fn signal_group(id: u32, signal: libc::c_int) {
    if let Ok(id) = libc::pid_t::try_from(id)
        && id > 1
    {
        // Safety: kill sends a signal to the specified process group.
        #[allow(unsafe_code)]
        let _ = unsafe { libc::kill(-id, signal) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scope_unit_sanitizes_unusual_labels() {
        let unit = next_scope_unit(ScopeCategory::App, "/usr/bin/xterm :1");
        assert!(unit.starts_with("kairo-app-"));
        assert!(unit.ends_with(".scope"));
        assert!(!unit.contains('/'));
        assert!(!unit.contains(' '));
        assert!(!unit.contains(':'));
    }

    #[test]
    fn scope_units_and_container_names_are_unique() {
        let first = next_scope_slug(ScopeCategory::Pty, "bash");
        let second = next_scope_slug(ScopeCategory::Pty, "bash");
        assert_ne!(first, second);
    }

    #[test]
    fn pty_scope_command_never_passes_pty_flag() {
        let (program, args, unit) = build_pty_scope_command_with_mode("/bin/bash", 128, true);
        assert_eq!(program, "systemd-run");
        assert!(unit.is_some());
        assert!(!args.iter().any(|a| a == "--pty"));
        assert!(args.contains(&"--user".to_string()));
        assert!(args.contains(&"--scope".to_string()));
        assert!(args.contains(&"--collect".to_string()));
        assert!(args.contains(&"TasksMax=128".to_string()));
        assert_eq!(args.last().map(String::as_str), Some("/bin/bash"));

        let (fb_prog, fb_args, fb_unit) =
            build_pty_scope_command_with_mode("/bin/bash", 128, false);
        assert_eq!(fb_prog, "/bin/bash");
        assert!(fb_args.is_empty());
        assert!(fb_unit.is_none());
    }

    #[test]
    fn resource_bounds_render_for_both_tiers() {
        let bounds = ResourceBounds::default()
            .with_memory_max_bytes(512 * 1024 * 1024)
            .with_cpu_quota_percent(250)
            .with_tasks_max(64);
        assert_eq!(
            bounds.systemd_properties(),
            vec![
                "MemoryMax=536870912".to_string(),
                "CPUQuota=250%".to_string(),
                "TasksMax=64".to_string(),
            ]
        );
        assert_eq!(
            bounds.podman_args(),
            vec![
                "--memory=536870912".to_string(),
                "--cpus=2.50".to_string(),
                "--pids-limit=64".to_string(),
            ]
        );
    }

    #[test]
    fn tier0_spec_carries_resource_bounds_before_separator() {
        let bounds = ResourceBounds::default()
            .with_memory_max_bytes(256 * 1024 * 1024)
            .with_cpu_quota_percent(50);
        let spec = build_tier0_spec(
            ScopeCategory::Service,
            "svc",
            "sh",
            &["-c".to_string(), "echo hi".to_string()],
            bounds,
        );
        assert_eq!(spec.tier, IsolationTier::Tier0SystemdScope);
        assert_eq!(spec.program, "systemd-run");
        assert!(spec.args.contains(&"--scope".to_string()));
        assert!(spec.args.contains(&"MemoryMax=268435456".to_string()));
        assert!(spec.args.contains(&"CPUQuota=50%".to_string()));
        assert!(spec.args.contains(&"TasksMax=256".to_string()));
        let separator = spec
            .args
            .iter()
            .position(|a| a == "--")
            .unwrap_or(spec.args.len());
        assert!(
            spec.args[..separator]
                .iter()
                .any(|a| a == "MemoryMax=268435456")
        );
        assert_eq!(
            spec.args[separator + 1..].to_vec(),
            vec!["sh".to_string(), "-c".to_string(), "echo hi".to_string()]
        );
    }

    #[test]
    fn tier1_spec_is_rootless_and_bounded() {
        let bounds = ResourceBounds::default()
            .with_memory_max_bytes(1024 * 1024 * 1024)
            .with_tasks_max(128);
        let spec = build_tier1_spec(
            ScopeCategory::App,
            "sway",
            "localhost/kairo-session:1",
            "sway",
            &["--config".to_string(), "/run/kairo/sway.conf".to_string()],
            bounds,
        );
        assert_eq!(spec.tier, IsolationTier::Tier1RootlessPodman);
        assert_eq!(spec.program, "podman");
        assert!(spec.args.contains(&"run".to_string()));
        assert!(spec.args.contains(&"--rm".to_string()));
        assert!(spec.args.contains(&"--userns=keep-id".to_string()));
        assert!(spec.args.contains(&"--cap-drop=ALL".to_string()));
        assert!(spec.args.contains(&"--memory=1073741824".to_string()));
        assert!(spec.args.contains(&"--pids-limit=128".to_string()));
        let image_index = spec
            .args
            .iter()
            .position(|a| a == "localhost/kairo-session:1")
            .unwrap_or(spec.args.len());
        assert!(image_index < spec.args.len());
        assert_eq!(spec.args[image_index + 1], "--");
        assert_eq!(spec.args[image_index + 2], "sway");
        assert!(spec.scope_unit.is_none());
        assert!(spec.container_name.is_some());
    }

    #[test]
    fn tier2_is_deferred_and_needs_root() {
        assert!(IsolationTier::Tier2MicroVm.requires_root());
        assert!(!IsolationTier::Tier2MicroVm.is_available());
        assert_eq!(IsolationTier::Tier2MicroVm.label(), "tier2-microvm");
    }

    #[cfg(unix)]
    #[tokio::test]
    #[allow(clippy::unwrap_used)]
    async fn fallback_kills_process_group_after_leader_exits() {
        use tokio::io::{AsyncBufReadExt, AsyncReadExt, BufReader};

        let args = vec!["-c".to_string(), "sleep 30 & printf 'ready\n'".to_string()];
        let (mut cmd, scope) = build_scoped_tokio_command_with_mode(
            ScopeCategory::Service,
            "cleanup",
            "/bin/sh",
            &args,
            64,
            false,
        );
        cmd.stdout(std::process::Stdio::piped()).kill_on_drop(true);
        let mut child = cmd.spawn().unwrap();
        let pid = child.id().unwrap();
        let mut output = BufReader::new(child.stdout.take().unwrap());
        let mut ready = String::new();
        output.read_line(&mut ready).await.unwrap();
        assert_eq!(ready, "ready\n");
        assert!(child.wait().await.unwrap().success());

        cleanup_scoped_descendants(pid, scope.as_deref());
        let mut remaining = Vec::new();
        tokio::time::timeout(
            std::time::Duration::from_secs(2),
            output.read_to_end(&mut remaining),
        )
        .await
        .unwrap()
        .unwrap();
    }

    #[cfg(target_os = "linux")]
    #[tokio::test]
    #[allow(clippy::unwrap_used)]
    async fn teardown_leaves_no_group_members() {
        let args = vec!["-c".to_string(), "sleep 30 & sleep 30 & wait".to_string()];
        let spec = build_process_group_spec("/bin/sh", &args, ResourceBounds::default());
        let mut cmd = spec.to_tokio_command();
        cmd.stdout(std::process::Stdio::null());
        let mut child = match cmd.spawn() {
            Ok(child) => child,
            Err(_) => return,
        };
        let Some(pid) = child.id() else {
            return;
        };
        std::thread::sleep(std::time::Duration::from_millis(150));
        assert!(!process_group_members(pid).is_empty());

        let report = teardown_scoped(Some(pid), None, Duration::from_millis(750));
        assert!(report.group_addressed);
        assert!(report.group_cleared, "survivors: {:?}", report.survivors);
        assert!(process_group_members(pid).is_empty());

        let _ = child.start_kill();
        let _ = child.try_wait();
    }

    #[test]
    fn tokio_scope_command_wraps_and_falls_back() {
        let args = vec!["-c".to_string(), "echo hi".to_string()];
        let (cmd, unit) = build_scoped_tokio_command_with_mode(
            ScopeCategory::Service,
            "svc",
            "sh",
            &args,
            64,
            true,
        );
        let std_cmd = cmd.as_std();
        assert_eq!(std_cmd.get_program(), "systemd-run");
        assert!(unit.is_some());
        let cmd_args: Vec<&str> = std_cmd.get_args().filter_map(|a| a.to_str()).collect();
        assert!(cmd_args.contains(&"--scope"));
        assert!(cmd_args.contains(&"TasksMax=64"));
        assert!(cmd_args.ends_with(&["--", "sh", "-c", "echo hi"]));

        let (fb_cmd, fb_unit) = build_scoped_tokio_command_with_mode(
            ScopeCategory::Service,
            "svc",
            "sh",
            &args,
            64,
            false,
        );
        assert_eq!(fb_cmd.as_std().get_program(), "sh");
        assert!(fb_unit.is_none());
    }
}
