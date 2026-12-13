#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PlatformCapabilities {
    pub can_manage_services: bool,
    pub service_manager_name: String,
    pub can_install_packages: bool,
    pub can_query_packages: bool,
    pub package_manager_name: String,
    pub can_manage_processes: bool,
    pub is_elevated: bool,
    pub has_passwordless_sudo: bool,
}

impl PlatformCapabilities {
    #[must_use]
    pub fn is_fully_capable(&self) -> bool {
        self.can_manage_services && self.can_install_packages && self.can_manage_processes
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AdapterSupportState {
    Supported,
    Partial { reason: String },
    Unavailable { reason: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DisplayBackendCapabilities {
    pub capture: AdapterSupportState,
    pub input: AdapterSupportState,
}

impl DisplayBackendCapabilities {
    pub(crate) fn unavailable(reason: String) -> Self {
        let state = AdapterSupportState::Unavailable { reason };
        Self {
            capture: state.clone(),
            input: state,
        }
    }
}

impl Default for DisplayBackendCapabilities {
    fn default() -> Self {
        Self::unavailable("this adapter has no desktop backend configured".into())
    }
}
