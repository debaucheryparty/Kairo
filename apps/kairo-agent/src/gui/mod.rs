use std::sync::Arc;

use tokio::sync::broadcast::error::RecvError;

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use thiserror::Error;
use tokio::sync::broadcast;

use crate::config::GuiBackendPreference;

pub mod encoder;
pub mod wayland;
pub mod x11;

use wayland::WaylandBackend;
use x11::X11Backend;

#[derive(Debug, Error)]
pub enum GuiError {
    #[error("X11 connection error: {0}")]
    ConnectionError(String),

    #[error("X11 protocol error: {0}")]
    ProtocolError(String),

    #[error("spawn error: {0}")]
    SpawnError(String),

    #[error("surface not found: {0}")]
    SurfaceNotFound(String),

    #[error("backend error: {0}")]
    BackendError(String),

    #[error("{0} capability unavailable: {1}")]
    CapabilityUnavailable(&'static str, String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StreamCodec {
    RawRgba,
    H264,
}

impl StreamCodec {
    #[must_use]
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::RawRgba => "raw_rgba",
            Self::H264 => "h264",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SurfaceLifecycleState {
    Created,
    Configured,
    Focused,
    Unfocused,
    Destroyed,
    Transient,
}

impl SurfaceLifecycleState {
    #[must_use]
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Created => "created",
            Self::Configured => "configured",
            Self::Focused => "focused",
            Self::Unfocused => "unfocused",
            Self::Destroyed => "destroyed",
            Self::Transient => "transient",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RemoteSurface {
    pub surface_id: String,
    pub app_id: String,
    pub title: String,
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub state: SurfaceLifecycleState,
    pub is_transient: bool,
    pub parent_surface_id: Option<String>,
    #[serde(default)]
    pub pid: Option<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProcessPolicy {
    SingleInstance,
    MultiInstance,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ApplicationDefinition {
    pub app_id: String,
    pub executable: String,
    pub arguments: Vec<String>,
    pub environment: std::collections::HashMap<String, String>,
    pub working_directory: String,
    pub display: String,
    pub policy: ProcessPolicy,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ApplicationProcess {
    pub pid: u32,
    pub app_id: String,
    pub state: String,
    pub start_time: u64,
    pub exit_code: Option<i32>,
    pub surface_ids: Vec<String>,
    #[serde(default)]
    pub owner_id: Option<String>,
}

#[derive(Debug, Clone)]
pub struct SurfaceLifecycleNotification {
    pub surface: RemoteSurface,
    pub state: SurfaceLifecycleState,
}

/// One captured still of a window, already downscaled on the host.
///
/// The client uses this for switcher/recents cards: live frames only exist for
/// the focused surface, so every other card needs a one-off image.
#[derive(Debug, Clone)]
pub struct SurfaceSnapshot {
    pub rgba: Vec<u8>,
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Clone)]
pub struct SurfaceDamageFrame {
    pub surface_id: String,
    pub sequence: u64,
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub codec: String,
    pub data: Vec<u8>,
    pub timestamp_us: u64,
    pub is_full_frame: bool,
    pub is_keyframe: bool,
    pub fps_hint: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DisplaySize {
    pub width: u32,
    pub height: u32,
    pub dpi: u32,
}

impl DisplaySize {
    pub(crate) const DESKTOP: Self = Self {
        width: 1280,
        height: 720,
        dpi: 96,
    };
    pub(crate) const MOBILE: Self = Self {
        width: 800,
        height: 1600,
        dpi: 192,
    };
}

#[derive(Debug)]
pub struct SurfaceConfiguration<'a> {
    pub x: i32,
    pub y: i32,
    pub display: DisplaySize,
    pub orientation: &'a str,
}

pub(crate) fn toolkit_scale_env(dpi: u32) -> [(&'static str, String); 4] {
    let scale = (f64::from(dpi) / 96.0).clamp(1.0, 3.0);
    let gtk_scale = scale.round();
    [
        ("GDK_SCALE", format!("{gtk_scale:.0}")),
        ("GDK_DPI_SCALE", format!("{:.4}", scale / gtk_scale)),
        ("QT_SCALE_FACTOR", format!("{scale:.2}")),
        ("QT_FONT_DPI", "96".into()),
    ]
}

/// The version is captured on the backend worker alongside its frame or event.
/// Legacy subscribers still receive the original public backend types.
pub enum SurfaceSubscription<T> {
    Versioned(broadcast::Receiver<(T, u64)>),
    Legacy(broadcast::Receiver<T>),
}

impl<T: Clone> SurfaceSubscription<T> {
    pub(crate) async fn recv(&mut self) -> Result<(T, u64), RecvError> {
        match self {
            Self::Versioned(receiver) => receiver.recv().await,
            Self::Legacy(receiver) => receiver.recv().await.map(|event| (event, 1)),
        }
    }
}

#[derive(Clone)]
pub(crate) struct SurfaceEvents<T> {
    legacy: broadcast::Sender<T>,
    versioned: broadcast::Sender<(T, u64)>,
}

impl<T: Clone> SurfaceEvents<T> {
    pub(crate) fn new(capacity: usize) -> Self {
        Self {
            legacy: broadcast::channel(capacity).0,
            versioned: broadcast::channel(capacity).0,
        }
    }

    pub(crate) fn send(&self, event: T, revision: u64) {
        if self.legacy.receiver_count() > 0 {
            if self.versioned.receiver_count() == 0 {
                let _ = self.legacy.send(event);
                return;
            }
            let _ = self.legacy.send(event.clone());
        }
        let _ = self.versioned.send((event, revision));
    }

    pub(crate) fn subscribe(&self) -> broadcast::Receiver<T> {
        self.legacy.subscribe()
    }

    pub(crate) fn subscribe_versioned(&self) -> SurfaceSubscription<T> {
        SurfaceSubscription::Versioned(self.versioned.subscribe())
    }
}

#[derive(Debug, Clone)]
pub enum GuiInputEvent {
    MouseMove {
        x: i32,
        y: i32,
    },
    MouseDown {
        button: u32,
        x: i32,
        y: i32,
    },
    MouseUp {
        button: u32,
        x: i32,
        y: i32,
    },
    KeyDown {
        key: String,
        code: String,
    },
    KeyUp {
        key: String,
        code: String,
    },
    Wheel {
        delta_x: i32,
        delta_y: i32,
    },
    TextInput {
        text: String,
    },
    Touch {
        pointer_id: u32,
        action: String,
        x: i32,
        y: i32,
    },
}

#[async_trait]
pub trait RemoteGuiBackend: Send + Sync {
    /// Human-readable backend identifier surfaced in `RemoteSurface.backend`
    fn backend_name(&self) -> &'static str {
        "x11-composite-damage"
    }

    /// Launch or connect the GUI backend display server
    async fn start(&self) -> Result<(), GuiError>;

    /// Prepare private display geometry before spawning an application.
    async fn prepare_display(&self, _display: DisplaySize) -> Result<(), GuiError> {
        self.start().await
    }

    /// Spawn a GUI application under this backend
    async fn spawn_app(
        &self,
        app_id: &str,
        exec: &str,
        args: &[String],
        working_directory: &str,
    ) -> Result<u32, GuiError>;

    /// Spawn a GUI application associated with an optional authenticated session owner.
    /// Backends that support single-instance reuse MUST NOT reuse an existing
    /// instance belonging to a different owner.
    async fn spawn_app_owned(
        &self,
        app_id: &str,
        exec: &str,
        args: &[String],
        working_directory: &str,
        _owner_id: Option<&str>,
    ) -> Result<u32, GuiError> {
        self.spawn_app(app_id, exec, args, working_directory).await
    }

    /// Request the window manager / X11 server to configure surface dimensions/position
    async fn configure_surface(
        &self,
        surface_id: &str,
        x: i32,
        y: i32,
        width: u32,
        height: u32,
    ) -> Result<(), GuiError>;

    /// Configure surface geometry along with mobile display DPI & orientation hints
    async fn configure_surface_display(
        &self,
        surface_id: &str,
        x: i32,
        y: i32,
        width: u32,
        height: u32,
        _scale_dpi: u32,
        _orientation: &str,
    ) -> Result<(), GuiError> {
        self.configure_surface(surface_id, x, y, width, height)
            .await
    }

    async fn configure_geometry(
        &self,
        surface_id: &str,
        config: SurfaceConfiguration<'_>,
    ) -> Result<u64, GuiError> {
        self.configure_surface_display(
            surface_id,
            config.x,
            config.y,
            config.display.width,
            config.display.height,
            config.display.dpi,
            config.orientation,
        )
        .await?;
        Ok(self.surface_geometry_revision(surface_id).await)
    }

    async fn surface_geometry_revision(&self, _surface_id: &str) -> u64 {
        1
    }

    /// Update negotiated video codec (`raw_rgba` or `h264`)
    async fn set_stream_codec(&self, _codec: StreamCodec) -> Result<(), GuiError> {
        Ok(())
    }

    /// Update global display DPI & orientation hints
    async fn set_dpi_scale(&self, _dpi: u32, _orientation: &str) -> Result<(), GuiError> {
        Ok(())
    }

    /// Request focus for a remote surface
    async fn focus_surface(&self, surface_id: &str) -> Result<(), GuiError>;

    /// Forward mouse / keyboard / touch / IME input to the surface
    async fn send_input(&self, surface_id: &str, event: GuiInputEvent) -> Result<(), GuiError>;

    async fn send_input_at(
        &self,
        surface_id: &str,
        event: GuiInputEvent,
        revision: u64,
    ) -> Result<(), GuiError> {
        if revision == 0 || revision == self.surface_geometry_revision(surface_id).await {
            self.send_input(surface_id, event).await?;
        }
        Ok(())
    }

    /// Close / destroy a remote surface
    async fn close_surface(&self, surface_id: &str) -> Result<bool, GuiError>;

    /// List all currently known remote surfaces
    async fn list_surfaces(&self) -> Vec<RemoteSurface>;

    /// List all currently tracked application processes
    async fn list_processes(&self) -> Vec<ApplicationProcess>;

    /// Refresh and resend full frames for a specific surface or all surfaces
    async fn refresh_surface(&self, surface_id: Option<&str>) -> Result<(), GuiError>;

    /// Request immediate IDR keyframe recovery for a specific surface or all surfaces
    async fn request_keyframe(&self, surface_id: Option<&str>) -> Result<(), GuiError> {
        self.refresh_surface(surface_id).await
    }

    /// Capture a single still of `surface_id`, with the longest edge at most
    /// `max_dimension` pixels (`0` means native size).
    ///
    /// Backends that cannot read back a window say so; returning a blank image
    /// would make the client claim a preview it does not have.
    async fn snapshot_surface(
        &self,
        _surface_id: &str,
        _max_dimension: u32,
    ) -> Result<SurfaceSnapshot, GuiError> {
        Err(GuiError::CapabilityUnavailable(
            "surface snapshot",
            "this GUI backend cannot read back window pixels".to_string(),
        ))
    }

    /// Subscribe to damage frame updates
    fn subscribe_frames(&self) -> broadcast::Receiver<SurfaceDamageFrame>;

    /// Subscribe to surface lifecycle events
    fn subscribe_lifecycle(&self) -> broadcast::Receiver<SurfaceLifecycleNotification>;

    fn subscribe_versioned_frames(&self) -> SurfaceSubscription<SurfaceDamageFrame> {
        SurfaceSubscription::Legacy(self.subscribe_frames())
    }

    fn subscribe_versioned_lifecycle(&self) -> SurfaceSubscription<SurfaceLifecycleNotification> {
        SurfaceSubscription::Legacy(self.subscribe_lifecycle())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SelectedBackendKind {
    X11,
    Wayland,
}

#[must_use]
pub fn resolve_backend_kind(
    pref: GuiBackendPreference,
    has_xvfb: bool,
    wayland_available: bool,
) -> SelectedBackendKind {
    match pref {
        GuiBackendPreference::X11 => SelectedBackendKind::X11,
        GuiBackendPreference::Wayland => SelectedBackendKind::Wayland,
        GuiBackendPreference::Auto => {
            if has_xvfb {
                SelectedBackendKind::X11
            } else if wayland_available {
                SelectedBackendKind::Wayland
            } else {
                SelectedBackendKind::X11
            }
        }
    }
}

fn path_has_binary(bin: &str) -> bool {
    let Some(path_var) = std::env::var_os("PATH") else {
        return false;
    };
    std::env::split_paths(&path_var).any(|dir| {
        dir.join(bin).metadata().is_ok_and(|metadata| {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                metadata.is_file() && metadata.permissions().mode() & 0o111 != 0
            }
            #[cfg(not(unix))]
            metadata.is_file()
        })
    })
}

#[must_use]
pub fn select_gui_backend(pref: GuiBackendPreference) -> Arc<dyn RemoteGuiBackend> {
    let has_xvfb = path_has_binary("Xvfb");
    let has_wayland = !has_xvfb && wayland::check_dependencies().is_ok();
    match resolve_backend_kind(pref, has_xvfb, has_wayland) {
        SelectedBackendKind::X11 => Arc::new(X11Backend::new(None)),
        SelectedBackendKind::Wayland => Arc::new(WaylandBackend::new(None)),
    }
}

async fn wait_for_app(
    child: &mut tokio::process::Child,
    pid: u32,
    scope: Option<&str>,
    mut shutdown: tokio::sync::watch::Receiver<()>,
) -> std::io::Result<std::process::ExitStatus> {
    tokio::select! {
        status = child.wait() => {
            kairo_core::cleanup_scoped_descendants(pid, scope);
            status
        }
        _ = shutdown.changed() => {
            kairo_core::signal_kill_scoped(child.id(), scope);
            let _ = child.start_kill();
            child.wait().await
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn auto_prefers_x11_when_xvfb_available_and_falls_back_to_wayland() {
        assert_eq!(
            resolve_backend_kind(GuiBackendPreference::Auto, true, true),
            SelectedBackendKind::X11
        );
        assert_eq!(
            resolve_backend_kind(GuiBackendPreference::Auto, false, true),
            SelectedBackendKind::Wayland
        );
        assert_eq!(
            resolve_backend_kind(GuiBackendPreference::Auto, false, false),
            SelectedBackendKind::X11
        );
        assert_eq!(
            resolve_backend_kind(GuiBackendPreference::Wayland, true, false),
            SelectedBackendKind::Wayland
        );
        assert_eq!(
            resolve_backend_kind(GuiBackendPreference::X11, false, true),
            SelectedBackendKind::X11
        );
    }
}
