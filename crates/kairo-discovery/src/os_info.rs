use kairo_protocol::v1::{OsFamily, PlatformSupportTier};
use std::fs;
use sysinfo::System;
use tracing::debug;

pub struct OsRelease {
    pub family: OsFamily,
    pub id: String,
    pub name: String,
    pub version: String,
    pub version_id: String,
    pub pretty_name: String,
    pub support_tier: PlatformSupportTier,
    /// Whether Kairo has an adapter for this platform. Individual package and
    /// service operations still depend on installed tools and privileges.
    pub native_adapter_available: bool,
}

impl Default for OsRelease {
    fn default() -> Self {
        Self {
            family: os_family(),
            id: String::new(),
            name: String::new(),
            version: String::new(),
            version_id: String::new(),
            pretty_name: String::new(),
            support_tier: PlatformSupportTier::Unspecified,
            native_adapter_available: has_native_adapter(os_family()),
        }
    }
}

pub fn detect() -> OsRelease {
    if cfg!(target_os = "linux") {
        detect_linux()
    } else if cfg!(target_os = "windows") {
        detect_windows()
    } else if cfg!(target_os = "macos") {
        detect_macos()
    } else {
        OsRelease::default()
    }
}

pub fn hostname() -> String {
    System::host_name().unwrap_or_else(|| {
        #[cfg(unix)]
        {
            read_file_trimmed("/etc/hostname").unwrap_or_default()
        }
        #[cfg(windows)]
        {
            std::env::var("COMPUTERNAME").unwrap_or_default()
        }
        #[cfg(not(any(unix, windows)))]
        {
            String::new()
        }
    })
}

fn detect_linux() -> OsRelease {
    let contents = match fs::read_to_string("/etc/os-release") {
        Ok(c) => c,
        Err(e) => {
            debug!(error = %e, "could not read /etc/os-release");
            return OsRelease {
                family: OsFamily::Linux,
                support_tier: PlatformSupportTier::Unspecified,
                native_adapter_available: has_native_adapter(OsFamily::Linux),
                ..Default::default()
            };
        }
    };

    let mut release = parse_os_release_str(&contents);
    release.support_tier = classify_tier(&release.id);
    release.native_adapter_available = has_native_adapter(release.family);
    release
}

fn detect_windows() -> OsRelease {
    let long_name = System::long_os_version().unwrap_or_else(|| "Windows".to_string());
    let ver = System::os_version().unwrap_or_default();

    OsRelease {
        family: OsFamily::Windows,
        id: "windows".to_string(),
        name: "Windows".to_string(),
        version: ver.clone(),
        version_id: ver,
        pretty_name: long_name,
        support_tier: PlatformSupportTier::Tier3,
        native_adapter_available: has_native_adapter(OsFamily::Windows),
    }
}

fn detect_macos() -> OsRelease {
    let long_name = System::long_os_version().unwrap_or_else(|| "macOS".to_string());
    let ver = System::os_version().unwrap_or_default();

    OsRelease {
        family: OsFamily::Macos,
        id: "macos".to_string(),
        name: "macOS".to_string(),
        version: ver.clone(),
        version_id: ver,
        pretty_name: long_name,
        support_tier: PlatformSupportTier::Tier3,
        native_adapter_available: has_native_adapter(OsFamily::Macos),
    }
}

pub fn classify_tier(distro_id: &str) -> PlatformSupportTier {
    match distro_id.to_lowercase().as_str() {
        "ubuntu" | "debian" | "arch" | "archarm" => PlatformSupportTier::Tier1,
        "parrot" | "fedora" | "alpine" | "almalinux" | "rocky" | "centos" | "opensuse" => {
            PlatformSupportTier::Tier2
        }
        "windows" | "macos" | "darwin" => PlatformSupportTier::Tier3,
        _ => PlatformSupportTier::Unspecified,
    }
}

fn has_native_adapter(family: OsFamily) -> bool {
    // Keep this aligned with kairo-bridge::select_adapter: Linux distributions
    // share GenericLinuxAdapter, Windows has its own adapter, and other OSes
    // select unsupported-platform. Tool availability is a separate capability.
    matches!(family, OsFamily::Linux | OsFamily::Windows)
}

fn parse_os_release_str(contents: &str) -> OsRelease {
    let mut release = OsRelease {
        family: OsFamily::Linux,
        native_adapter_available: has_native_adapter(OsFamily::Linux),
        ..Default::default()
    };

    for line in contents.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some((key, val)) = line.split_once('=') {
            let val = unquote(val.trim());
            match key.trim() {
                "ID" => release.id = val,
                "NAME" => release.name = val,
                "VERSION" => release.version = val,
                "VERSION_ID" => release.version_id = val,
                "PRETTY_NAME" => release.pretty_name = val,
                _ => {}
            }
        }
    }

    release
}

fn unquote(s: &str) -> String {
    if ((s.starts_with('"') && s.ends_with('"')) || (s.starts_with('\'') && s.ends_with('\'')))
        && s.len() >= 2
    {
        return s[1..s.len() - 1].to_string();
    }
    s.to_string()
}

fn os_family() -> OsFamily {
    if cfg!(target_os = "linux") {
        OsFamily::Linux
    } else if cfg!(target_os = "windows") {
        OsFamily::Windows
    } else if cfg!(target_os = "macos") {
        OsFamily::Macos
    } else {
        OsFamily::Unknown
    }
}

#[cfg(unix)]
fn read_file_trimmed(path: &str) -> Option<String> {
    fs::read_to_string(path).ok().map(|s| s.trim().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_detect_runs_without_panic() {
        let release = detect();
        assert_eq!(
            release.native_adapter_available,
            has_native_adapter(release.family)
        );
    }

    #[test]
    fn test_parse_os_release_ubuntu() {
        let contents = r#"
PRETTY_NAME="Ubuntu 24.04 LTS"
NAME="Ubuntu"
VERSION_ID="24.04"
VERSION="24.04 LTS (Noble Numbat)"
ID=ubuntu
"#;
        let r = parse_os_release_str(contents);
        assert_eq!(r.id, "ubuntu");
        assert_eq!(r.name, "Ubuntu");
        assert_eq!(r.version_id, "24.04");
        assert_eq!(r.pretty_name, "Ubuntu 24.04 LTS");
    }

    #[test]
    fn test_parse_os_release_arch() {
        let contents = "NAME=\"Arch Linux\"\nID=arch\nPRETTY_NAME=\"Arch Linux\"\n";
        let r = parse_os_release_str(contents);
        assert_eq!(r.id, "arch");
        assert_eq!(classify_tier(&r.id), PlatformSupportTier::Tier1);
    }

    #[test]
    fn test_classify_tier() {
        assert_eq!(classify_tier("ubuntu"), PlatformSupportTier::Tier1);
        assert_eq!(classify_tier("debian"), PlatformSupportTier::Tier1);
        assert_eq!(classify_tier("arch"), PlatformSupportTier::Tier1);
        assert_eq!(classify_tier("fedora"), PlatformSupportTier::Tier2);
        assert_eq!(classify_tier("alpine"), PlatformSupportTier::Tier2);
        assert_eq!(classify_tier("windows"), PlatformSupportTier::Tier3);
        assert_eq!(
            classify_tier("unknown-os"),
            PlatformSupportTier::Unspecified
        );
    }

    #[test]
    fn native_adapter_matches_supported_platforms() {
        for id in [
            "debian",
            "ubuntu",
            "arch",
            "archarm",
            "fedora",
            "parrot",
            "alpine",
            "unknown-linux",
        ] {
            let release = parse_os_release_str(&format!("ID={id}\n"));
            assert!(release.native_adapter_available, "{id}");
        }
        assert!(detect_windows().native_adapter_available);
        assert!(!detect_macos().native_adapter_available);
        assert!(!has_native_adapter(OsFamily::Unknown));
    }
}
