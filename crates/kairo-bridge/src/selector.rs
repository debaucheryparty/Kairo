use crate::capability::PlatformCapabilities;
use crate::common::{CommandRunner, CommonProcessManager};
use crate::linux::GenericLinuxAdapter;
use crate::package::{
    AptPackageManager, DnfPackageManager, PacmanPackageManager, UnsupportedPackageManager,
};
use crate::service::{OpenRcServiceManager, SystemdServiceManager, UnsupportedServiceManager};
use crate::traits::{PackageOps, PlatformAdapter, ServiceOps};
use crate::windows::WindowsPlatformAdapter;
use kairo_protocol::v1::{InitSystem, OsFamily, SystemProfile};
use std::sync::Arc;

pub fn select_adapter(
    profile: &SystemProfile,
    runner: Arc<dyn CommandRunner>,
) -> Box<dyn PlatformAdapter> {
    let is_elevated = profile.is_elevated;
    let os_id = profile.os_id.to_lowercase();

    if profile.os_family == OsFamily::Windows as i32 || os_id == "windows" {
        return Box::new(WindowsPlatformAdapter::with_runner(runner, is_elevated));
    }

    // Foreign profiles must not accidentally select Linux tooling merely because
    // an init enum or distribution ID happens to be populated.
    if profile.os_family != OsFamily::Linux as i32 {
        return Box::new(GenericLinuxAdapter::new(
            "unsupported-platform",
            Box::new(UnsupportedServiceManager::new(
                "no native service adapter for this OS",
            )),
            Box::new(UnsupportedPackageManager::new(
                "no native package adapter for this OS",
            )),
            Box::new(CommonProcessManager::new()),
            PlatformCapabilities {
                is_elevated,
                ..Default::default()
            },
        ));
    }

    let has_sudo = profile.sudo_passwordless || profile.has_sudo;
    let can_modify = is_elevated || has_sudo;
    let sudo_prefix = !is_elevated && has_sudo;

    // 1. Service Manager Selection (independent of distribution name!)
    let service_mgr: Box<dyn ServiceOps> = match InitSystem::try_from(profile.init_system) {
        Ok(InitSystem::Systemd) => {
            Box::new(SystemdServiceManager::new(runner.clone(), sudo_prefix))
        }
        Ok(InitSystem::Openrc) => Box::new(OpenRcServiceManager::new(runner.clone(), sudo_prefix)),
        _ => Box::new(UnsupportedServiceManager::new(
            "no supported init system (neither systemd nor openrc detected)",
        )),
    };

    // 2. Package Manager Selection based on actual detected tools & distribution
    let has_pkg = |name: &str| {
        profile
            .package_managers
            .iter()
            .any(|p| p.name.eq_ignore_ascii_case(name))
    };

    let package_mgr: Box<dyn PackageOps> =
        if has_pkg("pacman") || os_id == "arch" || os_id == "archarm" {
            Box::new(PacmanPackageManager::new(
                runner.clone(),
                sudo_prefix,
                can_modify,
            ))
        } else if has_pkg("apt")
            || has_pkg("apt-get")
            || matches!(os_id.as_str(), "ubuntu" | "debian" | "parrot")
        {
            Box::new(AptPackageManager::new(
                runner.clone(),
                sudo_prefix,
                can_modify,
            ))
        } else if has_pkg("dnf")
            || matches!(
                os_id.as_str(),
                "fedora" | "rhel" | "centos" | "rocky" | "almalinux" | "alma"
            )
        {
            Box::new(DnfPackageManager::new(
                runner.clone(),
                sudo_prefix,
                can_modify,
            ))
        } else {
            Box::new(UnsupportedPackageManager::new(format!(
                "no supported native package manager for distribution '{os_id}'"
            )))
        };

    let can_manage_services = service_mgr.is_available();
    let service_manager_name = service_mgr.manager_name().to_string();
    let can_query_packages = package_mgr.is_available();
    let can_install_packages = can_query_packages && can_modify;
    let package_manager_name = package_mgr.manager_name().to_string();

    let capabilities = PlatformCapabilities {
        can_manage_services,
        service_manager_name,
        can_install_packages,
        can_query_packages,
        package_manager_name,
        can_manage_processes: true,
        is_elevated,
        has_passwordless_sudo: has_sudo,
    };

    let adapter_name: &'static str = match os_id.as_str() {
        "ubuntu" => "ubuntu",
        "debian" => "debian",
        "arch" | "archarm" => "arch",
        "fedora" => "fedora",
        "rhel" => "rhel",
        "centos" => "centos",
        "rocky" => "rocky",
        "almalinux" | "alma" => "almalinux",
        _ => {
            if profile.os_family == OsFamily::Linux as i32 {
                "generic-linux"
            } else {
                "unsupported-platform"
            }
        }
    };

    Box::new(GenericLinuxAdapter::new(
        adapter_name,
        service_mgr,
        package_mgr,
        Box::new(CommonProcessManager::new()),
        capabilities,
    ))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::common::MockCommandRunner;
    use kairo_protocol::v1::PackageManager;

    fn base_profile(os_family: OsFamily, os_id: &str) -> SystemProfile {
        SystemProfile {
            os_family: os_family as i32,
            os_id: os_id.to_string(),
            init_system: InitSystem::Systemd as i32,
            is_elevated: true,
            ..Default::default()
        }
    }

    #[test]
    fn foreign_profiles_do_not_select_linux_apis() {
        let mock = Arc::new(MockCommandRunner::new());
        mock.set_response("systemctl", "--version", 0, b"systemd 255", b"");
        mock.set_response("apt-get", "--version", 0, b"apt 2", b"");
        let profile = base_profile(OsFamily::Macos, "ubuntu");
        let adapter = select_adapter(&profile, mock);
        assert_eq!(adapter.name(), "unsupported-platform");
        assert!(!adapter.capabilities().can_manage_services);
        assert!(!adapter.capabilities().can_query_packages);
    }

    #[test]
    fn selects_dnf_adapter_for_fedora_profile() {
        let mock = Arc::new(MockCommandRunner::new());
        mock.set_response("systemctl", "--version", 0, b"systemd 255\n", b"");
        mock.set_response("dnf", "--version", 0, b"4.19.0\n", b"");

        let mut profile = base_profile(OsFamily::Linux, "fedora");
        profile.package_managers.push(PackageManager {
            name: "dnf".to_string(),
            version: "4.19.0".to_string(),
            is_usable: true,
            path: "/usr/bin/dnf".to_string(),
        });

        let adapter = select_adapter(&profile, mock);
        assert_eq!(adapter.name(), "fedora");
        let caps = adapter.capabilities();
        assert_eq!(caps.package_manager_name, "dnf");
        assert!(caps.can_query_packages);
        assert!(caps.can_install_packages);
        assert_eq!(caps.service_manager_name, "systemd");
    }

    #[test]
    fn selects_dnf_when_dnf_tool_present_on_rhel_clone() {
        let mock = Arc::new(MockCommandRunner::new());
        mock.set_response("dnf", "--version", 0, b"4.14.0\n", b"");

        let profile = base_profile(OsFamily::Linux, "rocky");
        let adapter = select_adapter(&profile, mock);
        assert_eq!(adapter.name(), "rocky");
        assert_eq!(adapter.packages().manager_name(), "dnf");
    }

    #[test]
    fn selects_windows_adapter_for_windows_profile() {
        let mock = Arc::new(MockCommandRunner::new());
        mock.set_response("powershell.exe", "-NoProfile", 0, b"5\n", b"");
        mock.set_response("winget", "--version", 0, b"v1.8.1911\n", b"");

        let profile = base_profile(OsFamily::Windows, "windows");
        let adapter = select_adapter(&profile, mock);
        assert_eq!(adapter.name(), "windows");
        assert!(adapter.display_capture().is_some());
        assert!(adapter.input_injection().is_some());
        let caps = adapter.capabilities();
        assert_eq!(caps.service_manager_name, "windows-scm");
        assert_eq!(caps.package_manager_name, "winget");
        assert!(caps.can_manage_services);
        assert!(caps.can_query_packages);
        assert!(caps.can_install_packages);
    }
}
