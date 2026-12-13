//! Windows platform adapter (Phase 5 prototype).
//!
//! The command runner drives SCM through PowerShell, package management
//! through winget, desktop snapshots through FFmpeg or GDI, and input
//! through Win32 SendInput. Process management uses sysinfo.

pub mod capture;
pub mod input;

use crate::capability::{AdapterSupportState, DisplayBackendCapabilities, PlatformCapabilities};
use crate::common::{CommandRunner, CommonProcessManager};
use crate::error::BridgeError;
use crate::package::validation::validate_package_names;
use crate::traits::{
    DisplayCaptureOps, InputInjectionOps, PackageOps, PlatformAdapter, ProcessOps, ServiceOps,
};
use kairo_protocol::v1::{
    InstallPackagesResponse, InstalledPackage, ManageServiceResponse, RemovePackagesResponse,
    ServiceAction, SystemService,
};
use std::process::Output;
use std::sync::Arc;
use std::time::Duration;
use tracing::debug;

const POWERSHELL_BIN: &str = "powershell.exe";
const POWERSHELL_PREFIX_ARGS: &[&str] = &["-NoProfile", "-NonInteractive", "-Command"];

/// Analogous to `systemctl --version`: proves PowerShell can run at all.
const PS_VERSION_PROBE: &str = "$PSVersionTable.PSVersion.Major";

/// One record per service: `Name|Status|DisplayName`. `|` cannot appear in a
/// service *name*, and the display name is the last field, so `splitn(3)` is
/// safe. Columns are emitted explicitly instead of parsing localized
/// `Format-Table` output.
const PS_LIST_SERVICES: &str =
    "Get-Service | ForEach-Object { $_.Name + '|' + $_.Status + '|' + $_.DisplayName }";

/// Service names travel through the environment, never through the script
/// text, so a hostile name cannot inject PowerShell.
const SCM_SERVICE_ENV: &str = "KAIRO_SCM_SERVICE";
const PS_START_SERVICE: &str = "Start-Service -Name $env:KAIRO_SCM_SERVICE -ErrorAction Stop";
const PS_STOP_SERVICE: &str = "Stop-Service -Name $env:KAIRO_SCM_SERVICE -ErrorAction Stop";
const PS_RESTART_SERVICE: &str =
    "Restart-Service -Name $env:KAIRO_SCM_SERVICE -Force -ErrorAction Stop";

const WINGET_BIN: &str = "winget";

const PROBE_TIMEOUT: Duration = Duration::from_millis(1500);
const LIST_TIMEOUT: Duration = Duration::from_secs(30);
const SERVICE_ACTION_TIMEOUT: Duration = Duration::from_secs(120);
const WINGET_INSTALL_TIMEOUT: Duration = Duration::from_secs(600);
const WINGET_UNINSTALL_TIMEOUT: Duration = Duration::from_secs(300);

/// Architecture is not reported by `winget list`, so it is never guessed.
const WINGET_UNKNOWN_ARCH: &str = "unknown";

fn run_powershell(
    runner: &Arc<dyn CommandRunner>,
    script: &str,
    timeout: Duration,
    env: &[(&str, &str)],
) -> Result<Output, BridgeError> {
    let mut args: Vec<&str> = POWERSHELL_PREFIX_ARGS.to_vec();
    args.push(script);
    runner.run(POWERSHELL_BIN, &args, timeout, env)
}

fn failure_message(operation: &str, output: &Output) -> String {
    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
    if !stderr.is_empty() {
        return stderr;
    }

    let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if !stdout.is_empty() {
        return stdout;
    }

    match output.status.code() {
        Some(code) => format!("{operation} failed with exit code {code}"),
        None => format!("{operation} terminated by a signal"),
    }
}

/// Windows service names are SCM keys, not display names: they never contain
/// spaces. Keep the allowlist tight because the name reaches `sc`/SCM tooling.
fn validate_service_name(service_name: &str) -> Result<(), BridgeError> {
    let is_valid = !service_name.is_empty()
        && service_name.len() <= 256
        && service_name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '@'));

    if is_valid {
        Ok(())
    } else {
        Err(BridgeError::ExecutionFailed(format!(
            "invalid Windows service name: {service_name}"
        )))
    }
}

pub struct WindowsScmServiceManager {
    runner: Arc<dyn CommandRunner>,
}

impl WindowsScmServiceManager {
    #[must_use]
    pub fn new(runner: Arc<dyn CommandRunner>) -> Self {
        Self { runner }
    }
}

impl ServiceOps for WindowsScmServiceManager {
    fn manager_name(&self) -> &'static str {
        "windows-scm"
    }

    fn is_available(&self) -> bool {
        let res = run_powershell(&self.runner, PS_VERSION_PROBE, PROBE_TIMEOUT, &[]);
        res.is_ok_and(|out| out.status.success())
    }

    fn list_services(&self) -> Result<Vec<SystemService>, BridgeError> {
        let output = run_powershell(&self.runner, PS_LIST_SERVICES, LIST_TIMEOUT, &[])?;

        if !output.status.success() {
            return Err(BridgeError::ExecutionFailed(format!(
                "Get-Service failed: {}",
                failure_message("Get-Service", &output)
            )));
        }

        let stdout = String::from_utf8_lossy(&output.stdout);
        let mut services = Vec::new();

        for line in stdout.lines() {
            let trimmed = line.trim();
            // PowerShell banners/warnings carry no record separator; never turn
            // them into services.
            if trimmed.is_empty() || !trimmed.contains('|') {
                continue;
            }

            let mut fields = trimmed.splitn(3, '|');
            let name = fields.next().unwrap_or("").trim();
            let status = fields.next().unwrap_or("").trim();
            let display_name = fields.next().unwrap_or("").trim();

            if name.is_empty() {
                continue;
            }

            let is_active = status.eq_ignore_ascii_case("running");

            services.push(SystemService {
                name: name.to_string(),
                description: display_name.to_string(),
                load_state: "loaded".to_string(),
                active_state: if is_active { "active" } else { "inactive" }.to_string(),
                sub_state: status.to_ascii_lowercase(),
            });
        }

        Ok(services)
    }

    fn manage_service(
        &self,
        service_name: &str,
        action: ServiceAction,
    ) -> Result<ManageServiceResponse, BridgeError> {
        let (script, verb, past_tense) = match action {
            ServiceAction::Start => (PS_START_SERVICE, "start", "started"),
            ServiceAction::Stop => (PS_STOP_SERVICE, "stop", "stopped"),
            ServiceAction::Restart => (PS_RESTART_SERVICE, "restart", "restarted"),
            _ => {
                return Err(BridgeError::ExecutionFailed(
                    "unspecified service action".into(),
                ));
            }
        };

        validate_service_name(service_name)?;

        debug!(
            service = service_name,
            action = verb,
            "dispatching Windows SCM service management"
        );

        let env = [(SCM_SERVICE_ENV, service_name)];
        let output = run_powershell(&self.runner, script, SERVICE_ACTION_TIMEOUT, &env)?;

        if output.status.success() {
            Ok(ManageServiceResponse {
                success: true,
                message: format!(
                    "service {service_name} {past_tense} successfully via Windows SCM"
                ),
            })
        } else {
            Ok(ManageServiceResponse {
                success: false,
                message: failure_message(script_operation(verb), &output),
            })
        }
    }
}

/// Human-readable operation name used in failure messages.
fn script_operation(verb: &'static str) -> &'static str {
    match verb {
        "start" => "Start-Service",
        "stop" => "Stop-Service",
        _ => "Restart-Service",
    }
}

pub struct WingetPackageManager {
    runner: Arc<dyn CommandRunner>,
    can_modify: bool,
}

impl WingetPackageManager {
    /// Windows has no `sudo`: elevation is decided by the caller (UAC) and is
    /// only reported through `can_modify`.
    #[must_use]
    pub fn new(runner: Arc<dyn CommandRunner>, can_modify: bool) -> Self {
        Self { runner, can_modify }
    }

    fn ensure_can_modify(&self, action: &str) -> Result<(), BridgeError> {
        if self.can_modify {
            Ok(())
        } else {
            Err(BridgeError::PermissionDenied(format!(
                "{action} packages requires an elevated (administrator) session"
            )))
        }
    }

    fn run_winget(&self, args: &[&str], timeout: Duration) -> Result<Output, BridgeError> {
        self.runner.run(WINGET_BIN, args, timeout, &[])
    }
}

/// Split a `winget list` table row on runs of two or more spaces.
///
/// Winget pads its columns, so a run of two spaces is a column boundary while a
/// single space belongs to the value (package display names contain spaces,
/// package ids do not).
fn split_columns(line: &str) -> Vec<String> {
    let mut columns = Vec::new();
    let mut current = String::new();
    let mut pending_spaces = 0usize;

    for ch in line.chars() {
        match ch {
            '\t' => pending_spaces += 2,
            ' ' => pending_spaces += 1,
            _ => {
                if pending_spaces >= 2 {
                    if !current.is_empty() {
                        columns.push(std::mem::take(&mut current));
                    }
                } else if !current.is_empty() && pending_spaces > 0 {
                    current.push_str(&" ".repeat(pending_spaces));
                }

                pending_spaces = 0;
                current.push(ch);
            }
        }
    }

    if !current.is_empty() {
        columns.push(current);
    }

    columns
}

/// `winget list` separates its header from the data rows with a dashes rule.
/// Anything above that rule is header/localized text we must not parse.
fn is_column_rule(trimmed: &str) -> bool {
    trimmed.len() >= 3 && trimmed.chars().all(|c| c == '-')
}

fn parse_winget_list(stdout: &str) -> Vec<InstalledPackage> {
    let mut packages = Vec::new();
    let mut in_table = false;

    for raw_line in stdout.lines() {
        let line = raw_line.trim_end_matches('\r');
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }

        if is_column_rule(trimmed) {
            // First rule opens the table; a later rule is a stray separator.
            in_table = true;
            continue;
        }

        if !in_table {
            continue;
        }

        let columns = split_columns(line.trim());
        if columns.len() < 3 {
            continue;
        }

        let id = columns[1].trim();
        // A merged Name/Id column (or a progress line) cannot produce a
        // whitespace-free identifier, so drop it rather than report garbage.
        if id.is_empty() || id.contains(' ') {
            continue;
        }

        packages.push(InstalledPackage {
            name: columns[0].trim().to_string(),
            // `winget list` also shows the update available; `Version` is the
            // installed one, which is what an installed-package listing means.
            version: columns[2].trim().to_string(),
            architecture: WINGET_UNKNOWN_ARCH.to_string(),
            // Winget exposes no description here; the package id is the only
            // identifier that `install`/`uninstall --id` accept, so surface it.
            description: id.to_string(),
        });
    }

    packages
}

impl PackageOps for WingetPackageManager {
    fn manager_name(&self) -> &'static str {
        "winget"
    }

    fn is_available(&self) -> bool {
        let res = self.run_winget(&["--version"], PROBE_TIMEOUT);
        res.is_ok_and(|out| out.status.success())
    }

    fn list_installed(&self, filter: Option<&str>) -> Result<Vec<InstalledPackage>, BridgeError> {
        let output = self.run_winget(
            &[
                "list",
                "--accept-source-agreements",
                "--disable-interactivity",
            ],
            LIST_TIMEOUT,
        )?;

        if !output.status.success() {
            return Err(BridgeError::ExecutionFailed(format!(
                "winget list failed: {}",
                failure_message("winget list", &output)
            )));
        }

        let stdout = String::from_utf8_lossy(&output.stdout);
        let filter_lower = filter.map(|f| f.to_lowercase());

        Ok(parse_winget_list(&stdout)
            .into_iter()
            .filter(|package| match filter_lower {
                Some(ref query) => {
                    package.name.to_lowercase().contains(query.as_str())
                        || package.description.to_lowercase().contains(query.as_str())
                }
                None => true,
            })
            .collect())
    }

    fn install_packages(
        &self,
        package_names: &[&str],
    ) -> Result<InstallPackagesResponse, BridgeError> {
        validate_package_names(package_names)?;
        self.ensure_can_modify("installing")?;

        let mut installed = Vec::new();
        let mut failed = Vec::new();
        let mut failures = Vec::new();

        // Winget installation is per-package in the versions this targets, and
        // per-package invocation is what lets us report partial success.
        for name in package_names {
            debug!(package = *name, "executing winget install");

            let args = [
                "install",
                "--id",
                *name,
                "--exact",
                "--silent",
                "--accept-package-agreements",
                "--accept-source-agreements",
                "--disable-interactivity",
            ];
            let output = self.run_winget(&args, WINGET_INSTALL_TIMEOUT)?;

            if output.status.success() {
                installed.push((*name).to_string());
            } else {
                failures.push(failure_message("winget install", &output));
                failed.push((*name).to_string());
            }
        }

        let message = if failed.is_empty() {
            format!("successfully installed: {}", installed.join(", "))
        } else {
            format!(
                "failed to install: {} ({})",
                failed.join(", "),
                failures.join("; ")
            )
        };

        Ok(InstallPackagesResponse {
            success: failed.is_empty(),
            message,
            installed_packages: installed,
            failed_packages: failed,
            app_results: Vec::new(),
        })
    }

    fn remove_packages(
        &self,
        package_names: &[&str],
    ) -> Result<RemovePackagesResponse, BridgeError> {
        validate_package_names(package_names)?;
        self.ensure_can_modify("removing")?;

        let mut removed = Vec::new();
        let mut failed = Vec::new();
        let mut failures = Vec::new();

        for name in package_names {
            debug!(package = *name, "executing winget uninstall");

            let args = [
                "uninstall",
                "--id",
                *name,
                "--exact",
                "--silent",
                "--accept-source-agreements",
                "--disable-interactivity",
            ];
            let output = self.run_winget(&args, WINGET_UNINSTALL_TIMEOUT)?;

            if output.status.success() {
                removed.push((*name).to_string());
            } else {
                failures.push(failure_message("winget uninstall", &output));
                failed.push((*name).to_string());
            }
        }

        let message = if failed.is_empty() {
            format!("successfully removed: {}", removed.join(", "))
        } else {
            format!(
                "failed to remove: {} ({})",
                failed.join(", "),
                failures.join("; ")
            )
        };

        Ok(RemovePackagesResponse {
            success: failed.is_empty(),
            message,
            removed_packages: removed,
            failed_packages: failed,
        })
    }
}

/// Both the readiness probe and mutations inspect the desktop of the calling
/// session. Exit 42 distinguishes an inaccessible desktop from tool failures.
const DESKTOP_PREFLIGHT: &str = r#"
$ErrorActionPreference = 'Stop'
if (-not [Environment]::UserInteractive -or [Diagnostics.Process]::GetCurrentProcess().SessionId -eq 0) {
    exit 42
}
Add-Type -AssemblyName System.Windows.Forms
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class KairoDesktop {
    [DllImport("user32.dll")] public static extern IntPtr OpenInputDesktop(uint flags, bool inherit, uint access);
    [DllImport("user32.dll")] public static extern bool CloseDesktop(IntPtr desktop);
    [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
}
'@
$desktop = [KairoDesktop]::OpenInputDesktop(0, $false, 1)
if ($desktop -eq [IntPtr]::Zero) { exit 42 }
[void][KairoDesktop]::CloseDesktop($desktop)
[void][KairoDesktop]::SetProcessDPIAware()
if ([Windows.Forms.SystemInformation]::MonitorCount -lt 1) { exit 42 }
"#;

struct WindowsDesktop {
    native_runner: Option<Arc<dyn CommandRunner>>,
}

impl WindowsDesktop {
    fn runner(&self) -> Result<&Arc<dyn CommandRunner>, BridgeError> {
        self.native_runner.as_ref().ok_or_else(|| {
            BridgeError::Unsupported("desktop operations require a Windows host".into())
        })
    }

    fn run(&self, script: &str, env: &[(&str, &str)]) -> Result<Output, BridgeError> {
        let script = format!("{DESKTOP_PREFLIGHT}\n{script}");
        let output = run_powershell(self.runner()?, &script, Duration::from_secs(10), env)?;
        match output.status.code() {
            Some(0) => Ok(output),
            Some(42) => Err(BridgeError::Unsupported(
                "session requires an accessible interactive Windows desktop and monitor".into(),
            )),
            _ => Err(BridgeError::ExecutionFailed(failure_message(
                "Windows desktop bridge",
                &output,
            ))),
        }
    }

    fn check_session(&self) -> Result<(), BridgeError> {
        let output = self.run("[Console]::Write('ready')", &[])?;
        if output.stdout == b"ready" {
            Ok(())
        } else {
            Err(BridgeError::ExecutionFailed(
                "unexpected desktop readiness response".into(),
            ))
        }
    }
}

pub struct WindowsPlatformAdapter {
    desktop: Option<WindowsDesktop>,
    services: Box<dyn ServiceOps>,
    packages: Box<dyn PackageOps>,
    processes: Box<dyn ProcessOps>,
    capabilities: PlatformCapabilities,
}

impl WindowsPlatformAdapter {
    #[must_use]
    pub fn new(
        services: Box<dyn ServiceOps>,
        packages: Box<dyn PackageOps>,
        processes: Box<dyn ProcessOps>,
        capabilities: PlatformCapabilities,
    ) -> Self {
        Self {
            desktop: None,
            services,
            packages,
            processes,
            capabilities,
        }
    }

    /// Build the adapter from a runner, probing what the host actually offers.
    #[must_use]
    pub fn with_runner(runner: Arc<dyn CommandRunner>, is_elevated: bool) -> Self {
        let services = WindowsScmServiceManager::new(runner.clone());
        let packages = WingetPackageManager::new(runner.clone(), is_elevated);

        let can_manage_services = services.is_available();
        let can_query_packages = packages.is_available();
        let service_manager_name = services.manager_name().to_string();
        let package_manager_name = packages.manager_name().to_string();

        let capabilities = PlatformCapabilities {
            can_manage_services,
            service_manager_name,
            can_install_packages: can_query_packages && is_elevated,
            can_query_packages,
            package_manager_name,
            can_manage_processes: true,
            is_elevated,
            has_passwordless_sudo: false,
        };

        let mut adapter = Self::new(
            Box::new(services),
            Box::new(packages),
            Box::new(CommonProcessManager::new()),
            capabilities,
        );
        adapter.desktop = Some(WindowsDesktop {
            native_runner: cfg!(windows).then_some(runner),
        });
        adapter
    }
}

impl PlatformAdapter for WindowsPlatformAdapter {
    fn name(&self) -> &'static str {
        "windows"
    }

    fn capabilities(&self) -> PlatformCapabilities {
        self.capabilities.clone()
    }

    fn display_capabilities(&self) -> DisplayBackendCapabilities {
        let Some(desktop) = &self.desktop else {
            return DisplayBackendCapabilities::default();
        };
        match desktop.check_session() {
            Ok(()) => DisplayBackendCapabilities {
                capture: AdapterSupportState::Partial {
                    reason: "single-monitor snapshots; capture backend and graphics access are checked per frame".into(),
                },
                input: AdapterSupportState::Partial {
                    reason: "key, pointer and wheel events on the interactive desktop, subject to Win32 integrity restrictions".into(),
                },
            },
            Err(e) => DisplayBackendCapabilities::unavailable(e.to_string()),
        }
    }

    fn display_capture(&self) -> Option<&dyn DisplayCaptureOps> {
        self.desktop.as_ref().map(|d| d as &dyn DisplayCaptureOps)
    }

    fn input_injection(&self) -> Option<&dyn InputInjectionOps> {
        self.desktop.as_ref().map(|d| d as &dyn InputInjectionOps)
    }

    fn services(&self) -> &dyn ServiceOps {
        self.services.as_ref()
    }

    fn packages(&self) -> &dyn PackageOps {
        self.packages.as_ref()
    }

    fn processes(&self) -> &dyn ProcessOps {
        self.processes.as_ref()
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::common::MockCommandRunner;

    const SERVICE_LISTING: &str = concat!(
        "$PSVersionTable.PSVersion.Major output is irrelevant here\n",
        "Winmgmt|Running|Windows Management Instrumentation\n",
        "W32Time|Stopped|Windows Time\n",
        "Spooler|Paused|Print Spooler\n",
    );

    const WINGET_LISTING: &str = concat!(
        "Name                          Id                          Version    Available  Source\n",
        "-----------------------------------------------------------------------------------------\n",
        "Git                           Git.Git                     2.45.1     2.46.0     winget\n",
        "7-Zip                         7zip.7zip                   24.08                winget\n",
        "Visual Studio Code            Microsoft.VisualStudioCode   1.90.0     1.91.0     winget\n",
        "PowerShell                    Microsoft.PowerShell         7.4.2                 winget\n",
    );

    fn scm(mock: &Arc<MockCommandRunner>) -> WindowsScmServiceManager {
        let runner: Arc<dyn CommandRunner> = mock.clone();
        WindowsScmServiceManager::new(runner)
    }

    fn winget(mock: &Arc<MockCommandRunner>, can_modify: bool) -> WingetPackageManager {
        let runner: Arc<dyn CommandRunner> = mock.clone();
        WingetPackageManager::new(runner, can_modify)
    }

    fn powershell_mock(exit_code: i32, stdout: &str, stderr: &str) -> Arc<MockCommandRunner> {
        let mock = Arc::new(MockCommandRunner::new());
        mock.set_response(
            POWERSHELL_BIN,
            "-NoProfile",
            exit_code,
            stdout.as_bytes(),
            stderr.as_bytes(),
        );
        mock
    }

    #[test]
    fn test_scm_manager_available_when_powershell_responds() {
        let mock = powershell_mock(0, "5\n", "");
        assert!(scm(&mock).is_available());
    }

    #[test]
    fn test_scm_manager_unavailable_without_powershell() {
        let mock = Arc::new(MockCommandRunner::new());
        assert!(!scm(&mock).is_available());
    }

    #[test]
    fn test_scm_manager_name() {
        let mock = Arc::new(MockCommandRunner::new());
        assert_eq!(scm(&mock).manager_name(), "windows-scm");
    }

    #[test]
    fn test_scm_list_services_parses_records() {
        let mock = powershell_mock(0, SERVICE_LISTING, "");
        let services = scm(&mock).list_services().unwrap();

        assert_eq!(services.len(), 3);

        assert_eq!(services[0].name, "Winmgmt");
        assert_eq!(
            services[0].description,
            "Windows Management Instrumentation"
        );
        assert_eq!(services[0].load_state, "loaded");
        assert_eq!(services[0].active_state, "active");
        assert_eq!(services[0].sub_state, "running");

        assert_eq!(services[1].name, "W32Time");
        assert_eq!(services[1].active_state, "inactive");
        assert_eq!(services[1].sub_state, "stopped");

        assert_eq!(services[2].active_state, "inactive");
        assert_eq!(services[2].sub_state, "paused");
    }

    #[test]
    fn test_scm_list_services_reports_failure() {
        let mock = powershell_mock(1, "", "Get-Service: Access is denied.\n");
        let err = scm(&mock).list_services().unwrap_err();

        match err {
            BridgeError::ExecutionFailed(message) => {
                assert!(message.contains("Access is denied"), "got: {message}");
            }
            other => panic!("unexpected error: {other}"),
        }
    }

    #[test]
    fn test_scm_manage_service_success() {
        let mock = powershell_mock(0, "", "");
        let response = scm(&mock)
            .manage_service("Winmgmt", ServiceAction::Start)
            .unwrap();

        assert!(response.success);
        assert!(response.message.contains("Winmgmt"));
        assert!(response.message.contains("started"));
    }

    #[test]
    fn test_scm_restart_reports_past_tense() {
        let mock = powershell_mock(0, "", "");
        let response = scm(&mock)
            .manage_service("Spooler", ServiceAction::Restart)
            .unwrap();

        assert!(response.success);
        assert!(response.message.contains("restarted"));
    }

    #[test]
    fn test_scm_manage_service_failure_surfaces_stderr() {
        let mock = powershell_mock(1, "", "Service 'Missing' was not found.\n");
        let response = scm(&mock)
            .manage_service("Missing", ServiceAction::Stop)
            .unwrap();

        assert!(!response.success);
        assert_eq!(response.message, "Service 'Missing' was not found.");
    }

    #[test]
    fn test_scm_rejects_unspecified_action() {
        let mock = Arc::new(MockCommandRunner::new());
        let err = scm(&mock)
            .manage_service("Spooler", ServiceAction::Unspecified)
            .unwrap_err();

        assert!(matches!(err, BridgeError::ExecutionFailed(_)));
    }

    #[test]
    fn test_scm_rejects_invalid_service_names() {
        let mock = Arc::new(MockCommandRunner::new());
        let manager = scm(&mock);

        for bad in [
            "",
            "Spooler'; Remove-Item C:\\",
            "service name",
            "name|echo",
        ] {
            let err = manager
                .manage_service(bad, ServiceAction::Start)
                .unwrap_err();
            assert!(
                matches!(err, BridgeError::ExecutionFailed(_)),
                "should reject {bad}"
            );
        }
    }

    #[test]
    fn test_winget_available_when_version_succeeds() {
        let mock = Arc::new(MockCommandRunner::new());
        mock.set_response(WINGET_BIN, "--version", 0, b"v1.7.10582\n", b"");
        assert!(winget(&mock, true).is_available());
    }

    #[test]
    fn test_winget_unavailable_without_binary() {
        let mock = Arc::new(MockCommandRunner::new());
        assert!(!winget(&mock, true).is_available());
    }

    #[test]
    fn test_winget_list_parses_table_after_rule() {
        let mock = Arc::new(MockCommandRunner::new());
        mock.set_response(WINGET_BIN, "list", 0, WINGET_LISTING.as_bytes(), b"");

        let packages = winget(&mock, true).list_installed(None).unwrap();

        // Header (above the rule) must not leak into the results.
        assert_eq!(packages.len(), 4);
        assert_eq!(packages[0].name, "Git");
        assert_eq!(packages[0].version, "2.45.1");
        assert_eq!(packages[0].description, "Git.Git");
        assert_eq!(packages[0].architecture, WINGET_UNKNOWN_ARCH);

        // Rows without an Available column still parse.
        assert_eq!(packages[1].name, "7-Zip");
        assert_eq!(packages[1].description, "7zip.7zip");

        // Multi-word display names keep their spaces.
        assert_eq!(packages[2].name, "Visual Studio Code");
        assert_eq!(packages[2].version, "1.90.0");
    }

    #[test]
    fn test_winget_list_filters_by_name_and_id() {
        let mock = Arc::new(MockCommandRunner::new());
        mock.set_response(WINGET_BIN, "list", 0, WINGET_LISTING.as_bytes(), b"");
        let manager = winget(&mock, true);

        let by_name = manager.list_installed(Some("VISUAL")).unwrap();
        assert_eq!(by_name.len(), 1);
        assert_eq!(by_name[0].name, "Visual Studio Code");

        let by_id = manager.list_installed(Some("7zip")).unwrap();
        assert_eq!(by_id.len(), 1);
        assert_eq!(by_id[0].name, "7-Zip");

        assert!(
            manager
                .list_installed(Some("nothing-matches"))
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn test_winget_list_reports_failure() {
        let mock = Arc::new(MockCommandRunner::new());
        mock.set_response(WINGET_BIN, "list", 1, b"", b"Failed to open source\n");

        let err = winget(&mock, true).list_installed(None).unwrap_err();
        match err {
            BridgeError::ExecutionFailed(message) => {
                assert!(message.contains("Failed to open source"), "got: {message}");
            }
            other => panic!("unexpected error: {other}"),
        }
    }

    #[test]
    fn test_winget_install_success() {
        let mock = Arc::new(MockCommandRunner::new());
        mock.set_response(WINGET_BIN, "install", 0, b"Successfully installed\n", b"");

        let response = winget(&mock, true)
            .install_packages(&["Git.Git", "7zip.7zip"])
            .unwrap();

        assert!(response.success);
        assert_eq!(
            response.installed_packages,
            vec!["Git.Git".to_string(), "7zip.7zip".to_string()]
        );
        assert!(response.failed_packages.is_empty());
    }

    #[test]
    fn test_winget_install_failure_reports_stderr() {
        let mock = Arc::new(MockCommandRunner::new());
        mock.set_response(WINGET_BIN, "install", 1, b"", b"No package found\n");

        let response = winget(&mock, true)
            .install_packages(&["Nope.Nope"])
            .unwrap();

        assert!(!response.success);
        assert_eq!(response.failed_packages, vec!["Nope.Nope".to_string()]);
        assert!(response.message.contains("No package found"));
        assert!(response.installed_packages.is_empty());
    }

    #[test]
    fn test_winget_install_requires_elevation() {
        let mock = Arc::new(MockCommandRunner::new());
        let err = winget(&mock, false)
            .install_packages(&["Git.Git"])
            .unwrap_err();

        assert!(matches!(err, BridgeError::PermissionDenied(_)));
    }

    #[test]
    fn test_winget_install_rejects_invalid_ids() {
        let mock = Arc::new(MockCommandRunner::new());
        let manager = winget(&mock, true);

        for bad in ["", "Git; Remove-Item", "Git Git", "Git|bash"] {
            let err = manager.install_packages(&[bad]).unwrap_err();
            assert!(
                matches!(err, BridgeError::InvalidPackageName { .. }),
                "should reject {bad}"
            );
        }
    }

    #[test]
    fn test_winget_uninstall_success_and_failure() {
        let mock = Arc::new(MockCommandRunner::new());
        mock.set_response(WINGET_BIN, "uninstall", 0, b"", b"");
        let response = winget(&mock, true).remove_packages(&["Git.Git"]).unwrap();
        assert!(response.success);
        assert_eq!(response.removed_packages, vec!["Git.Git".to_string()]);

        let failing = Arc::new(MockCommandRunner::new());
        failing.set_response(WINGET_BIN, "uninstall", 1, b"", b"uninstall failed\n");
        let response = winget(&failing, true)
            .remove_packages(&["Git.Git"])
            .unwrap();
        assert!(!response.success);
        assert_eq!(response.failed_packages, vec!["Git.Git".to_string()]);
    }

    #[test]
    fn test_adapter_reports_honest_capabilities() {
        let mock = Arc::new(MockCommandRunner::new());
        mock.set_response(POWERSHELL_BIN, "-NoProfile", 0, b"5\n", b"");
        mock.set_response(WINGET_BIN, "--version", 0, b"v1.7.10582\n", b"");

        let runner: Arc<dyn CommandRunner> = mock.clone();
        let adapter = WindowsPlatformAdapter::with_runner(runner, true);

        assert_eq!(adapter.name(), "windows");
        assert_eq!(adapter.services().manager_name(), "windows-scm");
        assert_eq!(adapter.packages().manager_name(), "winget");

        let caps = adapter.capabilities();
        assert!(caps.can_manage_services);
        assert_eq!(caps.service_manager_name, "windows-scm");
        assert!(caps.can_query_packages);
        assert!(caps.can_install_packages);
        assert_eq!(caps.package_manager_name, "winget");
        assert!(caps.is_elevated);
        assert!(!caps.has_passwordless_sudo);

        assert!(adapter.processes().list_processes().is_ok());
    }

    #[test]
    fn test_adapter_without_tools_reports_unavailable() {
        let mock = Arc::new(MockCommandRunner::new());
        let runner: Arc<dyn CommandRunner> = mock;
        let adapter = WindowsPlatformAdapter::with_runner(runner, false);

        let caps = adapter.capabilities();
        assert!(!caps.can_manage_services);
        assert!(!caps.can_query_packages);
        assert!(!caps.can_install_packages);

        let err = adapter
            .packages()
            .install_packages(&["Git.Git"])
            .unwrap_err();
        assert!(matches!(err, BridgeError::PermissionDenied(_)));
    }
}

#[cfg(test)]
mod desktop_tests {
    use super::*;
    use crate::{InputEvent, MockCommandRunner, WheelAxis};
    use std::sync::Mutex;

    #[derive(Default)]
    struct DesktopRunner {
        attempts: Mutex<Vec<&'static str>>,
    }

    impl CommandRunner for DesktopRunner {
        fn run(
            &self,
            binary: &str,
            args: &[&str],
            _: Duration,
            env: &[(&str, &str)],
        ) -> Result<Output, BridgeError> {
            let mut calls = self.attempts.lock().unwrap_or_else(|e| e.into_inner());
            let mut response = Output {
                status: Default::default(),
                stdout: Vec::new(),
                stderr: Vec::new(),
            };
            if binary == "ffmpeg.exe" {
                let filter = args
                    .windows(2)
                    .find(|pair| pair[0] == "-filter_complex")
                    .map(|pair| pair[1]);
                match filter {
                    Some("gfxcapture=monitor_idx=0,hwdownload,format=bgra") => calls.push("WGC"),
                    Some("ddagrab=output_idx=0,hwdownload,format=bgra") => calls.push("DXGI"),
                    other => panic!("unexpected capture filter {other:?}"),
                }
                return Err(BridgeError::ExecutionFailed("no GPU capture".into()));
            }
            assert_eq!(binary, "powershell.exe");
            let script = args.last().copied().unwrap_or_default();
            assert!(script.contains("OpenInputDesktop"));
            if script.contains("CopyFromScreen") {
                calls.push("GDI");
                let [("KAIRO_FRAME_PATH", path)] = env else {
                    panic!("missing GDI frame path")
                };
                let mut bmp = [0_u8; 58];
                bmp[..2].copy_from_slice(b"BM");
                for (offset, value) in [
                    (2, 58),
                    (10, 54),
                    (14, 40),
                    (18, 1),
                    (22, 1),
                    (26, 1),
                    (28, 24),
                    (54, 42),
                ] {
                    bmp[offset] = value;
                }
                std::fs::write(path, bmp)?;
            } else if script.contains("[KairoInput]::Inject") {
                calls.push("SendInput");
                assert_eq!(
                    env,
                    &[
                        ("KAIRO_KIND", "0"),
                        ("KAIRO_VK", "0"),
                        ("KAIRO_FLAGS", "2048"),
                        ("KAIRO_DX", "0"),
                        ("KAIRO_DY", "0"),
                        ("KAIRO_DATA", "-120")
                    ]
                );
                response.stdout = b"sent".to_vec();
            } else {
                calls.push("session");
                assert!(script.contains("[Console]::Write('ready')"));
                response.stdout = b"ready".to_vec();
            }
            Ok(response)
        }
    }

    #[test]
    fn desktop_calls_capture_fallbacks_in_order_and_dispatches_signed_wheel()
    -> Result<(), BridgeError> {
        let runner = Arc::new(DesktopRunner::default());
        let desktop = WindowsDesktop {
            native_runner: Some(runner.clone()),
        };
        assert_eq!(desktop.capture_frame()?.rgb, [0, 0, 42]);
        desktop.inject(InputEvent::Wheel {
            axis: WheelAxis::Vertical,
            steps: -1,
        })?;
        assert_eq!(
            *runner.attempts.lock().unwrap_or_else(|e| e.into_inner()),
            ["session", "WGC", "DXGI", "GDI", "SendInput"]
        );
        Ok(())
    }

    #[test]
    fn headless_exit_is_typed_and_empty_sendinput_ack_is_an_error() {
        let runner = Arc::new(MockCommandRunner::new());
        let desktop = WindowsDesktop {
            native_runner: Some(runner.clone()),
        };
        runner.set_response(POWERSHELL_BIN, "-NoProfile", 42, b"", b"");
        assert!(matches!(
            desktop.check_session(),
            Err(BridgeError::Unsupported(_))
        ));
        runner.set_response(POWERSHELL_BIN, "-NoProfile", 0, b"", b"");
        assert!(matches!(
            desktop.inject(InputEvent::PointerMove { dx: 1, dy: 0 }),
            Err(BridgeError::ExecutionFailed(_))
        ));
    }
}
