use crate::capability::{DisplayBackendCapabilities, PlatformCapabilities};
use crate::error::BridgeError;
use kairo_protocol::v1::{
    InstallPackagesResponse, InstalledPackage, ManageServiceResponse, ProcessInfo,
    RemovePackagesResponse, ServiceAction, SystemService,
};
use std::path::PathBuf;

pub trait ServiceOps: Send + Sync {
    fn manager_name(&self) -> &'static str;
    fn is_available(&self) -> bool;
    fn list_services(&self) -> Result<Vec<SystemService>, BridgeError>;
    fn manage_service(
        &self,
        service_name: &str,
        action: ServiceAction,
    ) -> Result<ManageServiceResponse, BridgeError>;
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct PackageDesktopEntry {
    /// Freedesktop desktop-file ID without the .desktop suffix.
    pub desktop_id: String,
    pub path: PathBuf,
}

pub trait PackageOps: Send + Sync {
    fn manager_name(&self) -> &'static str;
    fn is_available(&self) -> bool;
    fn list_installed(&self, filter: Option<&str>) -> Result<Vec<InstalledPackage>, BridgeError>;
    fn installed_desktop_entries(
        &self,
        _package_name: &str,
    ) -> Result<Vec<PackageDesktopEntry>, BridgeError> {
        Ok(Vec::new())
    }
    fn install_packages(
        &self,
        package_names: &[&str],
    ) -> Result<InstallPackagesResponse, BridgeError>;
    fn remove_packages(
        &self,
        package_names: &[&str],
    ) -> Result<RemovePackagesResponse, BridgeError>;
}

pub trait ProcessOps: Send + Sync {
    fn list_processes(&self) -> Result<Vec<ProcessInfo>, BridgeError>;
    fn kill_process(&self, pid: u32, signal: i32) -> Result<(), BridgeError>;
}

/// One full frame in row-major RGB24, top row first, without row padding.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DisplayFrame {
    pub width: u32,
    pub height: u32,
    pub rgb: Vec<u8>,
}

pub trait DisplayCaptureOps: Send + Sync {
    fn capture_frame(&self) -> Result<DisplayFrame, BridgeError>;
}

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum PointerButton {
    Left,
    Middle,
    Right,
}

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum WheelAxis {
    Horizontal,
    Vertical,
}

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum InputEvent {
    /// Physical key on USB HID usage page 0x07.
    Key { usage: u16, pressed: bool },
    /// Relative pointer motion in device units.
    PointerMove { dx: i32, dy: i32 },
    PointerButton {
        button: PointerButton,
        pressed: bool,
    },
    /// Positive steps move up or right.
    Wheel { axis: WheelAxis, steps: i32 },
}

pub trait InputInjectionOps: Send + Sync {
    fn inject(&self, event: InputEvent) -> Result<(), BridgeError>;
}

pub trait PlatformAdapter: Send + Sync {
    fn name(&self) -> &'static str;
    fn capabilities(&self) -> PlatformCapabilities;
    fn services(&self) -> &dyn ServiceOps;
    fn packages(&self) -> &dyn PackageOps;
    fn processes(&self) -> &dyn ProcessOps;

    fn display_capabilities(&self) -> DisplayBackendCapabilities {
        DisplayBackendCapabilities::default()
    }

    fn display_capture(&self) -> Option<&dyn DisplayCaptureOps> {
        None
    }

    fn input_injection(&self) -> Option<&dyn InputInjectionOps> {
        None
    }
}
