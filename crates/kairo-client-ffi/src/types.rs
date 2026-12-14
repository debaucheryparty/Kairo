use kairo_protocol::v1;

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiClientVersion {
    pub protocol_version: u32,
    pub crate_version: String,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum FfiTlsTrustMode {
    SystemRoots,
    CustomCaPem { pem: String },
    PinnedSha256 { sha256_hex: String },
    AllowInsecurePlaintext,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiConnectionConfig {
    pub endpoints: Vec<String>,
    pub auth_token: String,
    pub client_id: String,
    pub trust_mode: FfiTlsTrustMode,
    pub prefer_h264: bool,
    pub connect_timeout_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiSystemProfile {
    pub os_name: String,
    pub os_family: String,
    pub distro: String,
    pub architecture: String,
    pub cpu_cores: u32,
    pub memory_total_bytes: u64,
    pub display_server: String,
    pub display_backends: Vec<String>,
    pub video_encoders: Vec<String>,
    pub audio_backends: Vec<String>,
    pub package_manager: String,
    pub service_manager: String,
    pub dbus_session_available: bool,
    pub has_hardware_encoder: bool,
    pub shell_program: String,
    pub app_format: String,
    pub supported_os_apis: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiHandshakeInfo {
    pub agent_id: String,
    pub session_id: String,
    pub capabilities: Vec<String>,
    pub system_profile: Option<FfiSystemProfile>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiTlsProbeInfo {
    pub host: String,
    pub port: u16,
    pub sha256_hex: String,
    pub common_names: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiSshHostKeyInfo {
    pub host: String,
    pub port: u16,
    pub algorithm: String,
    pub sha256_fingerprint: String,
    pub openssh_public_key: String,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiSshRequest {
    pub host: String,
    pub port: u16,
    pub username: String,
    pub expected_fingerprint: String,
    pub password: String,
    pub openssh_private_key_pem: String,
    pub passphrase: String,
    pub timeout_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiSshExecResult {
    pub exit_code: i32,
    pub stdout: String,
    pub stderr: String,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiProvisionOptions {
    pub bind_port: u16,
    pub auth_token: String,
    pub use_sudo: bool,
    pub sudo_password: String,
    pub enable_systemd: bool,
    pub install_script_url: String,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiProvisionResult {
    pub success: bool,
    pub endpoint_url: String,
    pub auth_token: String,
    pub tls_cert_sha256: String,
    pub distro: String,
    pub arch: String,
    pub status_message: String,
    pub log_output: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum FfiAppOrigin {
    Unspecified,
    Core,
    UserInstalled,
    SystemUtility,
    Curated,
}

impl From<v1::AppOrigin> for FfiAppOrigin {
    fn from(value: v1::AppOrigin) -> Self {
        match value {
            v1::AppOrigin::Unspecified => Self::Unspecified,
            v1::AppOrigin::Core => Self::Core,
            v1::AppOrigin::UserInstalled => Self::UserInstalled,
            v1::AppOrigin::SystemUtility => Self::SystemUtility,
            v1::AppOrigin::Curated => Self::Curated,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum FfiAppVisibility {
    Unspecified,
    Home,
    Library,
    Hidden,
}

impl From<v1::AppVisibility> for FfiAppVisibility {
    fn from(value: v1::AppVisibility) -> Self {
        match value {
            v1::AppVisibility::Unspecified => Self::Unspecified,
            v1::AppVisibility::Home => Self::Home,
            v1::AppVisibility::Library => Self::Library,
            v1::AppVisibility::Hidden => Self::Hidden,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum FfiAppLaunchMode {
    Unspecified,
    NativeTerminal,
    NativeFiles,
    NativeBrowser,
    NativeUi,
    MobileSurfaceStream,
}

impl From<v1::AppLaunchMode> for FfiAppLaunchMode {
    fn from(value: v1::AppLaunchMode) -> Self {
        match value {
            v1::AppLaunchMode::Unspecified => Self::Unspecified,
            v1::AppLaunchMode::NativeTerminal => Self::NativeTerminal,
            v1::AppLaunchMode::NativeFiles => Self::NativeFiles,
            v1::AppLaunchMode::NativeBrowser => Self::NativeBrowser,
            v1::AppLaunchMode::NativeUi => Self::NativeUi,
            v1::AppLaunchMode::MobileSurfaceStream => Self::MobileSurfaceStream,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum FfiAppListScope {
    Unspecified,
    Home,
    Library,
    Catalog,
}

impl From<FfiAppListScope> for v1::AppListScope {
    fn from(value: FfiAppListScope) -> Self {
        match value {
            FfiAppListScope::Unspecified => Self::Unspecified,
            FfiAppListScope::Home => Self::Home,
            FfiAppListScope::Library => Self::Library,
            FfiAppListScope::Catalog => Self::Catalog,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum FfiPackageAppStatus {
    Unspecified,
    Applied,
    NoEligibleApps,
    ReconcilePending,
}

impl From<v1::PackageAppStatus> for FfiPackageAppStatus {
    fn from(value: v1::PackageAppStatus) -> Self {
        match value {
            v1::PackageAppStatus::Unspecified => Self::Unspecified,
            v1::PackageAppStatus::Applied => Self::Applied,
            v1::PackageAppStatus::NoEligibleApps => Self::NoEligibleApps,
            v1::PackageAppStatus::ReconcilePending => Self::ReconcilePending,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiMobileViewport {
    pub width_dp: u32,
    pub height_dp: u32,
    pub scale_milli: u32,
}

impl From<v1::MobileViewport> for FfiMobileViewport {
    fn from(value: v1::MobileViewport) -> Self {
        Self {
            width_dp: value.width_dp,
            height_dp: value.height_dp,
            scale_milli: value.scale_milli,
        }
    }
}

impl From<FfiMobileViewport> for v1::MobileViewport {
    fn from(value: FfiMobileViewport) -> Self {
        Self {
            width_dp: value.width_dp,
            height_dp: value.height_dp,
            scale_milli: value.scale_milli,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiOsImageSnapshot {
    pub revision: String,
    pub image_id: String,
    pub version: String,
    pub build_number: u64,
    pub manifest_digest_hex: String,
    pub image_digest_hex: String,
    pub bindings_digest_hex: String,
    pub manifest_json: String,
    pub image_json: String,
    pub bindings_json: String,
    pub updated_at_ms: u64,
}

impl From<v1::OsImageSnapshot> for FfiOsImageSnapshot {
    fn from(value: v1::OsImageSnapshot) -> Self {
        Self {
            revision: value.revision,
            image_id: value.image_id,
            version: value.version,
            build_number: value.build_number,
            manifest_digest_hex: value.manifest_digest_hex,
            image_digest_hex: value.image_digest_hex,
            bindings_digest_hex: value.bindings_digest_hex,
            manifest_json: value.manifest_json,
            image_json: value.image_json,
            bindings_json: value.bindings_json,
            updated_at_ms: value.updated_at_ms,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiOsImageUpdateCheck {
    pub status: String,
    pub active_manifest_digest: String,
    pub candidate_version: String,
    pub candidate_build_number: u64,
    pub candidate_release_notes: String,
    pub candidate_manifest_digest: String,
}

impl From<v1::CheckOsImageUpdateResponse> for FfiOsImageUpdateCheck {
    fn from(value: v1::CheckOsImageUpdateResponse) -> Self {
        Self {
            status: value.status,
            active_manifest_digest: value.active_manifest_digest,
            candidate_version: value.candidate_version,
            candidate_build_number: value.candidate_build_number,
            candidate_release_notes: value.candidate_release_notes,
            candidate_manifest_digest: value.candidate_manifest_digest,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiOsImageApplyResult {
    pub revision: String,
    pub active_manifest_digest: String,
    pub already_active: bool,
    pub version: String,
    pub build_number: u64,
}

impl From<v1::ApplyOsImageUpdateResponse> for FfiOsImageApplyResult {
    fn from(value: v1::ApplyOsImageUpdateResponse) -> Self {
        Self {
            revision: value.revision,
            active_manifest_digest: value.active_manifest_digest,
            already_active: value.already_active,
            version: value.version,
            build_number: value.build_number,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiOsImageChangedEvent {
    pub revision: String,
    pub active_manifest_digest: String,
    pub bindings_digest: String,
}

impl From<v1::OsImageChangedEvent> for FfiOsImageChangedEvent {
    fn from(value: v1::OsImageChangedEvent) -> Self {
        Self {
            revision: value.revision,
            active_manifest_digest: value.active_manifest_digest,
            bindings_digest: value.bindings_digest,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiGetOsImageResult {
    pub unchanged: bool,
    pub snapshot: Option<FfiOsImageSnapshot>,
}

/// One still of a window, for switcher/recents cards.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiSurfaceSnapshot {
    pub success: bool,
    pub width: u32,
    pub height: u32,
    /// Raw RGBA8, row-major, top-down; empty when `success` is false.
    pub rgba: Vec<u8>,
    pub error: String,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiConfigureSurfaceResponse {
    pub success: bool,
    pub applied_viewport: Option<FfiMobileViewport>,
    pub geometry_revision: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiPackageAppResult {
    pub package_name: String,
    pub app_ids: Vec<String>,
    pub status: FfiPackageAppStatus,
}

/// One declared OS app and what the host did about it.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiAppProvisionResult {
    pub app_id: String,
    pub package_name: String,
    /// `already_installed`, `installed`, `unavailable` or `failed`.
    pub status: String,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiEnsureAppsResponse {
    pub success: bool,
    pub message: String,
    pub results: Vec<FfiAppProvisionResult>,
    pub manager_name: String,
    /// How many apps this call installed, for a one-line UI summary.
    pub installed: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiInstallPackagesResponse {
    pub success: bool,
    pub message: String,
    pub installed_packages: Vec<String>,
    pub failed_packages: Vec<String>,
    pub app_results: Vec<FfiPackageAppResult>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiLinuxApp {
    pub app_id: String,
    pub name: String,
    pub generic_name: String,
    pub comment: String,
    pub icon: String,
    pub exec: String,
    pub categories: Vec<String>,
    pub is_terminal: bool,
    pub icon_png: Vec<u8>,
    pub platform: String,
    pub app_kind: String,
    pub origin: FfiAppOrigin,
    pub visibility: FfiAppVisibility,
    pub launch_mode: FfiAppLaunchMode,
    pub native_screen_id: String,
    pub adapter_profile: String,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiLaunchResult {
    pub surface_id: String,
    pub process_id: String,
    pub state: String,
    pub launch_mode: FfiAppLaunchMode,
    pub native_screen_id: String,
    pub adapter_profile: String,
    pub launch_id: String,
    pub applied_viewport: Option<FfiMobileViewport>,
    pub geometry_revision: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiRemoteSurface {
    pub surface_id: String,
    pub app_id: String,
    pub title: String,
    pub width: u32,
    pub height: u32,
    pub backend: String,
    pub state: String,
    pub launch_id: String,
    pub geometry_revision: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiSurfaceInput {
    pub surface_id: String,
    pub event_type: String,
    pub x: i32,
    pub y: i32,
    pub button: u32,
    pub key: String,
    pub delta_x: i32,
    pub delta_y: i32,
    pub text: String,
    pub pointer_id: u32,
    #[uniffi(default = 0)]
    pub geometry_revision: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum FfiFsScope {
    Session,
    Managed,
    Host,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiFileEntry {
    pub name: String,
    pub path: String,
    pub file_type: String,
    pub size: u64,
    pub modified_at: i64,
    pub permissions: u32,
    pub is_hidden: bool,
    pub revision: String,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiReadFileResult {
    pub content: Vec<u8>,
    pub total_size: u64,
    pub eof: bool,
    pub revision: String,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiWriteFileResult {
    pub bytes_written: u64,
    pub revision: String,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct FfiSystemMetrics {
    pub cpu_usage_percent: f32,
    pub cpu_per_core: Vec<f32>,
    pub memory_total_bytes: u64,
    pub memory_used_bytes: u64,
    pub memory_available_bytes: u64,
    pub disk_total_bytes: u64,
    pub disk_used_bytes: u64,
    pub uptime_seconds: u64,
    pub load_1m: f32,
    pub load_5m: f32,
    pub load_15m: f32,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct FfiProcessInfo {
    pub process_id: String,
    pub pid: u32,
    pub name: String,
    pub command: String,
    pub user: String,
    pub cpu_percent: f32,
    pub memory_bytes: u64,
    pub status: String,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiPtyInfo {
    pub pty_id: String,
    pub shell: String,
    pub cols: u32,
    pub rows: u32,
    pub title: String,
    pub active_clients: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum FfiServiceAction {
    Start,
    Stop,
    Restart,
    Enable,
    Disable,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiServiceInfo {
    pub name: String,
    pub description: String,
    pub load_state: String,
    pub active_state: String,
    pub sub_state: String,
    pub enabled: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiServiceListResult {
    pub services: Vec<FfiServiceInfo>,
    pub service_manager_available: bool,
    pub manager_name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiPackageInfo {
    pub name: String,
    pub version: String,
    pub architecture: String,
    pub description: String,
    pub installed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiPackageListResult {
    pub packages: Vec<FfiPackageInfo>,
    pub package_manager_available: bool,
    pub manager_name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiActionResult {
    pub success: bool,
    pub message: String,
    pub details_json: String,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiCoreStatus {
    pub userspace_initialized: bool,
    pub managed_root: String,
    pub managed_packages_count: u32,
    pub managed_services_count: u32,
    pub audit_events_count: u32,
    pub config_applied_version: String,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiIssuedToken {
    pub token: String,
    pub token_id: String,
    pub expires_at_unix: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiNotificationInfo {
    pub id: String,
    pub app_name: String,
    pub summary: String,
    pub body: String,
    pub urgency: String,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiMediaPlayerInfo {
    pub player_id: String,
    pub player_name: String,
    pub status: String,
    pub title: String,
    pub artist: String,
    pub album: String,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum FfiClientEvent {
    SurfaceFrame {
        surface_id: String,
        sequence: u64,
        width: u32,
        height: u32,
        codec: String,
        data: Vec<u8>,
        x: i32,
        y: i32,
        timestamp_us: u64,
        is_full_frame: bool,
        is_keyframe: bool,
        fps_hint: u32,
        geometry_revision: u64,
    },
    SurfaceLifecycle {
        surface_id: String,
        state: String,
        title: String,
        x: i32,
        y: i32,
        width: u32,
        height: u32,
        parent_id: String,
        is_transient: bool,
        app_id: String,
        launch_id: String,
        geometry_revision: u64,
    },
    OsImageChanged {
        event: FfiOsImageChangedEvent,
    },
    TerminalOutput {
        pty_id: String,
        data: Vec<u8>,
    },
    Notification {
        id: String,
        app_name: String,
        summary: String,
        body: String,
    },
    MediaState {
        player_id: String,
        player_name: String,
        status: String,
        title: String,
        artist: String,
        album: String,
    },
    KeyframeRequested {
        surface_id: String,
    },
    Disconnected {
        reason: String,
    },
}

#[uniffi::export(callback_interface)]
pub trait KairoEventListener: Send + Sync {
    fn on_event(&self, event: FfiClientEvent);
}
