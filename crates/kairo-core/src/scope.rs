//! Rootless host process scope isolation helpers.
//!
//! When running under a systemd user session (`XDG_RUNTIME_DIR/systemd/private`
//! and `systemd-run --user --scope` available), spawned managed services,
//! PTYs, and remote GUI applications are wrapped into transient systemd user
//! scopes (`--collect --unit=kairo-... -p TasksMax=...`) so each workload gets
//! cgroup accounting and clean tree teardown.
//!
//! When a systemd user manager is unavailable (headless containers, CI,
//! macOS/Windows), Unix workloads fall back to isolated process groups
//! (`process_group(0)`) with safe `setrlimit` hardening (`RLIMIT_CORE = 0`).

#[cfg(target_os = "linux")]
use std::path::Path;
#[cfg(target_os = "linux")]
use std::process::{Command as StdCommand, Stdio};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};
#[cfg(target_os = "linux")]
use std::time::{Duration, Instant};

use tokio::process::Command as TokioCommand;

static UNIT_SEQ: AtomicU64 = AtomicU64::new(1);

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

#[must_use]
pub fn next_scope_unit(category: ScopeCategory, label: &str) -> String {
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
    let seq = UNIT_SEQ.fetch_add(1, Ordering::Relaxed);
    format!(
        "kairo-{}-{}-{}-{}.scope",
        category.prefix(),
        clean,
        std::process::id(),
        seq
    )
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

/// Builds a `tokio::process::Command` wrapped in a transient `systemd-run --user --scope`
/// unit when available, or with Unix process-group + resource-limit fallback.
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
    if use_systemd_scope {
        let unit = next_scope_unit(category, label);
        let mut cmd = TokioCommand::new("systemd-run");
        cmd.args([
            "--user",
            "--scope",
            "--quiet",
            "--collect",
            &format!("--unit={unit}"),
            "-p",
            &format!("TasksMax={tasks_max}"),
            "--",
            program,
        ]);
        cmd.args(args);
        if std::env::var_os("DBUS_SESSION_BUS_ADDRESS").is_none()
            && let Some(runtime_dir) = std::env::var_os("XDG_RUNTIME_DIR")
        {
            let socket = std::path::PathBuf::from(runtime_dir).join("bus");
            if let Some(path) = socket.to_str() {
                cmd.env("DBUS_SESSION_BUS_ADDRESS", format!("unix:path={path}"));
            }
        }
        apply_unix_process_fallback(&mut cmd);
        (cmd, Some(unit))
    } else {
        let mut cmd = TokioCommand::new(program);
        cmd.args(args);
        apply_unix_process_fallback(&mut cmd);
        (cmd, None)
    }
}

/// Returns `(program, args, scope_unit)` for spawning a shell inside `portable-pty`.
///
/// Crucially, this NEVER passes `--pty` to `systemd-run`, because `portable-pty`
/// owns the master/slave PTY file descriptors directly.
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
        let unit = next_scope_unit(ScopeCategory::Pty, shell);
        let args = vec![
            "--user".to_string(),
            "--scope".to_string(),
            "--quiet".to_string(),
            "--collect".to_string(),
            format!("--unit={unit}"),
            "-p".to_string(),
            format!("TasksMax={tasks_max}"),
            "--".to_string(),
            shell.to_string(),
        ];
        ("systemd-run".to_string(), args, Some(unit))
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

/// Tear down remaining workers after the original child exits.
pub fn cleanup_scoped_descendants(pid: u32, scope_unit: Option<&str>) {
    // Signal the process group only. A reaped child's numeric PID no longer
    // identifies the original process.
    signal_kill_scoped(Some(pid), scope_unit);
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
