use crate::common::CommandRunner;
use crate::error::BridgeError;
use crate::package::validation::validate_package_names;
use crate::traits::PackageOps;
use kairo_protocol::v1::{InstallPackagesResponse, InstalledPackage, RemovePackagesResponse};
use std::process::Output;
use std::sync::Arc;
use std::time::Duration;
use tracing::debug;

/// RPM query format: one tab-separated record per installed package.
const RPM_QUERY_FORMAT: &str = "%{NAME}\t%{VERSION}-%{RELEASE}\t%{ARCH}\t%{SUMMARY}\n";

/// Pin the locale so transaction failures stay parseable and untranslated.
const NONINTERACTIVE_ENV: &[(&str, &str)] = &[("LC_ALL", "C")];

const PROBE_TIMEOUT: Duration = Duration::from_millis(1500);
const QUERY_TIMEOUT: Duration = Duration::from_secs(10);
const TRANSACTION_TIMEOUT: Duration = Duration::from_secs(300);

pub struct DnfPackageManager {
    runner: Arc<dyn CommandRunner>,
    sudo_prefix: bool,
    can_modify: bool,
}

impl DnfPackageManager {
    #[must_use]
    pub fn new(runner: Arc<dyn CommandRunner>, sudo_prefix: bool, can_modify: bool) -> Self {
        Self {
            runner,
            sudo_prefix,
            can_modify,
        }
    }

    /// Run `dnf` either directly (already root) or through `sudo -n`.
    fn run_dnf(&self, args: &[&str], timeout: Duration) -> Result<Output, BridgeError> {
        if self.sudo_prefix {
            let mut sudo_args: Vec<&str> = Vec::with_capacity(args.len() + 2);
            sudo_args.push("-n");
            sudo_args.push("dnf");
            sudo_args.extend_from_slice(args);
            self.runner
                .run("sudo", &sudo_args, timeout, NONINTERACTIVE_ENV)
        } else {
            self.runner.run("dnf", args, timeout, NONINTERACTIVE_ENV)
        }
    }

    fn ensure_can_modify(&self, action: &str) -> Result<(), BridgeError> {
        if self.can_modify {
            Ok(())
        } else {
            Err(BridgeError::PermissionDenied(format!(
                "{action} packages requires root or passwordless sudo"
            )))
        }
    }
}

/// RPM prints `(none)` for unset metadata fields; surface those as empty strings.
fn clean_field(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("(none)") {
        String::new()
    } else {
        trimmed.to_string()
    }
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

impl PackageOps for DnfPackageManager {
    fn manager_name(&self) -> &'static str {
        "dnf"
    }

    fn is_available(&self) -> bool {
        let res = self.runner.run("dnf", &["--version"], PROBE_TIMEOUT, &[]);
        res.is_ok_and(|out| out.status.success())
    }

    fn list_installed(&self, filter: Option<&str>) -> Result<Vec<InstalledPackage>, BridgeError> {
        // `rpm -qa` is the canonical installed-set query on every dnf host and
        // does not take the dnf transaction lock, so listing stays read-only.
        let output = self.runner.run(
            "rpm",
            &["-qa", "--qf", RPM_QUERY_FORMAT],
            QUERY_TIMEOUT,
            &[],
        )?;

        if !output.status.success() {
            return Err(BridgeError::ExecutionFailed(format!(
                "rpm -qa failed: {}",
                failure_message("rpm -qa", &output)
            )));
        }

        let stdout = String::from_utf8_lossy(&output.stdout);
        let mut packages = Vec::new();
        let filter_lower = filter.map(|f| f.to_lowercase());

        for line in stdout.lines() {
            let parts: Vec<&str> = line.split('\t').collect();
            if parts.len() < 3 {
                continue;
            }

            let name = parts[0].trim();
            if name.is_empty() {
                continue;
            }

            let version = parts[1].trim().to_string();
            let architecture = clean_field(parts[2]);
            let description = clean_field(&parts[3..].join("\t"));

            if let Some(ref query) = filter_lower
                && !name.to_lowercase().contains(query.as_str())
                && !description.to_lowercase().contains(query.as_str())
            {
                continue;
            }

            packages.push(InstalledPackage {
                name: name.to_string(),
                version,
                architecture,
                description,
            });
        }

        Ok(packages)
    }

    #[cfg(target_os = "linux")]
    fn installed_desktop_entries(
        &self,
        package_name: &str,
    ) -> Result<Vec<crate::traits::PackageDesktopEntry>, BridgeError> {
        super::desktop::query(self.runner.as_ref(), "rpm", "-ql", package_name)
    }

    fn install_packages(
        &self,
        package_names: &[&str],
    ) -> Result<InstallPackagesResponse, BridgeError> {
        validate_package_names(package_names)?;
        self.ensure_can_modify("installing")?;

        debug!(packages = ?package_names, "executing dnf install");

        let mut args: Vec<&str> = vec!["install", "-y"];
        args.extend_from_slice(package_names);

        let output = self.run_dnf(&args, TRANSACTION_TIMEOUT)?;

        if output.status.success() {
            Ok(InstallPackagesResponse {
                success: true,
                message: format!("successfully installed: {}", package_names.join(", ")),
                installed_packages: package_names.iter().map(|s| s.to_string()).collect(),
                failed_packages: Vec::new(),
                app_results: Vec::new(),
            })
        } else {
            Ok(InstallPackagesResponse {
                success: false,
                message: failure_message("dnf install", &output),
                installed_packages: Vec::new(),
                failed_packages: package_names.iter().map(|s| s.to_string()).collect(),
                app_results: Vec::new(),
            })
        }
    }

    fn remove_packages(
        &self,
        package_names: &[&str],
    ) -> Result<RemovePackagesResponse, BridgeError> {
        validate_package_names(package_names)?;
        self.ensure_can_modify("removing")?;

        debug!(packages = ?package_names, "executing dnf remove");

        let mut args: Vec<&str> = vec!["remove", "-y"];
        args.extend_from_slice(package_names);

        let output = self.run_dnf(&args, TRANSACTION_TIMEOUT)?;

        if output.status.success() {
            Ok(RemovePackagesResponse {
                success: true,
                message: format!("successfully removed: {}", package_names.join(", ")),
                removed_packages: package_names.iter().map(|s| s.to_string()).collect(),
                failed_packages: Vec::new(),
            })
        } else {
            Ok(RemovePackagesResponse {
                success: false,
                message: failure_message("dnf remove", &output),
                removed_packages: Vec::new(),
                failed_packages: package_names.iter().map(|s| s.to_string()).collect(),
            })
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::common::MockCommandRunner;

    const RPM_LISTING: &str = concat!(
        "curl\t8.5.0-1.fc40\tx86_64\tA utility for getting files from remote servers\n",
        "bash\t5.2.26-1.fc40\tx86_64\tThe GNU Bourne Again shell\n",
        "gpg-pubkey\t1234abcd-5678\t(none)\t(none)\n",
    );

    fn manager(
        mock: &Arc<MockCommandRunner>,
        sudo_prefix: bool,
        can_modify: bool,
    ) -> DnfPackageManager {
        let runner: Arc<dyn CommandRunner> = mock.clone();
        DnfPackageManager::new(runner, sudo_prefix, can_modify)
    }

    #[test]
    fn test_manager_name() {
        let mock = Arc::new(MockCommandRunner::new());
        assert_eq!(manager(&mock, false, true).manager_name(), "dnf");
    }

    #[test]
    fn test_is_available_true_when_dnf_responds() {
        let mock = Arc::new(MockCommandRunner::new());
        mock.set_response("dnf", "--version", 0, b"4.19.0\n", b"");
        assert!(manager(&mock, false, true).is_available());
    }

    #[test]
    fn test_is_available_false_when_dnf_missing() {
        let mock = Arc::new(MockCommandRunner::new());
        assert!(!manager(&mock, false, true).is_available());
    }

    #[test]
    fn test_list_installed_parses_rpm_output() {
        let mock = Arc::new(MockCommandRunner::new());
        mock.set_response("rpm", "-qa", 0, RPM_LISTING.as_bytes(), b"");

        let packages = manager(&mock, false, true).list_installed(None).unwrap();

        assert_eq!(packages.len(), 3);
        assert_eq!(packages[0].name, "curl");
        assert_eq!(packages[0].version, "8.5.0-1.fc40");
        assert_eq!(packages[0].architecture, "x86_64");
        assert_eq!(
            packages[0].description,
            "A utility for getting files from remote servers"
        );

        // `(none)` metadata is reported as an empty field, never as a literal.
        assert_eq!(packages[2].name, "gpg-pubkey");
        assert_eq!(packages[2].architecture, "");
        assert_eq!(packages[2].description, "");
    }

    #[test]
    fn test_list_installed_applies_name_and_description_filter() {
        let mock = Arc::new(MockCommandRunner::new());
        mock.set_response("rpm", "-qa", 0, RPM_LISTING.as_bytes(), b"");
        let mgr = manager(&mock, false, true);

        let by_name = mgr.list_installed(Some("BASH")).unwrap();
        assert_eq!(by_name.len(), 1);
        assert_eq!(by_name[0].name, "bash");

        let by_description = mgr.list_installed(Some("remote servers")).unwrap();
        assert_eq!(by_description.len(), 1);
        assert_eq!(by_description[0].name, "curl");

        let no_match = mgr.list_installed(Some("does-not-exist")).unwrap();
        assert!(no_match.is_empty());
    }

    #[test]
    fn test_list_installed_reports_rpm_failure() {
        let mock = Arc::new(MockCommandRunner::new());
        mock.set_response("rpm", "-qa", 2, b"", b"rpm: database corrupt\n");

        let err = manager(&mock, false, true)
            .list_installed(None)
            .unwrap_err();
        match err {
            BridgeError::ExecutionFailed(message) => {
                assert!(message.contains("database corrupt"), "got: {message}");
            }
            other => panic!("unexpected error: {other}"),
        }
    }

    #[test]
    fn test_install_runs_dnf_directly_when_root() {
        let mock = Arc::new(MockCommandRunner::new());
        mock.set_response("dnf", "install", 0, b"Complete!\n", b"");

        let response = manager(&mock, false, true)
            .install_packages(&["curl", "git"])
            .unwrap();

        assert!(response.success);
        assert_eq!(
            response.installed_packages,
            vec!["curl".to_string(), "git".to_string()]
        );
        assert!(response.failed_packages.is_empty());
    }

    #[test]
    fn test_install_uses_sudo_prefix_when_requested() {
        let mock = Arc::new(MockCommandRunner::new());
        // The sudo path keys on "sudo -n", so a bare `dnf install` mock cannot
        // satisfy this call: it proves the manager routes through sudo.
        mock.set_response("sudo", "-n", 0, b"Complete!\n", b"");
        mock.set_response("dnf", "install", 1, b"", b"must not be called\n");

        let response = manager(&mock, true, true)
            .install_packages(&["curl"])
            .unwrap();

        assert!(response.success);
        assert_eq!(response.installed_packages, vec!["curl".to_string()]);
    }

    #[test]
    fn test_install_failure_reports_stderr() {
        let mock = Arc::new(MockCommandRunner::new());
        mock.set_response(
            "dnf",
            "install",
            1,
            b"",
            b"Error: Unable to find a match: nope\n",
        );

        let response = manager(&mock, false, true)
            .install_packages(&["nope"])
            .unwrap();

        assert!(!response.success);
        assert_eq!(response.message, "Error: Unable to find a match: nope");
        assert_eq!(response.failed_packages, vec!["nope".to_string()]);
        assert!(response.installed_packages.is_empty());
    }

    #[test]
    fn test_install_rejects_invalid_package_names() {
        let mock = Arc::new(MockCommandRunner::new());
        let mgr = manager(&mock, false, true);

        for bad in [
            "",
            "curl; rm -rf /",
            "curl|bash",
            "pkg with spaces",
            "-flag",
        ] {
            let err = mgr.install_packages(&[bad]).unwrap_err();
            assert!(
                matches!(err, BridgeError::InvalidPackageName { .. }),
                "should reject {bad}: {err}"
            );
        }
    }

    #[test]
    fn test_install_requires_privileges() {
        let mock = Arc::new(MockCommandRunner::new());
        let mgr = manager(&mock, false, false);

        let err = mgr.install_packages(&["curl"]).unwrap_err();
        assert!(matches!(err, BridgeError::PermissionDenied(_)));
    }

    #[test]
    fn test_remove_uses_dnf_remove_with_sudo() {
        let mock = Arc::new(MockCommandRunner::new());
        mock.set_response("sudo", "-n", 0, b"Removed:\n  curl\n", b"");

        let response = manager(&mock, true, true)
            .remove_packages(&["curl"])
            .unwrap();

        assert!(response.success);
        assert_eq!(response.removed_packages, vec!["curl".to_string()]);
    }

    #[test]
    fn test_remove_failure_reports_stdout_fallback() {
        let mock = Arc::new(MockCommandRunner::new());
        mock.set_response("dnf", "remove", 1, b"No match for argument: nope\n", b"");

        let response = manager(&mock, false, true)
            .remove_packages(&["nope"])
            .unwrap();

        assert!(!response.success);
        assert_eq!(response.message, "No match for argument: nope");
        assert_eq!(response.failed_packages, vec!["nope".to_string()]);
    }

    #[test]
    fn test_remove_requires_privileges() {
        let mock = Arc::new(MockCommandRunner::new());
        let mgr = manager(&mock, false, false);

        let err = mgr.remove_packages(&["curl"]).unwrap_err();
        assert!(matches!(err, BridgeError::PermissionDenied(_)));
    }
}
