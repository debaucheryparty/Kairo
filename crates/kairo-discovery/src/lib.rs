mod display;
mod hardware;
mod init;
mod isolation;
mod os_info;
mod packages;
mod privileges;
mod process_util;

use kairo_protocol::v1::{GpuInfo, IsolationCapabilities, PackageManager, SystemProfile};
use std::process::Command;
use std::time::Duration;
use tracing::debug;

pub use isolation::IsolationReport;
pub use os_info::{OsRelease, classify_tier};

/// Select a usable native shell, without spawning it.
#[must_use]
pub fn default_shell() -> String {
    shell_for_os(std::env::consts::OS, |name| {
        packages::find_executable_path(name).is_some()
    })
}

fn shell_for_os(os: &str, exists: impl Fn(&str) -> bool) -> String {
    let configured = if os == "windows" {
        None
    } else {
        std::env::var("SHELL").ok()
    };
    if let Some(shell) = configured.filter(|s| !s.trim().is_empty() && exists(s)) {
        return shell;
    }
    let candidates: &[&str] = match os {
        "windows" => &["powershell.exe", "pwsh"],
        "macos" => &["/bin/zsh", "/bin/bash", "/bin/sh"],
        _ => &["/bin/bash", "/bin/sh"],
    };
    if let Some(shell) = candidates.iter().find(|s| exists(s)) {
        return (*shell).to_string();
    }
    if os == "windows" {
        std::env::var("COMSPEC")
            .ok()
            .filter(|s| !s.trim().is_empty() && exists(s))
            .unwrap_or_else(|| "cmd.exe".into())
    } else {
        "/bin/sh".into()
    }
}

fn host_api_metadata(os: &str) -> (&'static str, Vec<String>) {
    let (format, apis): (_, &[&str]) = match os {
        "windows" => (
            "windows-start-menu",
            &["win32", "winsvc", "powershell", "winget"],
        ),
        "macos" => ("macos-app-bundle", &["posix", "launchd", "brew"]),
        "linux" => (
            "desktop-entry",
            &["posix", "systemd", "openrc", "apt", "dnf", "pacman"],
        ),
        _ => ("", &[]),
    };
    (format, apis.iter().map(|s| (*s).to_string()).collect())
}
pub use privileges::PrivilegeReport;

/// Runs all discovery probes and returns a [`SystemProfile`] describing
/// the current host environment.
///
/// Discovery is entirely read-only, bounds all subcommands with timeouts,
/// and never modifies any system state. Every probe degrades gracefully —
/// missing files, restricted permissions, or unavailable commands yield
/// safe defaults rather than errors.
pub fn discover() -> SystemProfile {
    let os = os_info::detect();
    let arch = hardware::detect_architecture();
    let (cpu_cores, memory_total_bytes, disk_total_bytes) = hardware::detect_resources();
    let package_managers = packages::detect();
    let init_system = init::detect();
    let display_server = display::detect();
    let privs = privileges::detect();
    let gpu = hardware::detect_gpu();
    let username = privileges::current_username();
    let hostname = os_info::hostname();
    let iso = isolation::detect();
    let display_backends = detect_display_backends();
    let video_encoders = detect_video_encoders();
    let audio_backends = detect_audio_backends();
    let dbus_session_available = std::env::var("DBUS_SESSION_BUS_ADDRESS")
        .map(|v| !v.trim().is_empty())
        .unwrap_or(false);

    debug!(
        os_id = %os.id,
        os_version = %os.version_id,
        arch = ?arch,
        init = ?init_system,
        display = ?display_server,
        support_tier = ?os.support_tier,
        native_adapter_available = os.native_adapter_available,
        "discovery complete"
    );

    let pkg_msgs: Vec<PackageManager> = package_managers
        .into_iter()
        .map(|p| PackageManager {
            name: p.name,
            version: p.version,
            is_usable: p.is_usable,
            path: p.path,
        })
        .collect();

    SystemProfile {
        profile_version: 2,
        shell_program: default_shell(),
        app_format: host_api_metadata(std::env::consts::OS).0.to_string(),
        supported_os_apis: host_api_metadata(std::env::consts::OS).1,
        os_family: os.family as i32,
        os_id: os.id,
        os_name: os.name,
        os_version: os.version,
        os_version_id: os.version_id,
        os_pretty_name: os.pretty_name,
        kernel_version: hardware::kernel_version(),
        architecture: arch as i32,
        cpu_cores,
        memory_total_bytes,
        disk_total_bytes,
        package_managers: pkg_msgs,
        init_system: init_system as i32,
        display_server: display_server as i32,
        privilege_level: privs.level as i32,
        gpu: Some(GpuInfo {
            available: gpu.available,
            devices: gpu.devices,
            has_hardware_encoder: gpu.has_hardware_encoder,
            encoder_type: gpu.encoder_type,
        }),
        has_sudo: privs.sudo_passwordless,
        username,
        hostname,
        is_elevated: privs.is_elevated,
        sudo_available: privs.sudo_available,
        sudo_passwordless: privs.sudo_passwordless,
        isolation: Some(IsolationCapabilities {
            cgroup_v2: iso.cgroup_v2,
            cgroup_v1: iso.cgroup_v1,
            cgroup_controllers: iso.cgroup_controllers,
            user_namespaces: iso.user_namespaces,
            pid_namespaces: iso.pid_namespaces,
            mount_namespaces: iso.mount_namespaces,
            network_namespaces: iso.network_namespaces,
            unprivileged_user_namespaces_allowed: iso.unprivileged_user_namespaces_allowed,
            restriction_reason: iso.restriction_reason,
        }),
        support_tier: os.support_tier as i32,
        native_adapter_available: os.native_adapter_available,
        display_backends,
        video_encoders,
        audio_backends,
        dbus_session_available,
    }
}

fn command_exists(bin: &str) -> bool {
    #[cfg(unix)]
    {
        let mut cmd = Command::new("which");
        cmd.arg(bin);
        process_util::run_with_timeout(cmd, Duration::from_millis(500))
            .is_some_and(|o| o.status.success())
    }
    #[cfg(windows)]
    {
        let mut cmd = Command::new("where");
        cmd.arg(bin);
        process_util::run_with_timeout(cmd, Duration::from_millis(500))
            .is_some_and(|o| o.status.success())
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = bin;
        false
    }
}

fn detect_display_backends() -> Vec<String> {
    let mut out = Vec::new();
    if command_exists("Xvfb") {
        out.push("x11-xvfb".to_string());
    }
    if command_exists("sway") {
        out.push("wayland-sway".to_string());
    }
    if command_exists("cage") {
        out.push("wayland-cage".to_string());
    }
    out
}

fn detect_video_encoders() -> Vec<String> {
    let mut cmd = Command::new("ffmpeg");
    cmd.args(["-hide_banner", "-encoders"]);
    let Some(output) = process_util::run_with_timeout(cmd, Duration::from_millis(1000)) else {
        return Vec::new();
    };
    if !output.status.success() {
        return Vec::new();
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let mut out = Vec::new();
    for enc in [
        "h264_nvenc",
        "h264_vaapi",
        "h264_qsv",
        "libx264",
        "libopenh264",
        "libvpx",
    ] {
        if text.contains(enc) {
            out.push(enc.to_string());
        }
    }
    out
}

fn detect_audio_backends() -> Vec<String> {
    let mut out = Vec::new();
    if command_exists("pipewire") {
        out.push("pipewire".to_string());
    }
    if command_exists("pactl") {
        out.push("pulseaudio".to_string());
    }
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn native_api_metadata_and_shells() {
        for (os, format, shell, api) in [
            ("windows", "windows-start-menu", "powershell.exe", "winsvc"),
            ("macos", "macos-app-bundle", "/bin/zsh", "launchd"),
            ("linux", "desktop-entry", "/bin/bash", "openrc"),
        ] {
            let (actual, apis) = super::host_api_metadata(os);
            assert_eq!(actual, format);
            assert!(apis.iter().any(|value| value == api));
            assert_eq!(
                super::shell_for_os(os, |candidate| candidate == shell),
                shell
            );
        }
        assert_eq!(super::shell_for_os("windows", |s| s == "pwsh"), "pwsh");
        assert_eq!(super::shell_for_os("linux", |s| s == "/bin/sh"), "/bin/sh");
    }

    #[test]
    fn system_profile_preserves_detected_native_adapter_availability() {
        let detected = super::os_info::detect();
        let profile = super::discover();
        assert_eq!(profile.os_family, detected.family as i32);
        assert_eq!(
            profile.native_adapter_available,
            detected.native_adapter_available
        );
    }
}
