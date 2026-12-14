#![allow(
    clippy::collapsible_if,
    clippy::manual_contains,
    clippy::bind_instead_of_map,
    clippy::too_many_arguments
)]

mod app_adapter;
mod app_catalog;
pub mod app_manager;
pub mod auth;
pub mod config;
mod fs_watch;
pub mod gpu;
pub mod gui;
pub mod logging;
pub mod media;
pub mod metrics;
pub mod notification;
pub mod process;
mod provisioning;
pub mod pty;
pub mod server;
pub mod session;
pub mod system;

pub use app_manager::{AppError, AppManager};
pub use auth::{ActorPrincipal, TokenManager};
pub use config::{AgentConfig, GuiBackendPreference};
pub use gpu::{GpuError, GpuManager};
pub use gui::wayland::WaylandBackend;
pub use gui::x11::X11Backend;
pub use gui::{
    GuiError, GuiInputEvent, RemoteGuiBackend, RemoteSurface, StreamCodec, SurfaceDamageFrame,
    SurfaceLifecycleState, select_gui_backend,
};
pub use media::{MediaError, MediaManager};
pub use metrics::MetricsCollector;
pub use notification::NotificationManager;
pub use process::{ProcessError, ProcessManager};
pub use pty::{PtyError, PtyManager};
pub use server::Server;
pub use session::{Session, SessionError, SessionState};
pub use system::{SystemError, SystemManager};
