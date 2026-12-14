use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use bytes::Bytes;
use kairo_protocol::v1::{
    LaunchAppRequest, LaunchAppResponse, LinuxApp, RemoteSurface, SurfaceFrame, SurfaceInputEvent,
};
use kairo_protocol::{KairoMessage, MessageKind, Opcode};
use prost::Message as ProstMessage;
use thiserror::Error;
use tokio::sync::{Mutex, Notify, RwLock, broadcast, mpsc};
use tokio::task::AbortHandle;
use tokio_tungstenite::tungstenite::Message as WsMessage;
use tracing::{debug, info, warn};

use crate::auth::ActorPrincipal;
use crate::gui::encoder::{QueuedFrame, SurfaceFrameQueue};
use crate::gui::{
    GuiError, GuiInputEvent, RemoteGuiBackend, StreamCodec, SurfaceLifecycleNotification,
    SurfaceLifecycleState, x11::X11Backend,
};

const MAX_ICON_BYTES: usize = 128 * 1024;
const PNG_MAGIC: &[u8; 8] = b"\x89PNG\r\n\x1a\n";

#[derive(Debug, Error)]
pub enum AppError {
    #[error("failed to spawn application process: {0}")]
    SpawnFailed(String),

    #[error("application not found: {0}")]
    NotFound(String),

    #[error("surface not found: {0}")]
    SurfaceNotFound(String),

    #[error("permission denied: {0}")]
    PermissionDenied(String),
}

impl From<GuiError> for AppError {
    fn from(err: GuiError) -> Self {
        match err {
            GuiError::SurfaceNotFound(s) => Self::SurfaceNotFound(s),
            other => Self::SpawnFailed(other.to_string()),
        }
    }
}

#[derive(Default)]
struct SessionStreams {
    active_surface: Option<String>,
    snapshots_sent: HashMap<String, bool>,
    awaiting_keyframe: bool,
}

impl SessionStreams {
    fn add_surface(&mut self, surface_id: &str) {
        if self.snapshots_sent.is_empty() {
            self.active_surface = Some(surface_id.to_owned());
            self.awaiting_keyframe = true;
        }
        self.snapshots_sent
            .entry(surface_id.to_owned())
            .or_default();
    }

    fn focus(&mut self, surface_id: &str) -> bool {
        self.snapshots_sent
            .entry(surface_id.to_owned())
            .or_default();
        if self.active_surface.as_deref() == Some(surface_id) {
            return false;
        }
        self.active_surface = Some(surface_id.to_owned());
        self.awaiting_keyframe = true;
        true
    }

    fn unfocus(&mut self, surface_id: &str) {
        if self.active_surface.as_deref() == Some(surface_id) {
            self.active_surface = None;
        }
    }

    fn needs_frames(&self, surface_id: &str) -> bool {
        self.active_surface.as_deref() == Some(surface_id)
            || self.snapshots_sent.get(surface_id) != Some(&true)
    }

    fn forward(&mut self, surface_id: &str, is_snapshot: bool) -> bool {
        if !self.snapshots_sent.contains_key(surface_id) {
            self.add_surface(surface_id);
        }
        let Some(snapshot_sent) = self.snapshots_sent.get_mut(surface_id) else {
            return false;
        };
        let is_active = self.active_surface.as_deref() == Some(surface_id);
        if !is_active && *snapshot_sent {
            return false;
        }
        if (!is_active || self.awaiting_keyframe) && !is_snapshot {
            return false;
        }
        if is_snapshot {
            *snapshot_sent = true;
            if is_active {
                self.awaiting_keyframe = false;
            }
        }
        true
    }
}

#[derive(Clone)]
pub struct AppManager {
    gui_backend: Arc<dyn RemoteGuiBackend>,
    surface_owners: Arc<RwLock<HashMap<String, String>>>,
    session_streams: Arc<Mutex<HashMap<String, SessionStreams>>>,
    enriched_lifecycle_tx: broadcast::Sender<(SurfaceLifecycleNotification, Option<String>)>,
    tracker_started: Arc<AtomicBool>,
}

impl Default for AppManager {
    fn default() -> Self {
        Self::new()
    }
}

impl AppManager {
    #[must_use]
    pub fn new() -> Self {
        Self::with_backend(Arc::new(X11Backend::new(None)))
    }

    #[must_use]
    pub fn from_preference(pref: crate::config::GuiBackendPreference) -> Self {
        Self::with_backend(crate::gui::select_gui_backend(pref))
    }

    #[must_use]
    pub fn with_backend(gui_backend: Arc<dyn RemoteGuiBackend>) -> Self {
        let (enriched_lifecycle_tx, _) = broadcast::channel(256);
        let mgr = Self {
            gui_backend,
            surface_owners: Arc::new(RwLock::new(HashMap::new())),
            session_streams: Arc::new(Mutex::new(HashMap::new())),
            enriched_lifecycle_tx,
            tracker_started: Arc::new(AtomicBool::new(false)),
        };
        mgr.ensure_lifecycle_tracker();
        mgr
    }

    fn ensure_lifecycle_tracker(&self) {
        if tokio::runtime::Handle::try_current().is_err() {
            return;
        }
        if self
            .tracker_started
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return;
        }

        let mut lifecycle_rx = self.gui_backend.subscribe_lifecycle();
        let backend = Arc::downgrade(&self.gui_backend);
        let surface_owners = Arc::clone(&self.surface_owners);
        let session_streams = Arc::clone(&self.session_streams);
        let enriched_tx = self.enriched_lifecycle_tx.clone();
        let tracker_started = Arc::clone(&self.tracker_started);

        tokio::spawn(async move {
            loop {
                match lifecycle_rx.recv().await {
                    Ok(notif) => {
                        let Some(backend) = backend.upgrade() else {
                            break;
                        };
                        let owner = resolve_owner_for_surface_parts(
                            &backend,
                            &surface_owners,
                            &notif.surface.surface_id,
                            notif.surface.pid,
                            notif.surface.parent_surface_id.as_deref(),
                        )
                        .await;

                        if notif.state == SurfaceLifecycleState::Destroyed {
                            surface_owners
                                .write()
                                .await
                                .remove(&notif.surface.surface_id);
                        } else if let Some(ref resolved_owner) = owner {
                            surface_owners
                                .write()
                                .await
                                .insert(notif.surface.surface_id.clone(), resolved_owner.clone());
                        }

                        if let Some(owner) = &owner {
                            let surface_id = &notif.surface.surface_id;
                            let request_keyframe = {
                                let mut sessions = session_streams.lock().await;
                                let streams = sessions.entry(owner.clone()).or_default();
                                match notif.state {
                                    SurfaceLifecycleState::Focused => streams.focus(surface_id),
                                    SurfaceLifecycleState::Unfocused => {
                                        streams.unfocus(surface_id);
                                        false
                                    }
                                    SurfaceLifecycleState::Destroyed => {
                                        streams.unfocus(surface_id);
                                        streams.snapshots_sent.remove(surface_id);
                                        if streams.snapshots_sent.is_empty() {
                                            sessions.remove(owner);
                                        }
                                        false
                                    }
                                    _ => {
                                        streams.add_surface(surface_id);
                                        false
                                    }
                                }
                            };
                            if request_keyframe
                                && let Err(error) = backend.request_keyframe(Some(surface_id)).await
                            {
                                debug!(%surface_id, %error, "focus keyframe request failed");
                            }
                        }

                        let _ = enriched_tx.send((notif, owner));
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(dropped)) => {
                        warn!(dropped, "app manager lifecycle tracker lagged");
                        continue;
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => {
                        tracker_started.store(false, Ordering::Release);
                        break;
                    }
                }
            }
        });
    }

    pub async fn resolve_surface_owner(&self, surface_id: &str) -> Option<String> {
        if let Some(owner) = self.surface_owners.read().await.get(surface_id).cloned() {
            return Some(owner);
        }

        let surfaces = self.gui_backend.list_surfaces().await;
        if let Some(surface) = surfaces.into_iter().find(|s| s.surface_id == surface_id) {
            let owner = resolve_owner_for_surface_parts(
                &self.gui_backend,
                &self.surface_owners,
                &surface.surface_id,
                surface.pid,
                surface.parent_surface_id.as_deref(),
            )
            .await;
            if let Some(ref resolved) = owner {
                self.surface_owners
                    .write()
                    .await
                    .insert(surface_id.to_string(), resolved.clone());
            }
            return owner;
        }

        None
    }

    pub async fn authorize_surface(
        &self,
        principal: &ActorPrincipal,
        surface_id: &str,
    ) -> Result<(), AppError> {
        if let Some(owner) = self.resolve_surface_owner(surface_id).await {
            if principal.can_access(&owner) {
                return Ok(());
            }
            return Err(AppError::PermissionDenied(format!(
                "surface '{surface_id}' is owned by another session"
            )));
        }

        let exists = self
            .gui_backend
            .list_surfaces()
            .await
            .into_iter()
            .any(|s| s.surface_id == surface_id);
        if exists {
            return Err(AppError::PermissionDenied(format!(
                "surface '{surface_id}' has no owner in this session"
            )));
        }

        Err(AppError::SurfaceNotFound(surface_id.to_string()))
    }

    async fn owned_surface_ids(&self, principal: &ActorPrincipal) -> Vec<String> {
        let mut owned = Vec::new();
        let surfaces = self.gui_backend.list_surfaces().await;
        for s in surfaces {
            let owner = resolve_owner_for_surface_parts(
                &self.gui_backend,
                &self.surface_owners,
                &s.surface_id,
                s.pid,
                s.parent_surface_id.as_deref(),
            )
            .await;
            if owner.as_deref().is_some_and(|o| principal.can_access(o)) {
                owned.push(s.surface_id);
            }
        }
        owned
    }

    pub async fn list_applications(&self) -> Vec<LinuxApp> {
        if cfg!(target_os = "windows") {
            return Self::list_windows_applications().await;
        }
        if cfg!(target_os = "macos") {
            return Self::list_macos_applications().await;
        }
        let mut apps = Vec::new();
        let mut seen = HashSet::new();
        let mut app_dirs = vec![
            PathBuf::from("/usr/share/applications"),
            PathBuf::from("/usr/local/share/applications"),
            PathBuf::from("/var/lib/flatpak/exports/share/applications"),
            PathBuf::from("/var/lib/snapd/desktop/applications"),
        ];

        if let Ok(home) = std::env::var("HOME") {
            app_dirs.insert(0, PathBuf::from(home).join(".local/share/applications"));
        }

        for dir in &app_dirs {
            if let Ok(mut entries) = tokio::fs::read_dir(dir).await {
                while let Ok(Some(entry)) = entries.next_entry().await {
                    let path = entry.path();
                    if path.extension().is_none_or(|ext| ext != "desktop") {
                        continue;
                    }
                    // User entries (including Hidden tombstones) override system entries.
                    if !seen.insert(entry.file_name()) {
                        continue;
                    }
                    if let Some(app) = Self::parse_desktop_file(&path).await {
                        if !apps.iter().any(|existing: &LinuxApp| {
                            existing.app_id == app.app_id || existing.exec == app.exec
                        }) {
                            apps.push(app);
                        }
                    }
                }
            }
        }

        apps.sort_by(|a, b| a.name.cmp(&b.name));
        apps
    }

    async fn read_bounded_png(path: &Path) -> Vec<u8> {
        let Ok(meta) = tokio::fs::metadata(path).await else {
            return Vec::new();
        };
        if !meta.is_file() || meta.len() == 0 || meta.len() > MAX_ICON_BYTES as u64 {
            return Vec::new();
        }
        let Ok(bytes) = tokio::fs::read(path).await else {
            return Vec::new();
        };
        if bytes.starts_with(PNG_MAGIC) {
            bytes
        } else {
            Vec::new()
        }
    }

    async fn resolve_icon_png(icon_name: &str) -> Vec<u8> {
        let trimmed = icon_name.trim();
        if trimmed.is_empty() {
            return Vec::new();
        }

        let direct = Path::new(trimmed);
        if direct.is_absolute() {
            return Self::read_bounded_png(direct).await;
        }

        let stem = trimmed.strip_suffix(".png").unwrap_or(trimmed);
        let mut bases = vec![
            PathBuf::from("/usr/share/icons/hicolor"),
            PathBuf::from("/usr/share/icons/Adwaita"),
            PathBuf::from("/usr/local/share/icons/hicolor"),
            PathBuf::from("/var/lib/flatpak/exports/share/icons/hicolor"),
        ];
        if let Ok(home) = std::env::var("HOME") {
            bases.push(PathBuf::from(home).join(".local/share/icons/hicolor"));
        }

        for size in ["64x64", "48x48", "128x128", "32x32", "256x256"] {
            for base in &bases {
                let candidate = base.join(size).join("apps").join(format!("{stem}.png"));
                let bytes = Self::read_bounded_png(&candidate).await;
                if !bytes.is_empty() {
                    return bytes;
                }
            }
        }

        for pixmap_dir in ["/usr/share/pixmaps", "/usr/local/share/pixmaps"] {
            let candidate = Path::new(pixmap_dir).join(format!("{stem}.png"));
            let bytes = Self::read_bounded_png(&candidate).await;
            if !bytes.is_empty() {
                return bytes;
            }
        }

        Vec::new()
    }

    async fn parse_desktop_file(path: &Path) -> Option<LinuxApp> {
        let content = tokio::fs::read_to_string(path).await.ok()?;
        let desktop = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
        let mut app = parse_desktop_entry(&content, path, &desktop, executable_exists)?;
        app.icon_png = Self::resolve_icon_png(&app.icon).await;
        Some(app)
    }

    async fn list_windows_applications() -> Vec<LinuxApp> {
        // WScript resolves .lnk targets without executing shortcuts. JSON preserves
        // spaces, quotes, and non-ASCII paths, unlike delimiter-based listings.
        const SCRIPT: &str = r#"$ErrorActionPreference='Stop'; [Console]::OutputEncoding=[System.Text.UTF8Encoding]::new(); $w=New-Object -ComObject WScript.Shell; $roots=@([Environment]::GetFolderPath('CommonPrograms'),[Environment]::GetFolderPath('Programs')); $apps=@(foreach($root in $roots) { if(Test-Path -LiteralPath $root) { Get-ChildItem -LiteralPath $root -Filter *.lnk -Recurse | ForEach-Object { $s=$w.CreateShortcut($_.FullName); if($s.TargetPath -and (Test-Path -LiteralPath $s.TargetPath -PathType Leaf)) { [pscustomobject]@{id=$_.FullName;name=$_.BaseName;target=$s.TargetPath;arguments=$s.Arguments} } } } }); ConvertTo-Json -InputObject $apps -Compress"#;
        let output = tokio::time::timeout(
            Duration::from_secs(5),
            tokio::process::Command::new("powershell.exe")
                .args(["-NoProfile", "-NonInteractive", "-Command", SCRIPT])
                .kill_on_drop(true)
                .output(),
        )
        .await;
        match output {
            Ok(Ok(output)) if output.status.success() => {
                parse_windows_apps(&String::from_utf8_lossy(&output.stdout))
            }
            _ => Vec::new(),
        }
    }

    async fn list_macos_applications() -> Vec<LinuxApp> {
        let mut roots = vec![
            PathBuf::from("/Applications"),
            PathBuf::from("/System/Applications"),
        ];
        if let Ok(home) = std::env::var("HOME") {
            roots.push(PathBuf::from(home).join("Applications"));
        }
        let mut apps = Vec::new();
        while let Some(root) = roots.pop() {
            let Ok(mut entries) = tokio::fs::read_dir(root).await else {
                continue;
            };
            while let Ok(Some(entry)) = entries.next_entry().await {
                let path = entry.path();
                if !entry.file_type().await.is_ok_and(|kind| kind.is_dir()) {
                    continue;
                }
                if path.extension().is_some_and(|ext| ext == "app") {
                    if !path.join("Contents/Info.plist").is_file()
                        || !path.join("Contents/MacOS").is_dir()
                    {
                        continue;
                    }
                    let name = path
                        .file_stem()
                        .and_then(|name| name.to_str())
                        .unwrap_or_default()
                        .to_string();
                    apps.push(LinuxApp {
                        app_id: path.to_string_lossy().into_owned(),
                        name,
                        exec: format!(
                            "/usr/bin/open -a {}",
                            quote_exec_arg(&path.to_string_lossy())
                        ),
                        platform: "macos".into(),
                        app_kind: "gui".into(),
                        ..Default::default()
                    });
                } else {
                    roots.push(path);
                }
            }
        }
        apps.sort_by(|a, b| a.name.cmp(&b.name));
        apps
    }

    pub fn attach_session(
        &self,
        principal: ActorPrincipal,
        high_tx: mpsc::Sender<WsMessage>,
        frame_queue: Arc<Mutex<SurfaceFrameQueue>>,
        frame_notify: Arc<Notify>,
    ) -> Vec<AbortHandle> {
        self.ensure_lifecycle_tracker();

        let mut frame_rx = self.gui_backend.subscribe_frames();
        let queue_store = frame_queue;
        let notify = frame_notify;
        let recovery_backend = Arc::clone(&self.gui_backend);
        let frame_app = self.clone();
        let frame_principal = principal.clone();
        let frame_task = tokio::spawn(async move {
            let mut last_recovery: HashMap<String, Instant> = HashMap::new();
            loop {
                match frame_rx.recv().await {
                    Ok(frame) => {
                        let surface_id = frame.surface_id.clone();
                        let Some(owner) = frame_app
                            .resolve_surface_owner(&surface_id)
                            .await
                            .filter(|owner| frame_principal.can_access(owner))
                        else {
                            continue;
                        };
                        let is_snapshot = if frame.codec == "h264" {
                            frame.is_keyframe
                        } else {
                            frame.is_full_frame
                        };
                        if !frame_app
                            .session_streams
                            .lock()
                            .await
                            .entry(owner)
                            .or_default()
                            .forward(&surface_id, is_snapshot)
                        {
                            continue;
                        }

                        let codec_name = frame.codec.clone();
                        let seq = frame.sequence;
                        let is_keyframe = frame.is_keyframe;
                        let is_full_frame = frame.is_full_frame;
                        let proto_frame = SurfaceFrame {
                            surface_id: frame.surface_id,
                            sequence: frame.sequence,
                            width: frame.width,
                            height: frame.height,
                            codec: frame.codec,
                            data: frame.data,
                            x: frame.x,
                            y: frame.y,
                            timestamp_us: frame.timestamp_us,
                            is_full_frame: frame.is_full_frame,
                            is_keyframe: frame.is_keyframe,
                            fps_hint: frame.fps_hint,
                            geometry_revision: 0,
                        };
                        let mut buf = Vec::new();
                        if proto_frame.encode(&mut buf).is_ok() {
                            let msg = KairoMessage::with_opcode(
                                MessageKind::Event,
                                Opcode::SurfaceFrame,
                                0,
                                Bytes::from(buf),
                            );
                            if let Ok(encoded) = msg.encode() {
                                let should_recover = {
                                    let mut lock = queue_store.lock().await;
                                    lock.push(
                                        surface_id.clone(),
                                        QueuedFrame {
                                            sequence: seq,
                                            codec: codec_name,
                                            is_keyframe,
                                            is_full_frame,
                                            payload: encoded.to_vec(),
                                        },
                                    )
                                };
                                if should_recover {
                                    let allow_now =
                                        last_recovery.get(&surface_id).is_none_or(|t| {
                                            t.elapsed() > std::time::Duration::from_millis(500)
                                        });
                                    if allow_now {
                                        last_recovery.insert(surface_id.clone(), Instant::now());
                                        let _ = recovery_backend
                                            .request_keyframe(Some(&surface_id))
                                            .await;
                                    }
                                }
                                notify.notify_one();
                            }
                        }
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(dropped)) => {
                        debug!(
                            "[AGENT FRAME] backend frame channel lagged, dropped {} frames; triggering IDR recovery",
                            dropped
                        );
                        let owner = frame_principal.resource_owner();
                        if let Some(streams) = frame_app.session_streams.lock().await.get_mut(owner)
                        {
                            streams.awaiting_keyframe = true;
                        }
                        for sid in frame_app.owned_surface_ids(&frame_principal).await {
                            let needs_frames = frame_app
                                .session_streams
                                .lock()
                                .await
                                .get(owner)
                                .is_none_or(|streams| streams.needs_frames(&sid));
                            if needs_frames {
                                let _ = recovery_backend.request_keyframe(Some(&sid)).await;
                            }
                        }
                        continue;
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                }
            }
        });

        let mut lifecycle_rx = self.enriched_lifecycle_tx.subscribe();
        let lc_tx = high_tx;
        let lc_principal = principal.clone();
        let lc_task = tokio::spawn(async move {
            loop {
                match lifecycle_rx.recv().await {
                    Ok((notif, owner_opt)) => {
                        if !owner_opt
                            .as_deref()
                            .is_some_and(|owner| lc_principal.can_access(owner))
                        {
                            continue;
                        }

                        let proto_event = kairo_protocol::v1::SurfaceLifecycleEvent {
                            surface_id: notif.surface.surface_id,
                            state: notif.state.as_str().to_string(),
                            title: notif.surface.title,
                            x: notif.surface.x,
                            y: notif.surface.y,
                            width: notif.surface.width,
                            height: notif.surface.height,
                            parent_id: notif.surface.parent_surface_id.unwrap_or_default(),
                            is_transient: notif.surface.is_transient,
                            app_id: notif.surface.app_id,
                            ..Default::default()
                        };
                        let mut buf = Vec::new();
                        if proto_event.encode(&mut buf).is_ok() {
                            let msg = KairoMessage::with_opcode(
                                MessageKind::Event,
                                Opcode::SurfaceLifecycle,
                                0,
                                Bytes::from(buf),
                            );
                            if let Ok(encoded) = msg.encode() {
                                if lc_tx.send(WsMessage::Binary(encoded)).await.is_err() {
                                    break;
                                }
                            }
                        }
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                }
            }
        });

        let init_app = self.clone();
        let init_principal = principal;
        let init_task = tokio::spawn(async move {
            tokio::time::sleep(tokio::time::Duration::from_millis(50)).await;
            for sid in init_app.owned_surface_ids(&init_principal).await {
                let _ = init_app.gui_backend.request_keyframe(Some(&sid)).await;
            }
        });

        vec![
            frame_task.abort_handle(),
            lc_task.abort_handle(),
            init_task.abort_handle(),
        ]
    }

    pub async fn set_stream_codec(&self, codec: StreamCodec) {
        if let Err(e) = self.gui_backend.set_stream_codec(codec).await {
            debug!(error = %e, "failed to update GUI stream codec");
        }
    }

    pub async fn request_keyframe(
        &self,
        principal: &ActorPrincipal,
        surface_id: &str,
    ) -> Result<(), AppError> {
        let trimmed = surface_id.trim();
        if trimmed.is_empty() {
            for sid in self.owned_surface_ids(principal).await {
                self.request_surface_snapshot(principal, &sid).await;
            }
            return Ok(());
        }

        self.authorize_surface(principal, trimmed).await?;
        self.request_surface_snapshot(principal, trimmed).await;
        Ok(())
    }

    async fn request_surface_snapshot(&self, principal: &ActorPrincipal, surface_id: &str) {
        if let Some(snapshot_sent) = self
            .session_streams
            .lock()
            .await
            .get_mut(principal.resource_owner())
            .and_then(|streams| streams.snapshots_sent.get_mut(surface_id))
        {
            *snapshot_sent = false;
        }
        if let Err(error) = self.gui_backend.request_keyframe(Some(surface_id)).await {
            debug!(%surface_id, %error, "keyframe refresh request failed");
        }
    }

    pub async fn launch_app(
        &self,
        principal: &ActorPrincipal,
        req: LaunchAppRequest,
    ) -> Result<LaunchAppResponse, AppError> {
        self.launch_app_planned(principal, req, None).await
    }

    pub(crate) async fn launch_app_planned(
        &self,
        principal: &ActorPrincipal,
        req: LaunchAppRequest,
        catalog_entry: Option<&LinuxApp>,
    ) -> Result<LaunchAppResponse, AppError> {
        self.ensure_lifecycle_tracker();

        let plan = crate::app_adapter::LaunchPlan::resolve(&req, catalog_entry)?;
        let Some(cmd) = plan.command.as_ref() else {
            return Ok(LaunchAppResponse {
                surface_id: String::new(),
                process_id: String::new(),
                state: "ready".into(),
                launch_mode: plan.mode.into(),
                native_screen_id: plan.native_screen_id,
                adapter_profile: plan.adapter_profile,
                launch_id: String::new(),
                applied_viewport: plan.viewport,
                geometry_revision: 1,
            });
        };

        let t0 = std::time::Instant::now();
        info!(
            "[APP LAUNCH] starting GUI backend for app_id={} mode={:?} viewport={}x{}@{}dpi",
            req.app_id, plan.mode, plan.display.width, plan.display.height, plan.display.dpi
        );
        self.gui_backend
            .start()
            .await
            .map_err(|e| AppError::SpawnFailed(e.to_string()))?;
        let orientation = if plan.display.width <= plan.display.height {
            "portrait"
        } else {
            "landscape"
        };
        let _ = self
            .gui_backend
            .set_dpi_scale(plan.display.dpi, orientation)
            .await;
        info!("[APP LAUNCH] GUI backend ready in {:?}", t0.elapsed());

        let existing_surfaces: HashSet<String> = self
            .gui_backend
            .list_surfaces()
            .await
            .into_iter()
            .map(|s| s.surface_id)
            .collect();
        let t1 = std::time::Instant::now();
        let pid = self
            .gui_backend
            .spawn_app_owned(
                &req.app_id,
                &cmd.program,
                &cmd.arguments,
                &cmd.working_directory,
                Some(principal.resource_owner()),
            )
            .await
            .map_err(|e| AppError::SpawnFailed(e.to_string()))?;

        info!(
            "[APP LAUNCH] app spawned pid={} owner={} in {:?}",
            pid,
            principal.token_id,
            t1.elapsed()
        );

        let mobile_mode = req.mobile_mode != Some(false);
        let applied_viewport = plan.viewport;
        let target_width = plan.display.width;
        let target_height = plan.display.height;
        let target_dpi = plan.display.dpi;
        let native_screen_id = plan.native_screen_id.clone();
        let adapter_profile = plan.adapter_profile.clone();

        // Bound the readiness probe so slow-starting apps still return promptly.
        let probe = async {
            loop {
                let surfaces = self.gui_backend.list_surfaces().await;
                let processes = self.gui_backend.list_processes().await;
                for surface in &surfaces {
                    if existing_surfaces.contains(&surface.surface_id) {
                        continue;
                    }
                    let owned = surface.pid == Some(pid)
                        || processes.iter().any(|process| {
                            process.owner_id.as_deref() == Some(principal.resource_owner())
                                && process.app_id == req.app_id
                                && (surface.pid == Some(process.pid)
                                    || process.surface_ids.contains(&surface.surface_id))
                        });
                    if owned {
                        self.surface_owners.write().await.insert(
                            surface.surface_id.clone(),
                            principal.resource_owner().to_string(),
                        );
                        if mobile_mode {
                            let _ = self
                                .gui_backend
                                .configure_surface_display(
                                    &surface.surface_id,
                                    0,
                                    0,
                                    target_width,
                                    target_height,
                                    target_dpi,
                                    orientation,
                                )
                                .await;
                        }
                        return Ok(LaunchAppResponse {
                            surface_id: surface.surface_id.clone(),
                            process_id: pid.to_string(),
                            state: "ready".into(),
                            launch_mode: kairo_protocol::v1::AppLaunchMode::MobileSurfaceStream
                                .into(),
                            native_screen_id: native_screen_id.clone(),
                            adapter_profile: adapter_profile.clone(),
                            launch_id: surface.surface_id.clone(),
                            applied_viewport,
                            geometry_revision: 1,
                        });
                    }
                }
                if !processes
                    .iter()
                    .any(|process| process.pid == pid && process.state == "running")
                {
                    return Err(AppError::SpawnFailed(format!(
                        "process {pid} exited before creating a surface"
                    )));
                }
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        };
        if let Ok(result) = tokio::time::timeout(Duration::from_millis(400), probe).await {
            return result;
        }

        Ok(LaunchAppResponse {
            surface_id: String::new(),
            process_id: pid.to_string(),
            state: "running".to_string(),
            launch_mode: kairo_protocol::v1::AppLaunchMode::MobileSurfaceStream.into(),
            native_screen_id,
            adapter_profile,
            launch_id: String::new(),
            applied_viewport,
            geometry_revision: 1,
        })
    }

    pub async fn list_processes(
        &self,
        principal: &ActorPrincipal,
    ) -> Vec<crate::gui::ApplicationProcess> {
        self.gui_backend
            .list_processes()
            .await
            .into_iter()
            .filter(|p| {
                p.owner_id
                    .as_deref()
                    .is_some_and(|owner| principal.can_access(owner))
            })
            .collect()
    }

    pub async fn configure_surface(
        &self,
        principal: &ActorPrincipal,
        surface_id: &str,
        x: i32,
        y: i32,
        width: u32,
        height: u32,
    ) -> Result<(), AppError> {
        self.authorize_surface(principal, surface_id).await?;
        self.gui_backend
            .configure_surface(surface_id, x, y, width, height)
            .await
            .map_err(AppError::from)
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn configure_surface_display(
        &self,
        principal: &ActorPrincipal,
        surface_id: &str,
        x: i32,
        y: i32,
        width: u32,
        height: u32,
        scale_dpi: u32,
        orientation: &str,
    ) -> Result<(), AppError> {
        self.authorize_surface(principal, surface_id).await?;
        self.gui_backend
            .configure_surface_display(surface_id, x, y, width, height, scale_dpi, orientation)
            .await
            .map_err(AppError::from)
    }

    pub async fn focus_surface(
        &self,
        principal: &ActorPrincipal,
        surface_id: &str,
    ) -> Result<(), AppError> {
        self.authorize_surface(principal, surface_id).await?;
        self.gui_backend
            .focus_surface(surface_id)
            .await
            .map_err(AppError::from)?;
        let focused = self
            .session_streams
            .lock()
            .await
            .entry(principal.resource_owner().to_owned())
            .or_default()
            .focus(surface_id);
        if focused && let Err(error) = self.gui_backend.request_keyframe(Some(surface_id)).await {
            debug!(%surface_id, %error, "focus keyframe request failed");
        }
        Ok(())
    }

    /// One still of a window the caller owns, for switcher/recents cards.
    pub async fn snapshot_surface(
        &self,
        principal: &ActorPrincipal,
        surface_id: &str,
        max_dimension: u32,
    ) -> Result<crate::gui::SurfaceSnapshot, AppError> {
        self.authorize_surface(principal, surface_id).await?;
        // A preview is a convenience, not a stream: cap the work a client can ask
        // for, so a 4K host window cannot turn one card into a 30 MB response.
        let requested = max_dimension.clamp(16, 1024);
        self.gui_backend
            .snapshot_surface(surface_id, requested)
            .await
            .map_err(AppError::from)
    }

    pub async fn handle_surface_input(
        &self,
        principal: &ActorPrincipal,
        event: SurfaceInputEvent,
    ) -> Result<(), AppError> {
        self.authorize_surface(principal, &event.surface_id).await?;

        let gui_event = match event.event_type.as_str() {
            "mousemove" => GuiInputEvent::MouseMove {
                x: event.x,
                y: event.y,
            },
            "mousedown" => GuiInputEvent::MouseDown {
                button: event.button,
                x: event.x,
                y: event.y,
            },
            "mouseup" => GuiInputEvent::MouseUp {
                button: event.button,
                x: event.x,
                y: event.y,
            },
            "keydown" => GuiInputEvent::KeyDown {
                key: event.key,
                code: String::new(),
            },
            "keyup" => GuiInputEvent::KeyUp {
                key: event.key,
                code: String::new(),
            },
            "wheel" => GuiInputEvent::Wheel {
                delta_x: event.delta_x,
                delta_y: event.delta_y,
            },
            "text" | "ime" => {
                let text = if !event.text.is_empty() {
                    event.text
                } else {
                    event.key
                };
                if text.is_empty() {
                    return Ok(());
                }
                GuiInputEvent::TextInput { text }
            }
            "touchstart" | "touchmove" | "touchend" | "touchcancel" | "down" | "move" | "up"
            | "cancel" => GuiInputEvent::Touch {
                pointer_id: event.pointer_id,
                action: event.event_type,
                x: event.x,
                y: event.y,
            },
            _ => return Ok(()),
        };

        if let Err(e) = self
            .gui_backend
            .send_input(&event.surface_id, gui_event)
            .await
        {
            warn!(surface_id = %event.surface_id, error = %e, "failed to send GUI surface input");
        }
        Ok(())
    }

    pub async fn close_surface(
        &self,
        principal: &ActorPrincipal,
        surface_id: &str,
    ) -> Result<bool, AppError> {
        match self.authorize_surface(principal, surface_id).await {
            Ok(()) => {}
            Err(AppError::SurfaceNotFound(_)) => return Ok(false),
            Err(e) => return Err(e),
        }

        let closed = self
            .gui_backend
            .close_surface(surface_id)
            .await
            .unwrap_or(false);
        Ok(closed)
    }

    pub async fn list_surfaces(&self, principal: &ActorPrincipal) -> Vec<RemoteSurface> {
        let surfaces = self.gui_backend.list_surfaces().await;
        let mut out = Vec::new();
        for s in surfaces {
            let owner = resolve_owner_for_surface_parts(
                &self.gui_backend,
                &self.surface_owners,
                &s.surface_id,
                s.pid,
                s.parent_surface_id.as_deref(),
            )
            .await;
            if !owner.as_deref().is_some_and(|o| principal.can_access(o)) {
                continue;
            }
            out.push(RemoteSurface {
                surface_id: s.surface_id,
                app_id: s.app_id,
                title: s.title,
                width: s.width,
                height: s.height,
                backend: self.gui_backend.backend_name().to_string(),
                state: s.state.as_str().to_string(),
                ..Default::default()
            });
        }
        out
    }
}

// Tokenize desktop Exec syntax without evaluating shell substitutions. Keep
// argument boundaries for quoted paths and reject incomplete quoting.
pub(crate) fn exec_words(command: &str) -> Option<Vec<String>> {
    let mut words = Vec::new();
    let mut word = String::new();
    let mut quote = None;
    let mut escaped = false;
    for character in command.chars() {
        if escaped {
            word.push(character);
            escaped = false;
            continue;
        }
        if character == '\\' && quote != Some('\'') {
            escaped = true;
            continue;
        }
        if let Some(delimiter) = quote {
            if character == delimiter {
                quote = None;
            } else {
                word.push(character);
            }
        } else if matches!(character, '\'' | '"') {
            quote = Some(character);
        } else if character.is_whitespace() {
            if !word.is_empty() {
                words.push(std::mem::take(&mut word));
            }
        } else {
            word.push(character);
        }
    }
    if quote.is_some() || escaped {
        return None;
    }
    if !word.is_empty() {
        words.push(word);
    }
    Some(words)
}

fn quote_exec_arg(arg: &str) -> String {
    format!("\"{}\"", arg.replace('\\', "\\\\").replace('"', "\\\""))
}

pub(crate) fn executable_exists(program: &str) -> bool {
    let executable = |path: &Path| {
        if !path.is_file() {
            return false;
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            path.metadata()
                .is_ok_and(|metadata| metadata.permissions().mode() & 0o111 != 0)
        }
        #[cfg(not(unix))]
        {
            true
        }
    };
    if program.contains('/') || program.contains('\\') {
        return executable(Path::new(program));
    }
    std::env::var_os("PATH")
        .is_some_and(|path| std::env::split_paths(&path).any(|dir| executable(&dir.join(program))))
}

pub(crate) fn primary_binary(words: &[String]) -> Option<&str> {
    let first = words.first()?;
    if Path::new(first).file_name()?.to_str()? != "env" {
        return Some(first);
    }
    let mut index = 1;
    while let Some(word) = words.get(index) {
        if word == "--" {
            index += 1;
            break;
        }
        if word == "-u" || word == "--unset" {
            index += 2;
            continue;
        }
        if word == "-i"
            || word == "--ignore-environment"
            || word.starts_with("--unset=")
            || word.contains('=')
        {
            index += 1;
            continue;
        }
        if word.starts_with('-') {
            return None;
        }
        break;
    }
    words.get(index).map(String::as_str)
}

fn gui_terminal(binary: &str) -> bool {
    matches!(
        binary,
        "xfce4-terminal"
            | "kitty"
            | "alacritty"
            | "konsole"
            | "gnome-terminal"
            | "gnome-terminal.wrapper"
            | "mate-terminal"
            | "lxterminal"
            | "tilix"
            | "wezterm"
            | "foot"
            | "xterm"
    )
}

fn helper_binary(binary: &str) -> bool {
    ["fcitx", "ibus", "avahi-", "xdg-"]
        .iter()
        .any(|prefix| binary.starts_with(prefix))
        || matches!(binary, "im-config" | "yelp" | "policytool")
        || (binary.contains("openjdk") && binary.contains("policytool"))
}

fn parse_desktop_entry(
    content: &str,
    path: &Path,
    desktop: &str,
    exists: impl Fn(&str) -> bool,
) -> Option<LinuxApp> {
    let mut fields = HashMap::new();
    let mut in_entry = false;
    for line in content.lines().map(str::trim) {
        if line.starts_with('[') {
            in_entry = line == "[Desktop Entry]";
            continue;
        }
        if !in_entry || line.starts_with('#') {
            continue;
        }
        if let Some((key, value)) = line.split_once('=') {
            fields.insert(key.trim(), value.trim());
        }
    }
    let value = |key| fields.get(key).copied().unwrap_or_default();
    if value("Type") != "Application"
        || ["NoDisplay", "Hidden"]
            .iter()
            .any(|key| value(key).eq_ignore_ascii_case("true"))
    {
        return None;
    }
    let current: Vec<_> = desktop
        .split([':', ';'])
        .filter(|s| !s.is_empty())
        .collect();
    let matches_desktop = |list: &str| {
        list.split(';').filter(|s| !s.is_empty()).any(|entry| {
            current
                .iter()
                .any(|active| active.eq_ignore_ascii_case(entry))
        })
    };
    if (!value("OnlyShowIn").is_empty() && !matches_desktop(value("OnlyShowIn")))
        || matches_desktop(value("NotShowIn"))
    {
        return None;
    }
    if !value("TryExec").is_empty() {
        let tried = exec_words(value("TryExec"))?;
        if tried.len() != 1 || !exists(tried.first()?) {
            return None;
        }
    }
    let exec = value("Exec");
    let words = exec_words(exec)?;
    let binary = primary_binary(&words)?;
    // Validate both env and its command, without relying on a shell to fail later.
    if !exists(words.first()?) || !exists(binary) {
        return None;
    }
    let basename = Path::new(binary).file_name()?.to_str()?;
    let terminal = gui_terminal(basename);
    if helper_binary(basename) || (value("Terminal").eq_ignore_ascii_case("true") && !terminal) {
        return None;
    }
    let name = value("Name");
    if name.is_empty() {
        return None;
    }
    // Drop desktop field-code arguments; preserve quoting in all other arguments.
    let exec = words
        .iter()
        .filter(|word| {
            !matches!(
                word.as_str(),
                "%f" | "%F" | "%u" | "%U" | "%i" | "%c" | "%k"
            )
        })
        .map(|word| {
            if word.chars().any(char::is_whitespace) || word.contains(['"', '\\']) {
                quote_exec_arg(word)
            } else {
                word.clone()
            }
        })
        .collect::<Vec<_>>()
        .join(" ");
    Some(LinuxApp {
        app_id: path.file_stem()?.to_str()?.to_string(),
        name: name.to_string(),
        generic_name: value("GenericName").to_string(),
        comment: value("Comment").to_string(),
        icon: value("Icon").to_string(),
        exec,
        categories: value("Categories")
            .split(';')
            .filter(|s| !s.is_empty())
            .map(ToString::to_string)
            .collect(),
        is_terminal: terminal,
        platform: "linux".into(),
        app_kind: if terminal { "terminal" } else { "gui" }.into(),
        icon_png: Vec::new(),
        ..Default::default()
    })
}

fn parse_windows_apps(json: &str) -> Vec<LinuxApp> {
    let Ok(records) =
        serde_json::from_str::<serde_json::Value>(json.trim_start_matches('\u{feff}'))
    else {
        return Vec::new();
    };
    let records = match records {
        serde_json::Value::Array(records) => records,
        serde_json::Value::Object(_) => vec![records],
        _ => return Vec::new(),
    };
    let mut seen = HashSet::new();
    let mut apps = Vec::new();
    for record in records {
        let field = |key: &str| {
            record
                .get(key)
                .and_then(serde_json::Value::as_str)
                .unwrap_or_default()
        };
        let (id, name, target) = (field("id"), field("name"), field("target"));
        if id.is_empty()
            || name.is_empty()
            || target.is_empty()
            || !target.to_ascii_lowercase().ends_with(".exe")
        {
            continue;
        }
        let binary = target
            .rsplit(['\\', '/'])
            .next()
            .unwrap_or_default()
            .to_ascii_lowercase();
        if helper_binary(&binary)
            || binary.starts_with("unins")
            || name.to_ascii_lowercase().contains("uninstall")
        {
            continue;
        }
        if !seen.insert((target.to_ascii_lowercase(), field("arguments").to_string())) {
            continue;
        }
        let terminal = matches!(
            binary.as_str(),
            "wt.exe" | "powershell.exe" | "pwsh.exe" | "cmd.exe" | "alacritty.exe" | "wezterm.exe"
        );
        apps.push(LinuxApp {
            app_id: id.into(),
            name: name.into(),
            exec: format!("{} {}", quote_exec_arg(target), field("arguments"))
                .trim_end()
                .to_string(),
            platform: "windows".into(),
            app_kind: if terminal { "terminal" } else { "gui" }.into(),
            is_terminal: terminal,
            ..Default::default()
        });
    }
    apps.sort_by(|a, b| a.name.cmp(&b.name));
    apps
}

async fn resolve_owner_for_surface_parts(
    backend: &Arc<dyn RemoteGuiBackend>,
    surface_owners: &Arc<RwLock<HashMap<String, String>>>,
    surface_id: &str,
    pid: Option<u32>,
    parent_surface_id: Option<&str>,
) -> Option<String> {
    if let Some(existing) = surface_owners.read().await.get(surface_id).cloned() {
        return Some(existing);
    }

    let procs = backend.list_processes().await;
    if let Some(owner) = procs
        .iter()
        .find(|proc| {
            (pid == Some(proc.pid) && proc.state == "running")
                || proc.surface_ids.iter().any(|sid| sid == surface_id)
        })
        .and_then(|proc| proc.owner_id.as_ref())
    {
        return Some(owner.clone());
    }

    if let Some(parent_id) = parent_surface_id {
        return surface_owners.read().await.get(parent_id).cloned();
    }
    None
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use crate::gui::{ApplicationProcess, RemoteSurface as GuiRemoteSurface, SurfaceDamageFrame};
    use async_trait::async_trait;
    use std::sync::atomic::AtomicU32;
    use std::time::Duration;

    struct MockGuiBackend {
        frame_tx: broadcast::Sender<SurfaceDamageFrame>,
        lifecycle_tx: broadcast::Sender<SurfaceLifecycleNotification>,
        surfaces: RwLock<HashMap<String, GuiRemoteSurface>>,
        processes: RwLock<HashMap<u32, ApplicationProcess>>,
        next_pid: AtomicU32,
        keyframe_calls: std::sync::Mutex<Vec<Option<String>>>,
        spawn_owners: std::sync::Mutex<Vec<Option<String>>>,
    }

    impl MockGuiBackend {
        fn new() -> Self {
            let (frame_tx, _) = broadcast::channel(64);
            let (lifecycle_tx, _) = broadcast::channel(64);
            Self {
                frame_tx,
                lifecycle_tx,
                surfaces: RwLock::new(HashMap::new()),
                processes: RwLock::new(HashMap::new()),
                next_pid: AtomicU32::new(1000),
                keyframe_calls: std::sync::Mutex::new(Vec::new()),
                spawn_owners: std::sync::Mutex::new(Vec::new()),
            }
        }

        async fn emit_surface(
            &self,
            surface_id: &str,
            pid: u32,
            state: SurfaceLifecycleState,
            parent_surface_id: Option<String>,
        ) {
            let surface = GuiRemoteSurface {
                surface_id: surface_id.to_string(),
                app_id: "mock-app".to_string(),
                title: surface_id.to_string(),
                x: 0,
                y: 0,
                width: 800,
                height: 600,
                state,
                is_transient: parent_surface_id.is_some(),
                parent_surface_id,
                pid: Some(pid),
            };
            if state == SurfaceLifecycleState::Destroyed {
                self.surfaces.write().await.remove(surface_id);
            } else {
                self.surfaces
                    .write()
                    .await
                    .insert(surface_id.to_string(), surface.clone());
            }
            let _ = self
                .lifecycle_tx
                .send(SurfaceLifecycleNotification { surface, state });
        }

        fn emit_frame(&self, surface_id: &str, seq: u64) {
            let _ = self.frame_tx.send(SurfaceDamageFrame {
                surface_id: surface_id.to_string(),
                sequence: seq,
                x: 0,
                y: 0,
                width: 10,
                height: 10,
                codec: "raw_rgba".to_string(),
                data: vec![1, 2, 3, 4],
                timestamp_us: 100,
                is_full_frame: true,
                is_keyframe: true,
                fps_hint: 30,
            });
        }
    }

    #[async_trait]
    impl RemoteGuiBackend for MockGuiBackend {
        async fn start(&self) -> Result<(), GuiError> {
            Ok(())
        }

        async fn spawn_app(
            &self,
            app_id: &str,
            exec: &str,
            args: &[String],
            working_directory: &str,
        ) -> Result<u32, GuiError> {
            self.spawn_app_owned(app_id, exec, args, working_directory, None)
                .await
        }

        async fn spawn_app_owned(
            &self,
            app_id: &str,
            _exec: &str,
            _args: &[String],
            _working_directory: &str,
            owner_id: Option<&str>,
        ) -> Result<u32, GuiError> {
            self.spawn_owners
                .lock()
                .unwrap()
                .push(owner_id.map(ToString::to_string));
            let pid = self.next_pid.fetch_add(1, Ordering::Relaxed);
            self.processes.write().await.insert(
                pid,
                ApplicationProcess {
                    pid,
                    app_id: app_id.to_string(),
                    state: "running".to_string(),
                    start_time: 1,
                    exit_code: None,
                    surface_ids: Vec::new(),
                    owner_id: owner_id.map(ToString::to_string),
                },
            );
            Ok(pid)
        }

        async fn configure_surface(
            &self,
            _surface_id: &str,
            _x: i32,
            _y: i32,
            _width: u32,
            _height: u32,
        ) -> Result<(), GuiError> {
            Ok(())
        }

        async fn focus_surface(&self, _surface_id: &str) -> Result<(), GuiError> {
            Ok(())
        }

        async fn send_input(
            &self,
            _surface_id: &str,
            _event: GuiInputEvent,
        ) -> Result<(), GuiError> {
            Ok(())
        }

        async fn close_surface(&self, surface_id: &str) -> Result<bool, GuiError> {
            Ok(self.surfaces.write().await.remove(surface_id).is_some())
        }

        async fn list_surfaces(&self) -> Vec<GuiRemoteSurface> {
            self.surfaces.read().await.values().cloned().collect()
        }

        async fn list_processes(&self) -> Vec<ApplicationProcess> {
            self.processes.read().await.values().cloned().collect()
        }

        async fn refresh_surface(&self, surface_id: Option<&str>) -> Result<(), GuiError> {
            self.keyframe_calls
                .lock()
                .unwrap()
                .push(surface_id.map(ToString::to_string));
            Ok(())
        }

        fn subscribe_frames(&self) -> broadcast::Receiver<SurfaceDamageFrame> {
            self.frame_tx.subscribe()
        }

        fn subscribe_lifecycle(&self) -> broadcast::Receiver<SurfaceLifecycleNotification> {
            self.lifecycle_tx.subscribe()
        }
    }

    #[test]
    fn desktop_filters_invalid_hidden_and_missing_executables() {
        let path = Path::new("sample.desktop");
        let parse = |body: &str| {
            parse_desktop_entry(body, path, "GNOME", |binary| {
                matches!(binary, "gui" | "env" | "/opt/My App/gui")
            })
        };
        let base = "[Desktop Entry]\nType=Application\nName=Sample\nExec=gui %U\n";
        assert_eq!(parse(base).unwrap().exec, "gui");
        for field in [
            "NoDisplay=true",
            "Hidden=true",
            "Type=Link",
            "Type=",
            "Exec=missing",
            "TryExec=missing",
            "Exec=env X=1 missing",
            "Exec=\"unterminated",
        ] {
            assert!(parse(&format!("{base}{field}\n")).is_none(), "{field}");
        }
        assert!(parse("[Desktop Entry]\nName=Sample\nExec=gui\n").is_none());
        assert!(parse(&format!("{base}TryExec=gui\n")).is_some());
        let wrapped = parse(&format!(
            "{base}Exec=env X=1 \"/opt/My App/gui\" --title \"My Window\" %u\n"
        ))
        .unwrap();
        assert_eq!(
            wrapped.exec,
            "env X=1 \"/opt/My App/gui\" --title \"My Window\""
        );
        assert_eq!(wrapped.platform, "linux");
        assert_eq!(wrapped.app_kind, "gui");
    }

    #[test]
    fn desktop_respects_active_desktop_lists_and_entry_sections() {
        let base = "[Desktop Entry]\nType=Application\nName=Sample\nExec=gui\n";
        let parse = |extra: &str, desktop: &str| {
            parse_desktop_entry(
                &format!("{base}{extra}"),
                Path::new("app.desktop"),
                desktop,
                |_| true,
            )
        };
        for desktop in ["GNOME", "KDE", "XFCE", "Unity", "Cinnamon", "MATE", "LXQt"] {
            assert!(parse(&format!("OnlyShowIn={desktop};\n"), "").is_none());
            assert!(parse(&format!("OnlyShowIn={desktop};\n"), desktop).is_some());
            assert!(parse(&format!("NotShowIn={desktop};\n"), desktop).is_none());
        }
        assert!(parse("OnlyShowIn=GNOME;KDE;\n", "ubuntu:GNOME").is_some());
        assert!(parse("NotShowIn=GNOME;\n", "XFCE").is_some());
        assert!(parse("[Desktop Action Hidden]\nHidden=true\nExec=missing\n", "").is_some());
    }

    #[test]
    fn desktop_hides_cli_and_helpers_but_keeps_gui_terminals() {
        let parse = |binary: &str, terminal: bool| {
            parse_desktop_entry(
                &format!(
                    "[Desktop Entry]\nType=Application\nName=Sample\nExec={binary}\nTerminal={terminal}\n"
                ),
                Path::new("app.desktop"),
                "",
                |_| true,
            )
        };
        for binary in ["vim", "nano", "python3", "htop", "btop", "uxterm"] {
            assert!(parse(binary, true).is_none(), "{binary}");
        }
        for binary in [
            "fcitx",
            "fcitx5-configtool",
            "ibus-setup",
            "im-config",
            "openjdk-17-policytool",
            "avahi-discover",
            "xdg-open",
            "yelp",
        ] {
            assert!(parse(binary, false).is_none(), "{binary}");
        }
        for binary in [
            "xfce4-terminal",
            "kitty",
            "alacritty",
            "konsole",
            "gnome-terminal",
        ] {
            for flag in [false, true] {
                let app = parse(binary, flag).unwrap();
                assert!(app.is_terminal);
                assert_eq!(app.app_kind, "terminal");
            }
        }
        assert!(parse("firefox", false).is_some());
    }

    #[test]
    fn windows_shortcut_json_preserves_paths_and_filters_noise() {
        let apps = parse_windows_apps(
            r#"[
            {"id":"editor.lnk","name":"Editor","target":"C:\\Program Files\\Editor\\editor.exe","arguments":"--new-window"},
            {"id":"duplicate.lnk","name":"Editor copy","target":"C:\\Program Files\\Editor\\editor.exe","arguments":"--new-window"},
            {"id":"shell.lnk","name":"Terminal","target":"C:\\Windows\\powershell.exe","arguments":""},
            {"id":"remove.lnk","name":"Uninstall Editor","target":"C:\\uninstall.exe"},
            {"id":"doc.lnk","name":"Readme","target":"C:\\readme.txt"},
            {"id":"broken.lnk","name":"Broken","target":""}
        ]"#,
        );
        assert_eq!(apps.len(), 2);
        assert_eq!(apps[0].name, "Editor");
        assert_eq!(
            exec_words(&apps[0].exec).unwrap()[0],
            "C:\\Program Files\\Editor\\editor.exe"
        );
        assert_eq!(apps[0].platform, "windows");
        assert_eq!(apps[1].app_kind, "terminal");
        assert!(parse_windows_apps("not json").is_empty());
        assert_eq!(
            parse_windows_apps(r#"{"id":"x.lnk","name":"X","target":"C:\\x.exe"}"#).len(),
            1
        );
    }

    #[tokio::test]
    async fn launch_returns_ready_surface_without_waiting_for_timeout() {
        let backend = Arc::new(MockGuiBackend::new());
        let manager = AppManager::with_backend(backend.clone());
        let update_backend = backend.clone();
        let update = tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(60)).await;
            update_backend
                .emit_surface("ready", 1000, SurfaceLifecycleState::Created, None)
                .await;
        });
        let response = manager
            .launch_app(
                &ActorPrincipal::new("alice", false),
                LaunchAppRequest {
                    app_id: "gui".into(),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        assert_eq!(response.state, "ready");
        assert_eq!(response.surface_id, "ready");
        update.await.unwrap();
    }

    #[tokio::test]
    async fn launch_reports_early_process_exit() {
        let backend = Arc::new(MockGuiBackend::new());
        let manager = AppManager::with_backend(backend.clone());
        let update = tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(60)).await;
            backend.processes.write().await.clear();
        });
        let response = manager
            .launch_app(
                &ActorPrincipal::new("alice", false),
                LaunchAppRequest {
                    app_id: "broken".into(),
                    ..Default::default()
                },
            )
            .await;
        assert!(matches!(response, Err(AppError::SpawnFailed(_))));
        update.await.unwrap();
    }

    #[tokio::test]
    async fn test_parse_desktop_file_with_icon_png() {
        let temp = tempfile::tempdir().unwrap();
        let icon_path = temp.path().join("app-icon.png");
        let mut fake_png = PNG_MAGIC.to_vec();
        fake_png.extend_from_slice(&[0x00, 0x01, 0x02, 0x03]);
        tokio::fs::write(&icon_path, &fake_png).await.unwrap();

        let desktop_path = temp.path().join("test-app.desktop");
        tokio::fs::write(
            &desktop_path,
            format!(
                "[Desktop Entry]\nType=Application\nName=Test GUI App\nExec=/bin/sh %u\nIcon={}\nCategories=Development;IDE;\n",
                icon_path.display()
            ),
        )
        .await
        .unwrap();

        let parsed = AppManager::parse_desktop_file(&desktop_path).await;
        assert!(parsed.is_some());
        let app = parsed.unwrap();
        assert_eq!(app.name, "Test GUI App");
        assert_eq!(app.exec, "/bin/sh");
        assert_eq!(app.categories, vec!["Development", "IDE"]);
        assert_eq!(app.icon_png, fake_png);
    }

    #[tokio::test]
    async fn test_close_nonexistent_surface() {
        let manager = AppManager::new();
        let admin = ActorPrincipal::new("bootstrap", true);
        assert!(!manager.close_surface(&admin, "invalid-id").await.unwrap());
    }

    #[tokio::test]
    async fn test_surface_ownership_acls_frames_and_transient_inheritance() {
        let mock = Arc::new(MockGuiBackend::new());
        let manager = AppManager::with_backend(mock.clone());

        let alice = ActorPrincipal::new("ktk_alice", false);
        let bob = ActorPrincipal::new("ktk_bob", false);
        let admin = ActorPrincipal::new("bootstrap", true);

        let alice_resp = manager
            .launch_app(
                &alice,
                LaunchAppRequest {
                    app_id: "alice-app".to_string(),
                    exec: "alice-app".to_string(),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        let alice_pid: u32 = alice_resp.process_id.parse().unwrap();

        let bob_resp = manager
            .launch_app(
                &bob,
                LaunchAppRequest {
                    app_id: "bob-app".to_string(),
                    exec: "bob-app".to_string(),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        let bob_pid: u32 = bob_resp.process_id.parse().unwrap();

        let (alice_lc_tx, mut alice_lc_rx) = mpsc::channel(32);
        let alice_q = Arc::new(Mutex::new(SurfaceFrameQueue::new(16)));
        let alice_n = Arc::new(Notify::new());
        let alice_handles =
            manager.attach_session(alice.clone(), alice_lc_tx, alice_q.clone(), alice_n.clone());

        let (bob_lc_tx, mut bob_lc_rx) = mpsc::channel(32);
        let bob_q = Arc::new(Mutex::new(SurfaceFrameQueue::new(16)));
        let bob_n = Arc::new(Notify::new());
        let bob_handles =
            manager.attach_session(bob.clone(), bob_lc_tx, bob_q.clone(), bob_n.clone());

        mock.emit_surface(
            "surf-alice",
            alice_pid,
            SurfaceLifecycleState::Created,
            None,
        )
        .await;
        mock.emit_surface("surf-bob", bob_pid, SurfaceLifecycleState::Created, None)
            .await;
        // Transient dialog with unknown pid inheriting parent surface owner
        mock.emit_surface(
            "surf-alice-dialog",
            999_999,
            SurfaceLifecycleState::Transient,
            Some("surf-alice".to_string()),
        )
        .await;

        tokio::time::sleep(Duration::from_millis(80)).await;

        // Let both attach-time refreshes finish before exercising Bob's RPC.
        tokio::time::timeout(Duration::from_secs(2), async {
            while !alice_handles[2].is_finished() || !bob_handles[2].is_finished() {
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();
        {
            let mut calls = mock.keyframe_calls.lock().unwrap();
            assert!(calls.iter().all(Option::is_some));
            calls.clear();
        }
        manager.request_keyframe(&bob, "").await.unwrap();
        {
            let calls = mock.keyframe_calls.lock().unwrap();
            assert!(
                !calls.iter().any(Option::is_none),
                "non-admin must never trigger global request_keyframe(None)"
            );
            assert!(calls.iter().any(|c| c.as_deref() == Some("surf-bob")));
            assert!(!calls.iter().any(|c| c.as_deref() == Some("surf-alice")));
        }

        // Bob only sees Bob's surface; Alice sees Alice's surface + transient dialog
        let bob_list = manager.list_surfaces(&bob).await;
        assert_eq!(bob_list.len(), 1);
        assert_eq!(bob_list[0].surface_id, "surf-bob");

        let alice_list = manager.list_surfaces(&alice).await;
        assert_eq!(alice_list.len(), 2);

        assert!(manager.list_surfaces(&admin).await.is_empty());
        let alice_other_session = ActorPrincipal::new("ktk_alice", false);
        assert!(manager.list_surfaces(&alice_other_session).await.is_empty());
        assert!(matches!(
            manager
                .focus_surface(&alice_other_session, "surf-alice")
                .await,
            Err(AppError::PermissionDenied(_))
        ));
        manager.focus_surface(&alice, "surf-alice").await.unwrap();

        // Bob is denied on all operations against surf-alice and surf-alice-dialog
        assert!(matches!(
            manager.focus_surface(&bob, "surf-alice").await.unwrap_err(),
            AppError::PermissionDenied(_)
        ));
        assert!(matches!(
            manager
                .configure_surface_display(&bob, "surf-alice", 0, 0, 100, 100, 96, "portrait")
                .await
                .unwrap_err(),
            AppError::PermissionDenied(_)
        ));
        assert!(matches!(
            manager
                .handle_surface_input(
                    &bob,
                    SurfaceInputEvent {
                        surface_id: "surf-alice".to_string(),
                        event_type: "mousemove".to_string(),
                        ..Default::default()
                    },
                )
                .await
                .unwrap_err(),
            AppError::PermissionDenied(_)
        ));
        assert!(matches!(
            manager
                .request_keyframe(&bob, "surf-alice-dialog")
                .await
                .unwrap_err(),
            AppError::PermissionDenied(_)
        ));
        assert!(matches!(
            manager.close_surface(&bob, "surf-alice").await.unwrap_err(),
            AppError::PermissionDenied(_)
        ));

        // Frame isolation: emit frames for surf-alice and surf-bob
        mock.emit_frame("surf-alice", 1);
        mock.emit_frame("surf-bob", 1);
        tokio::time::sleep(Duration::from_millis(40)).await;

        {
            let mut lock = bob_q.lock().await;
            let mut seen = Vec::new();
            while let Some((sid, _)) = lock.pop_next() {
                seen.push(sid);
            }
            assert_eq!(seen, vec!["surf-bob".to_string()]);
        }
        {
            let mut lock = alice_q.lock().await;
            let mut seen = Vec::new();
            while let Some((sid, _)) = lock.pop_next() {
                seen.push(sid);
            }
            assert_eq!(seen, vec!["surf-alice".to_string()]);
        }

        // Lifecycle isolation: Bob must not have received Alice's lifecycle events
        let mut bob_events = Vec::new();
        while let Ok(WsMessage::Binary(bin)) = bob_lc_rx.try_recv() {
            let msg = KairoMessage::decode(bin).unwrap();
            let ev = kairo_protocol::v1::SurfaceLifecycleEvent::decode(msg.payload).unwrap();
            bob_events.push(ev.surface_id);
        }
        assert_eq!(bob_events, vec!["surf-bob".to_string()]);

        // Destroy surf-alice: Alice receives Destroyed, surface_owners cleans up
        mock.emit_surface(
            "surf-alice",
            alice_pid,
            SurfaceLifecycleState::Destroyed,
            None,
        )
        .await;
        tokio::time::sleep(Duration::from_millis(40)).await;

        let mut alice_destroyed = false;
        while let Ok(WsMessage::Binary(bin)) = alice_lc_rx.try_recv() {
            let msg = KairoMessage::decode(bin).unwrap();
            let ev = kairo_protocol::v1::SurfaceLifecycleEvent::decode(msg.payload).unwrap();
            if ev.surface_id == "surf-alice" && ev.state == "destroyed" {
                alice_destroyed = true;
            }
        }
        assert!(
            alice_destroyed,
            "owner should receive Destroyed lifecycle event"
        );
        assert!(
            !manager
                .surface_owners
                .read()
                .await
                .contains_key("surf-alice"),
            "surface_owners should be cleaned up on Destroyed"
        );
        while let Ok(WsMessage::Binary(bin)) = bob_lc_rx.try_recv() {
            let msg = KairoMessage::decode(bin).unwrap();
            let ev = kairo_protocol::v1::SurfaceLifecycleEvent::decode(msg.payload).unwrap();
            assert_ne!(ev.surface_id, "surf-alice");
        }
    }
}
