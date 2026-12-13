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
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiLaunchResult {
    pub surface_id: String,
    pub process_id: String,
    pub state: String,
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
