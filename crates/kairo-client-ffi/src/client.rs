use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex as StdMutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use bytes::Bytes;
use futures_util::{SinkExt, StreamExt};
use kairo_protocol::v1::{
    AppListScope, ApplyOsImageUpdateRequest, ApplyOsImageUpdateResponse, Architecture,
    AttachPtyRequest, AttachPtyResponse, AuthIssueTokenRequest, AuthIssueTokenResponse,
    AuthRevokeTokenRequest, AuthRevokeTokenResponse, CheckOsImageUpdateRequest,
    CheckOsImageUpdateResponse, CloseNotificationRequest, CloseNotificationResponse,
    ClosePtyRequest, CloseSurfaceRequest, CloseSurfaceResponse, ConfigureSurfaceRequest,
    ConfigureSurfaceResponse, CoreAuditListRequest, CoreAuditListResponse, CoreConfigRequest,
    CoreConfigResponse, CoreManagedPackagesRequest, CoreManagedPackagesResponse,
    CoreManagedServiceActionRequest, CoreManagedServiceActionResponse, CoreManagedServicesRequest,
    CoreManagedServicesResponse, CoreStatusRequest, CoreStatusResponse, CreatePtyRequest,
    CreatePtyResponse, DeleteFileRequest, DeleteFileResponse, DisplayServer, EnsureAppsRequest,
    EnsureAppsResponse, FileType, FocusSurfaceRequest, FocusSurfaceResponse, FsTarget,
    GetMetricsRequest, GetMetricsResponse, GetOsImageRequest, GetOsImageResponse, HandshakeAck,
    HandshakeInit, InstallPackagesRequest, InstallPackagesResponse,
    InvokeNotificationActionRequest, InvokeNotificationActionResponse, KairoError,
    KillProcessRequest, LaunchAppRequest, LaunchAppResponse, ListAppsRequest, ListAppsResponse,
    ListDirectoryRequest, ListDirectoryResponse, ListMediaPlayersRequest, ListMediaPlayersResponse,
    ListNotificationsRequest, ListNotificationsResponse, ListPackagesRequest, ListPackagesResponse,
    ListProcessesRequest, ListProcessesResponse, ListPtysRequest, ListPtysResponse,
    ListServicesRequest, ListServicesResponse, ListSurfacesRequest, ListSurfacesResponse,
    ManageServiceRequest, ManageServiceResponse, MediaControlAction, MediaControlRequest,
    MediaControlResponse, MediaStateChangeEvent, NotificationEvent, NotificationUrgency, OsFamily,
    OsImageChangedEvent, PlaybackState, ProcessState, PtyInput, PtyOutput, ReadFileRequest,
    ReadFileResponse, RemovePackagesRequest, RemovePackagesResponse, RequestKeyframeRequest,
    ResizePtyRequest, ServiceAction, SnapshotSurfaceRequest, SnapshotSurfaceResponse, SurfaceFrame,
    SurfaceInputEvent, SurfaceLifecycleEvent, SystemProfile, WriteFileRequest, WriteFileResponse,
};
use kairo_protocol::{KairoMessage, MessageKind, Opcode};
use prost::Message as ProstMessage;
use tokio::runtime::{Builder as RuntimeBuilder, Runtime};
use tokio::sync::{Mutex as AsyncMutex, mpsc, oneshot};
use tokio::task::JoinHandle;
use tokio_tungstenite::tungstenite::Message as WsMessage;
use tracing::{debug, warn};

use crate::error::FfiError;
use crate::tls::{BoxedWsStream, connect_websocket, ws_binary};
use crate::types::{
    FfiActionResult, FfiAppListScope, FfiAppProvisionResult, FfiClientEvent,
    FfiConfigureSurfaceResponse, FfiConnectionConfig, FfiCoreStatus, FfiEnsureAppsResponse,
    FfiFileEntry, FfiFsScope, FfiGetOsImageResult, FfiHandshakeInfo, FfiInstallPackagesResponse,
    FfiIssuedToken, FfiLaunchResult, FfiLinuxApp, FfiMediaPlayerInfo, FfiMobileViewport,
    FfiNotificationInfo, FfiOsImageApplyResult, FfiOsImageUpdateCheck, FfiPackageAppResult,
    FfiPackageInfo, FfiPackageListResult, FfiProcessInfo, FfiPtyInfo, FfiReadFileResult,
    FfiRemoteSurface, FfiServiceAction, FfiServiceInfo, FfiServiceListResult, FfiSurfaceInput,
    FfiSurfaceSnapshot, FfiSystemMetrics, FfiSystemProfile, FfiWriteFileResult, KairoEventListener,
};
use crate::video::{FrameAcceptDecision, SurfaceJitterTracker};

const MAX_EVENT_QUEUE_LEN: usize = 512;
const DEFAULT_RPC_TIMEOUT: Duration = Duration::from_secs(15);
// Installing a browser or an editor on a small VPS is not a 15-second job, and
// the host replies only when the whole declared set is reconciled.
const APP_PROVISION_TIMEOUT: Duration = Duration::from_secs(900);
const KEYFRAME_RECOVERY_THROTTLE: Duration = Duration::from_millis(300);

struct ActiveConnection {
    out_tx: mpsc::Sender<WsMessage>,
    pending: Arc<AsyncMutex<HashMap<u64, oneshot::Sender<KairoMessage>>>>,
    connected: Arc<AtomicBool>,
    reader_task: JoinHandle<()>,
    writer_task: JoinHandle<()>,
}

impl ActiveConnection {
    fn shutdown(self) {
        self.connected.store(false, Ordering::SeqCst);
        self.reader_task.abort();
        self.writer_task.abort();
    }
}

#[derive(uniffi::Object)]
pub struct KairoClient {
    runtime: Runtime,
    next_request_id: AtomicU64,
    connection: StdMutex<Option<ActiveConnection>>,
    listener: Arc<StdMutex<Option<Arc<dyn KairoEventListener>>>>,
    events: Arc<StdMutex<VecDeque<FfiClientEvent>>>,
    jitter: Arc<StdMutex<SurfaceJitterTracker>>,
}

impl Drop for KairoClient {
    fn drop(&mut self) {
        if let Ok(mut guard) = self.connection.lock() {
            if let Some(conn) = guard.take() {
                conn.shutdown();
            }
        }
    }
}

#[uniffi::export]
impl KairoClient {
    #[uniffi::constructor]
    pub fn new() -> Result<Arc<Self>, FfiError> {
        let runtime = RuntimeBuilder::new_multi_thread()
            .worker_threads(2)
            .thread_name("kairo-ffi")
            .enable_all()
            .build()
            .map_err(|e| FfiError::ConnectionFailed {
                msg: format!("failed to initialize async runtime: {e}"),
            })?;

        Ok(Arc::new(Self {
            runtime,
            next_request_id: AtomicU64::new(1),
            connection: StdMutex::new(None),
            listener: Arc::new(StdMutex::new(None)),
            events: Arc::new(StdMutex::new(VecDeque::with_capacity(MAX_EVENT_QUEUE_LEN))),
            jitter: Arc::new(StdMutex::new(SurfaceJitterTracker::new())),
        }))
    }

    pub fn set_event_listener(&self, listener: Option<Box<dyn KairoEventListener>>) {
        if let Ok(mut guard) = self.listener.lock() {
            *guard = listener.map(Arc::from);
        }
    }

    pub fn poll_events(&self, max_events: u32) -> Vec<FfiClientEvent> {
        let limit = (max_events as usize).clamp(1, MAX_EVENT_QUEUE_LEN);
        let Ok(mut guard) = self.events.lock() else {
            return Vec::new();
        };
        let count = limit.min(guard.len());
        guard.drain(..count).collect()
    }

    pub fn is_connected(&self) -> bool {
        let Ok(guard) = self.connection.lock() else {
            return false;
        };
        guard
            .as_ref()
            .is_some_and(|c| c.connected.load(Ordering::SeqCst))
    }

    pub fn disconnect(&self) {
        let taken = self
            .connection
            .lock()
            .ok()
            .and_then(|mut guard| guard.take());
        if let Some(conn) = taken {
            conn.shutdown();
        }
        if let Ok(mut j) = self.jitter.lock() {
            *j = SurfaceJitterTracker::new();
        }
    }

    pub fn reset_surface_jitter(&self, surface_id: String) {
        if let Ok(mut guard) = self.jitter.lock() {
            guard.reset_surface(&surface_id);
        }
    }

    pub fn connect(&self, config: FfiConnectionConfig) -> Result<FfiHandshakeInfo, FfiError> {
        if config.endpoints.is_empty() {
            return Err(FfiError::InvalidConfig {
                msg: "at least one endpoint URL is required".to_string(),
            });
        }

        // Disconnect any previous active connection cleanly.
        self.disconnect();

        let timeout_ms = if config.connect_timeout_ms == 0 {
            10_000
        } else {
            config.connect_timeout_ms.clamp(500, 60_000)
        };
        let timeout = Duration::from_millis(timeout_ms);

        let (ws_stream, handshake_info) = self.runtime.block_on(async {
            let mut last_err = FfiError::ConnectionFailed {
                msg: "no endpoints provided".to_string(),
            };
            for endpoint in &config.endpoints {
                let url = endpoint.trim();
                if url.is_empty() {
                    continue;
                }
                match connect_and_handshake(
                    url,
                    &config.trust_mode,
                    &config.auth_token,
                    &config.client_id,
                    config.prefer_h264,
                    timeout,
                )
                .await
                {
                    Ok(ok) => return Ok(ok),
                    Err(e) => {
                        warn!(endpoint = %url, error = %e, "connection attempt failed");
                        last_err = e;
                    }
                }
            }
            Err(last_err)
        })?;

        let (out_tx, mut out_rx) = mpsc::channel::<WsMessage>(256);
        let pending = Arc::new(AsyncMutex::new(
            HashMap::<u64, oneshot::Sender<KairoMessage>>::new(),
        ));
        let connected = Arc::new(AtomicBool::new(true));

        let (mut ws_tx, mut ws_rx) = ws_stream.split();
        let connected_writer = Arc::clone(&connected);
        let writer_task = self.runtime.spawn(async move {
            while let Some(msg) = out_rx.recv().await {
                if ws_tx.send(msg).await.is_err() {
                    break;
                }
            }
            connected_writer.store(false, Ordering::SeqCst);
        });

        let pending_reader = Arc::clone(&pending);
        let connected_reader = Arc::clone(&connected);
        let listener_ref = Arc::clone(&self.listener);
        let events_ref = Arc::clone(&self.events);
        let jitter_ref = Arc::clone(&self.jitter);
        let out_tx_reader = out_tx.clone();
        let next_req_id = self.next_request_id.fetch_add(1, Ordering::Relaxed);
        let _ = next_req_id;

        let reader_task = self.runtime.spawn(async move {
            let mut last_kf_recovery: HashMap<String, Instant> = HashMap::new();
            let mut disconnect_reason = "connection closed".to_string();

            while let Some(frame_res) = ws_rx.next().await {
                match frame_res {
                    Ok(WsMessage::Binary(data)) => match KairoMessage::decode(data) {
                        Ok(msg) => match msg.kind {
                            MessageKind::Response | MessageKind::Error => {
                                let waiter = {
                                    let mut map = pending_reader.lock().await;
                                    map.remove(&msg.request_id)
                                };
                                if let Some(tx) = waiter {
                                    let _ = tx.send(msg);
                                }
                            }
                            MessageKind::Event => {
                                handle_incoming_event(
                                    msg,
                                    &jitter_ref,
                                    &mut last_kf_recovery,
                                    &out_tx_reader,
                                    &events_ref,
                                    &listener_ref,
                                )
                                .await;
                            }
                            _ => {
                                debug!(kind = ?msg.kind, "ignoring unexpected message kind");
                            }
                        },
                        Err(e) => {
                            warn!(error = %e, "failed to decode incoming protocol frame");
                        }
                    },
                    Ok(WsMessage::Ping(payload)) => {
                        let _ = out_tx_reader.send(WsMessage::Pong(payload)).await;
                    }
                    Ok(WsMessage::Close(frame)) => {
                        disconnect_reason = frame
                            .map(|f| format!("closed: {}", f.reason))
                            .unwrap_or_else(|| "remote closed connection".to_string());
                        break;
                    }
                    Ok(_) => {}
                    Err(e) => {
                        disconnect_reason = format!("websocket read error: {e}");
                        break;
                    }
                }
            }

            connected_reader.store(false, Ordering::SeqCst);
            {
                let mut map = pending_reader.lock().await;
                map.clear();
            }
            dispatch_event(
                FfiClientEvent::Disconnected {
                    reason: disconnect_reason,
                },
                &events_ref,
                &listener_ref,
            );
        });

        if let Ok(mut guard) = self.connection.lock() {
            *guard = Some(ActiveConnection {
                out_tx,
                pending,
                connected,
                reader_task,
                writer_task,
            });
        }

        Ok(handshake_info)
    }

    // -------------------------------------------------------------------------
    // Apps & Remote Surfaces
    // -------------------------------------------------------------------------

    pub fn list_apps(&self) -> Result<Vec<FfiLinuxApp>, FfiError> {
        self.list_apps_scoped(FfiAppListScope::Catalog)
    }

    pub fn list_apps_scoped(&self, scope: FfiAppListScope) -> Result<Vec<FfiLinuxApp>, FfiError> {
        let resp: ListAppsResponse = self.rpc(
            Opcode::AppList,
            &ListAppsRequest {
                scope: AppListScope::from(scope) as i32,
            },
        )?;
        Ok(resp
            .apps
            .into_iter()
            .map(|a| FfiLinuxApp {
                origin: a.origin().into(),
                visibility: a.visibility().into(),
                launch_mode: a.launch_mode().into(),
                native_screen_id: a.native_screen_id,
                adapter_profile: a.adapter_profile,
                app_id: a.app_id,
                name: a.name,
                generic_name: a.generic_name,
                comment: a.comment,
                icon: a.icon,
                exec: a.exec,
                categories: a.categories,
                is_terminal: a.is_terminal,
                icon_png: a.icon_png,
                platform: a.platform,
                app_kind: a.app_kind,
            })
            .collect())
    }

    pub fn launch_app(
        &self,
        app_id: String,
        exec: String,
        args: Vec<String>,
        working_directory: String,
    ) -> Result<FfiLaunchResult, FfiError> {
        self.launch_app_with_viewport(
            app_id,
            exec,
            args,
            working_directory,
            None,
            None,
            String::new(),
            String::new(),
        )
    }

    pub fn launch_app_with_viewport(
        &self,
        app_id: String,
        exec: String,
        args: Vec<String>,
        working_directory: String,
        mobile_mode: Option<bool>,
        viewport: Option<FfiMobileViewport>,
        binding_id: String,
        revision: String,
    ) -> Result<FfiLaunchResult, FfiError> {
        let req = LaunchAppRequest {
            app_id,
            exec,
            args,
            working_directory,
            mobile_mode,
            viewport: viewport.map(Into::into),
            binding_id,
            revision,
        };
        let resp: LaunchAppResponse = self.rpc(Opcode::AppLaunch, &req)?;
        Ok(FfiLaunchResult {
            launch_mode: resp.launch_mode().into(),
            native_screen_id: resp.native_screen_id,
            adapter_profile: resp.adapter_profile,
            launch_id: resp.launch_id,
            applied_viewport: resp.applied_viewport.map(Into::into),
            geometry_revision: resp.geometry_revision,
            surface_id: resp.surface_id,
            process_id: resp.process_id,
            state: resp.state,
        })
    }

    pub fn list_surfaces(&self) -> Result<Vec<FfiRemoteSurface>, FfiError> {
        let resp: ListSurfacesResponse = self.rpc(Opcode::SurfaceList, &ListSurfacesRequest {})?;
        Ok(resp
            .surfaces
            .into_iter()
            .map(|s| FfiRemoteSurface {
                surface_id: s.surface_id,
                app_id: s.app_id,
                title: s.title,
                width: s.width,
                height: s.height,
                launch_id: s.launch_id,
                geometry_revision: s.geometry_revision,
                backend: s.backend,
                state: s.state,
            })
            .collect())
    }

    pub fn send_surface_input(&self, input: FfiSurfaceInput) -> Result<(), FfiError> {
        let req = SurfaceInputEvent {
            surface_id: input.surface_id,
            event_type: input.event_type,
            x: input.x,
            y: input.y,
            button: input.button,
            key: input.key,
            delta_x: input.delta_x,
            delta_y: input.delta_y,
            text: input.text,
            pointer_id: input.pointer_id,
            geometry_revision: input.geometry_revision,
        };
        self.send_oneway(Opcode::SurfaceInput, &req)
    }

    pub fn configure_surface(
        &self,
        surface_id: String,
        x: i32,
        y: i32,
        width: u32,
        height: u32,
        scale_dpi: u32,
        orientation: String,
    ) -> Result<bool, FfiError> {
        Ok(self
            .configure_surface_with_viewport(
                surface_id,
                x,
                y,
                width,
                height,
                scale_dpi,
                orientation,
                None,
                None,
            )?
            .success)
    }

    pub fn configure_surface_with_viewport(
        &self,
        surface_id: String,
        x: i32,
        y: i32,
        width: u32,
        height: u32,
        scale_dpi: u32,
        orientation: String,
        mobile_mode: Option<bool>,
        viewport: Option<FfiMobileViewport>,
    ) -> Result<FfiConfigureSurfaceResponse, FfiError> {
        let req = ConfigureSurfaceRequest {
            surface_id,
            x,
            y,
            width,
            height,
            scale_dpi,
            orientation,
            mobile_mode,
            viewport: viewport.map(Into::into),
        };
        let resp: ConfigureSurfaceResponse = self.rpc(Opcode::SurfaceConfigure, &req)?;
        Ok(FfiConfigureSurfaceResponse {
            success: resp.success,
            applied_viewport: resp.applied_viewport.map(Into::into),
            geometry_revision: resp.geometry_revision,
        })
    }

    pub fn focus_surface(&self, surface_id: String) -> Result<bool, FfiError> {
        let resp: FocusSurfaceResponse =
            self.rpc(Opcode::SurfaceFocus, &FocusSurfaceRequest { surface_id })?;
        Ok(resp.success)
    }

    pub fn close_surface(&self, surface_id: String) -> Result<bool, FfiError> {
        let resp: CloseSurfaceResponse =
            self.rpc(Opcode::SurfaceClose, &CloseSurfaceRequest { surface_id })?;
        Ok(resp.success)
    }

    /// Capture one still of `surface_id` for a switcher card.
    ///
    /// Live frames only exist for the focused surface, so a card for any other
    /// window asks the host for a single downscaled image instead.
    pub fn snapshot_surface(
        &self,
        surface_id: String,
        max_dimension: u32,
    ) -> Result<FfiSurfaceSnapshot, FfiError> {
        let req = SnapshotSurfaceRequest {
            surface_id,
            max_dimension,
        };
        let resp: SnapshotSurfaceResponse = self.rpc(Opcode::SurfaceSnapshot, &req)?;
        Ok(FfiSurfaceSnapshot {
            success: resp.success,
            width: resp.width,
            height: resp.height,
            rgba: resp.rgba,
            error: resp.error,
        })
    }

    pub fn request_keyframe(&self, surface_id: String) -> Result<(), FfiError> {
        self.send_oneway(
            Opcode::SurfaceRequestKeyframe,
            &RequestKeyframeRequest { surface_id },
        )
    }

    // -------------------------------------------------------------------------
    // Scoped Filesystem
    // -------------------------------------------------------------------------

    pub fn fs_list(&self, scope: FfiFsScope, path: String) -> Result<Vec<FfiFileEntry>, FfiError> {
        let req = ListDirectoryRequest {
            path,
            target: map_fs_scope(scope) as i32,
        };
        let resp: ListDirectoryResponse = self.rpc(Opcode::FsListDirectory, &req)?;
        Ok(resp
            .entries
            .into_iter()
            .map(|e| {
                let name = e.path.rsplit('/').next().unwrap_or(&e.path).to_string();
                let is_hidden = name.starts_with('.');
                let file_type = match FileType::try_from(e.file_type).unwrap_or(FileType::File) {
                    FileType::Directory => "directory",
                    FileType::Symlink => "symlink",
                    FileType::File | FileType::Unspecified => "file",
                }
                .to_string();
                FfiFileEntry {
                    name,
                    path: e.path,
                    file_type,
                    size: e.size,
                    modified_at: e.modified_at,
                    permissions: 0,
                    is_hidden,
                    revision: e.revision,
                }
            })
            .collect())
    }

    pub fn fs_read(
        &self,
        scope: FfiFsScope,
        path: String,
        offset: u64,
        length: u64,
    ) -> Result<FfiReadFileResult, FfiError> {
        let req = ReadFileRequest {
            path,
            offset,
            length,
            target: map_fs_scope(scope) as i32,
        };
        let resp: ReadFileResponse = self.rpc(Opcode::FsReadFile, &req)?;
        let total_size = resp.content.len() as u64;
        Ok(FfiReadFileResult {
            content: resp.content,
            total_size,
            eof: true,
            revision: resp.revision,
        })
    }

    pub fn fs_write(
        &self,
        scope: FfiFsScope,
        path: String,
        content: Vec<u8>,
        expected_revision: String,
    ) -> Result<FfiWriteFileResult, FfiError> {
        let bytes_written = content.len() as u64;
        let req = WriteFileRequest {
            path,
            content,
            expected_revision,
            target: map_fs_scope(scope) as i32,
        };
        let resp: WriteFileResponse = self.rpc(Opcode::FsWriteFile, &req)?;
        Ok(FfiWriteFileResult {
            bytes_written,
            revision: resp.revision,
        })
    }

    pub fn fs_delete(&self, scope: FfiFsScope, path: String) -> Result<bool, FfiError> {
        let req = DeleteFileRequest {
            path,
            target: map_fs_scope(scope) as i32,
        };
        let resp: DeleteFileResponse = self.rpc(Opcode::FsDelete, &req)?;
        Ok(resp.success)
    }

    // -------------------------------------------------------------------------
    // PTY Terminal
    // -------------------------------------------------------------------------

    pub fn create_pty(
        &self,
        shell: String,
        cols: u32,
        rows: u32,
        working_directory: String,
    ) -> Result<String, FfiError> {
        let req = CreatePtyRequest {
            shell,
            cols,
            rows,
            working_directory,
        };
        let resp: CreatePtyResponse = self.rpc(Opcode::TerminalCreatePty, &req)?;
        Ok(resp.pty_id)
    }

    pub fn attach_pty(&self, pty_id: String) -> Result<Vec<u8>, FfiError> {
        let resp: AttachPtyResponse =
            self.rpc(Opcode::TerminalAttach, &AttachPtyRequest { pty_id })?;
        Ok(resp.backlog)
    }

    pub fn list_ptys(&self) -> Result<Vec<FfiPtyInfo>, FfiError> {
        let resp: ListPtysResponse = self.rpc(Opcode::TerminalList, &ListPtysRequest {})?;
        Ok(resp
            .sessions
            .into_iter()
            .map(|s| FfiPtyInfo {
                pty_id: s.pty_id,
                shell: s.shell,
                cols: s.cols,
                rows: s.rows,
                title: String::new(),
                active_clients: 1,
            })
            .collect())
    }

    pub fn pty_input(&self, pty_id: String, data: Vec<u8>) -> Result<(), FfiError> {
        self.send_oneway(Opcode::TerminalInput, &PtyInput { pty_id, data })
    }

    pub fn pty_resize(&self, pty_id: String, cols: u32, rows: u32) -> Result<(), FfiError> {
        self.send_oneway(
            Opcode::TerminalResize,
            &ResizePtyRequest { pty_id, cols, rows },
        )
    }

    pub fn pty_close(&self, pty_id: String) -> Result<(), FfiError> {
        self.send_oneway(Opcode::TerminalClose, &ClosePtyRequest { pty_id })
    }

    // -------------------------------------------------------------------------
    // Metrics & Processes
    // -------------------------------------------------------------------------

    pub fn get_metrics(&self) -> Result<FfiSystemMetrics, FfiError> {
        let resp: GetMetricsResponse = self.rpc(Opcode::MetricsGet, &GetMetricsRequest {})?;
        let m = resp.metrics.unwrap_or_default();
        Ok(FfiSystemMetrics {
            cpu_usage_percent: m.cpu_usage_percent as f32,
            cpu_per_core: Vec::new(),
            memory_total_bytes: m.memory_total_bytes,
            memory_used_bytes: m.memory_used_bytes,
            memory_available_bytes: m.memory_total_bytes.saturating_sub(m.memory_used_bytes),
            disk_total_bytes: m.disk_total_bytes,
            disk_used_bytes: m.disk_used_bytes,
            uptime_seconds: m.uptime_seconds,
            load_1m: m.load_average_1m as f32,
            load_5m: m.load_average_5m as f32,
            load_15m: m.load_average_15m as f32,
        })
    }

    pub fn list_processes(&self) -> Result<Vec<FfiProcessInfo>, FfiError> {
        let resp: ListProcessesResponse =
            self.rpc(Opcode::ProcessList, &ListProcessesRequest {})?;
        Ok(resp
            .processes
            .into_iter()
            .map(|p| {
                let status =
                    match ProcessState::try_from(p.state).unwrap_or(ProcessState::Unspecified) {
                        ProcessState::Running => "running",
                        ProcessState::Stopped => "stopped",
                        ProcessState::Zombie => "zombie",
                        ProcessState::Unspecified => "unknown",
                    }
                    .to_string();
                let name = p
                    .executable
                    .rsplit('/')
                    .next()
                    .unwrap_or(&p.executable)
                    .to_string();
                let command = if p.arguments.is_empty() {
                    p.executable
                } else {
                    format!("{} {}", p.executable, p.arguments.join(" "))
                };
                FfiProcessInfo {
                    process_id: p.process_id,
                    pid: p.pid,
                    name,
                    command,
                    user: p.owner,
                    cpu_percent: 0.0,
                    memory_bytes: 0,
                    status,
                }
            })
            .collect())
    }

    pub fn kill_process(&self, process_id: String, signal: i32) -> Result<(), FfiError> {
        self.send_oneway(
            Opcode::ProcessKill,
            &KillProcessRequest { process_id, signal },
        )
    }

    // -------------------------------------------------------------------------
    // Host Services & Packages
    // -------------------------------------------------------------------------

    pub fn list_services(&self) -> Result<FfiServiceListResult, FfiError> {
        let resp: ListServicesResponse =
            self.rpc(Opcode::SystemListServices, &ListServicesRequest {})?;
        Ok(FfiServiceListResult {
            services: resp
                .services
                .into_iter()
                .map(|s| FfiServiceInfo {
                    name: s.name,
                    description: s.description,
                    load_state: s.load_state,
                    active_state: s.active_state,
                    sub_state: s.sub_state,
                    enabled: false,
                })
                .collect(),
            service_manager_available: resp.service_manager_available || resp.systemd_available,
            manager_name: resp.manager_name,
        })
    }

    pub fn manage_service(
        &self,
        service_name: String,
        action: FfiServiceAction,
    ) -> Result<FfiActionResult, FfiError> {
        let proto_action = map_service_action(action)?;
        let req = ManageServiceRequest {
            service_name,
            action: proto_action as i32,
        };
        let resp: ManageServiceResponse = self.rpc(Opcode::SystemManageService, &req)?;
        Ok(FfiActionResult {
            success: resp.success,
            message: resp.message,
            details_json: String::new(),
        })
    }

    pub fn list_packages(&self, filter: String) -> Result<FfiPackageListResult, FfiError> {
        let resp: ListPackagesResponse =
            self.rpc(Opcode::PackageList, &ListPackagesRequest { filter })?;
        Ok(FfiPackageListResult {
            packages: resp
                .packages
                .into_iter()
                .map(|p| FfiPackageInfo {
                    name: p.name,
                    version: p.version,
                    architecture: p.architecture,
                    description: p.description,
                    installed: true,
                })
                .collect(),
            package_manager_available: resp.package_manager_available,
            manager_name: resp.manager_name,
        })
    }

    /// Installs the host packages the active OS image declares.
    ///
    /// `app_ids` restricts the work; an empty list reconciles every declared
    /// app. The host installs whatever is missing and reports one result per
    /// app, so a single unavailable package does not hide the rest.
    pub fn ensure_apps(&self, app_ids: Vec<String>) -> Result<FfiEnsureAppsResponse, FfiError> {
        let resp: EnsureAppsResponse = self.rpc_with_timeout(
            Opcode::EnsureApps,
            &EnsureAppsRequest { app_ids },
            APP_PROVISION_TIMEOUT,
        )?;
        let installed = resp
            .results
            .iter()
            .filter(|result| result.status == "installed")
            .count() as u32;
        Ok(FfiEnsureAppsResponse {
            success: resp.success,
            message: resp.message,
            results: resp
                .results
                .into_iter()
                .map(|result| FfiAppProvisionResult {
                    app_id: result.app_id,
                    package_name: result.package_name,
                    status: result.status,
                    message: result.message,
                })
                .collect(),
            manager_name: resp.manager_name,
            installed,
        })
    }

    pub fn install_packages(
        &self,
        package_names: Vec<String>,
    ) -> Result<FfiActionResult, FfiError> {
        let resp = self.install_packages_detailed(package_names)?;
        let details_json = serde_json::json!({
            "installed_packages": resp.installed_packages,
            "failed_packages": resp.failed_packages,
        })
        .to_string();
        Ok(FfiActionResult {
            success: resp.success,
            message: resp.message,
            details_json,
        })
    }

    pub fn install_packages_detailed(
        &self,
        package_names: Vec<String>,
    ) -> Result<FfiInstallPackagesResponse, FfiError> {
        let resp: InstallPackagesResponse = self.rpc(
            Opcode::PackageInstall,
            &InstallPackagesRequest { package_names },
        )?;
        Ok(FfiInstallPackagesResponse {
            success: resp.success,
            message: resp.message,
            installed_packages: resp.installed_packages,
            failed_packages: resp.failed_packages,
            app_results: resp
                .app_results
                .into_iter()
                .map(|result| FfiPackageAppResult {
                    status: result.status().into(),
                    package_name: result.package_name,
                    app_ids: result.app_ids,
                })
                .collect(),
        })
    }

    pub fn remove_packages(&self, package_names: Vec<String>) -> Result<FfiActionResult, FfiError> {
        let resp: RemovePackagesResponse = self.rpc(
            Opcode::PackageRemove,
            &RemovePackagesRequest { package_names },
        )?;
        let details_json = serde_json::json!({
            "removed_packages": resp.removed_packages,
            "failed_packages": resp.failed_packages,
        })
        .to_string();
        Ok(FfiActionResult {
            success: resp.success,
            message: resp.message,
            details_json,
        })
    }

    // -------------------------------------------------------------------------
    // Kairo Core Userspace, Config, Audit & Auth
    // -------------------------------------------------------------------------

    pub fn get_os_image(
        &self,
        if_none_match_revision: String,
    ) -> Result<FfiGetOsImageResult, FfiError> {
        let resp: GetOsImageResponse = self.rpc(
            Opcode::GetOsImage,
            &GetOsImageRequest {
                if_none_match_revision,
                ..Default::default()
            },
        )?;
        Ok(FfiGetOsImageResult {
            unchanged: resp.unchanged,
            snapshot: resp.snapshot.map(Into::into),
        })
    }

    pub fn check_os_image_update(
        &self,
        image_id: String,
        client_version_code: u64,
        manifest_url: String,
    ) -> Result<FfiOsImageUpdateCheck, FfiError> {
        let resp: CheckOsImageUpdateResponse = self.rpc(
            Opcode::CheckOsImageUpdate,
            &CheckOsImageUpdateRequest {
                image_id,
                client_version_code,
                manifest_url,
            },
        )?;
        Ok(resp.into())
    }

    pub fn apply_os_image_update(
        &self,
        image_id: String,
        expected_active_manifest_digest: String,
        candidate_manifest_digest: String,
        manifest_url: String,
        custom_image_json: String,
    ) -> Result<FfiOsImageApplyResult, FfiError> {
        let resp: ApplyOsImageUpdateResponse = self.rpc(
            Opcode::ApplyOsImageUpdate,
            &ApplyOsImageUpdateRequest {
                image_id,
                expected_active_manifest_digest,
                candidate_manifest_digest,
                manifest_url,
                custom_image_json,
            },
        )?;
        Ok(resp.into())
    }

    pub fn core_status(&self) -> Result<FfiCoreStatus, FfiError> {
        let resp: CoreStatusResponse = self.rpc(Opcode::CoreStatus, &CoreStatusRequest {})?;
        Ok(FfiCoreStatus {
            userspace_initialized: resp.userspace_initialized,
            managed_root: resp.managed_root,
            managed_packages_count: resp.managed_packages_count,
            managed_services_count: resp.managed_services_count,
            audit_events_count: resp.audit_events_count,
            config_applied_version: resp.config_applied_version,
        })
    }

    pub fn core_config_apply(&self, document_json: String) -> Result<FfiActionResult, FfiError> {
        let resp: CoreConfigResponse = self.rpc(
            Opcode::CoreConfigApply,
            &CoreConfigRequest { document_json },
        )?;
        Ok(FfiActionResult {
            success: resp.success,
            message: resp.message,
            details_json: resp.report_json,
        })
    }

    pub fn core_config_drift(&self, document_json: String) -> Result<FfiActionResult, FfiError> {
        let resp: CoreConfigResponse = self.rpc(
            Opcode::CoreConfigDrift,
            &CoreConfigRequest { document_json },
        )?;
        Ok(FfiActionResult {
            success: resp.success,
            message: resp.message,
            details_json: resp.report_json,
        })
    }

    pub fn core_managed_packages(&self) -> Result<String, FfiError> {
        let resp: CoreManagedPackagesResponse =
            self.rpc(Opcode::CoreManagedPackages, &CoreManagedPackagesRequest {})?;
        Ok(resp.packages_json)
    }

    pub fn core_managed_services(&self) -> Result<String, FfiError> {
        let resp: CoreManagedServicesResponse =
            self.rpc(Opcode::CoreManagedServices, &CoreManagedServicesRequest {})?;
        Ok(resp.services_json)
    }

    pub fn core_managed_service_action(
        &self,
        service_name: String,
        action: FfiServiceAction,
    ) -> Result<FfiActionResult, FfiError> {
        let proto_action = map_service_action(action)?;
        let req = CoreManagedServiceActionRequest {
            service_name,
            action: proto_action as i32,
        };
        let resp: CoreManagedServiceActionResponse =
            self.rpc(Opcode::CoreManagedServiceAction, &req)?;
        Ok(FfiActionResult {
            success: resp.success,
            message: resp.message,
            details_json: String::new(),
        })
    }

    pub fn core_audit_list(&self, limit: u32) -> Result<String, FfiError> {
        let resp: CoreAuditListResponse =
            self.rpc(Opcode::CoreAuditList, &CoreAuditListRequest { limit })?;
        Ok(resp.events_json)
    }

    pub fn auth_issue_token(
        &self,
        label: String,
        ttl_seconds: u64,
    ) -> Result<FfiIssuedToken, FfiError> {
        let resp: AuthIssueTokenResponse = self.rpc(
            Opcode::AuthIssueToken,
            &AuthIssueTokenRequest { label, ttl_seconds },
        )?;
        Ok(FfiIssuedToken {
            token: resp.token,
            token_id: resp.token_id,
            expires_at_unix: resp.expires_at_unix,
        })
    }

    pub fn auth_revoke_token(&self, token_id: String) -> Result<bool, FfiError> {
        let resp: AuthRevokeTokenResponse = self.rpc(
            Opcode::AuthRevokeToken,
            &AuthRevokeTokenRequest { token_id },
        )?;
        Ok(resp.revoked)
    }

    // -------------------------------------------------------------------------
    // Notifications & Media
    // -------------------------------------------------------------------------

    pub fn list_notifications(&self) -> Result<Vec<FfiNotificationInfo>, FfiError> {
        let resp: ListNotificationsResponse =
            self.rpc(Opcode::NotificationList, &ListNotificationsRequest {})?;
        Ok(resp
            .notifications
            .into_iter()
            .map(|n| FfiNotificationInfo {
                id: n.id,
                app_name: n.app_name,
                summary: n.title,
                body: n.body,
                urgency: match NotificationUrgency::try_from(n.urgency)
                    .unwrap_or(NotificationUrgency::Normal)
                {
                    NotificationUrgency::Low => "low",
                    NotificationUrgency::Normal => "normal",
                    NotificationUrgency::Critical => "critical",
                }
                .to_string(),
            })
            .collect())
    }

    pub fn close_notification(&self, id: String) -> Result<bool, FfiError> {
        let resp: CloseNotificationResponse =
            self.rpc(Opcode::NotificationClose, &CloseNotificationRequest { id })?;
        Ok(resp.success)
    }

    pub fn invoke_notification_action(
        &self,
        id: String,
        action_key: String,
    ) -> Result<bool, FfiError> {
        let resp: InvokeNotificationActionResponse = self.rpc(
            Opcode::NotificationAction,
            &InvokeNotificationActionRequest { id, action_key },
        )?;
        Ok(resp.success)
    }

    pub fn list_media_players(&self) -> Result<Vec<FfiMediaPlayerInfo>, FfiError> {
        let resp: ListMediaPlayersResponse =
            self.rpc(Opcode::MediaGetPlayers, &ListMediaPlayersRequest {})?;
        Ok(resp.players.into_iter().map(map_media_player).collect())
    }

    pub fn media_control(
        &self,
        player_id: String,
        action: String,
        seek_offset_us: i64,
        volume: f64,
    ) -> Result<FfiActionResult, FfiError> {
        let proto_action = match action.to_ascii_lowercase().as_str() {
            "play" => MediaControlAction::Play,
            "pause" => MediaControlAction::Pause,
            "play_pause" | "toggle" => MediaControlAction::PlayPause,
            "next" => MediaControlAction::Next,
            "previous" | "prev" => MediaControlAction::Previous,
            "stop" => MediaControlAction::Stop,
            "seek" => MediaControlAction::Seek,
            "volume" | "set_volume" => MediaControlAction::SetVolume,
            other => {
                return Err(FfiError::InvalidConfig {
                    msg: format!("unsupported media control action '{other}'"),
                });
            }
        };
        let req = MediaControlRequest {
            player_id,
            action: proto_action as i32,
            seek_offset_us,
            volume,
        };
        let resp: MediaControlResponse = self.rpc(Opcode::MediaControl, &req)?;
        Ok(FfiActionResult {
            success: resp.success,
            message: resp.message,
            details_json: String::new(),
        })
    }
}

impl KairoClient {
    fn send_oneway<Req: ProstMessage>(&self, opcode: Opcode, req: &Req) -> Result<(), FfiError> {
        let request_id = self.next_request_id.fetch_add(1, Ordering::Relaxed);
        let mut buf = Vec::new();
        req.encode(&mut buf).map_err(|e| FfiError::ProtocolError {
            msg: format!("protobuf encode error: {e}"),
        })?;
        let msg =
            KairoMessage::with_opcode(MessageKind::Request, opcode, request_id, Bytes::from(buf));
        let encoded = msg.encode().map_err(|e| FfiError::ProtocolError {
            msg: format!("frame encode error: {e}"),
        })?;

        let out_tx = {
            let guard = self.connection.lock().map_err(|_| FfiError::NotConnected)?;
            let conn = guard.as_ref().ok_or(FfiError::NotConnected)?;
            if !conn.connected.load(Ordering::SeqCst) {
                return Err(FfiError::NotConnected);
            }
            conn.out_tx.clone()
        };

        self.runtime.block_on(async {
            out_tx
                .send(ws_binary(encoded))
                .await
                .map_err(|_| FfiError::ConnectionFailed {
                    msg: "session writer channel closed".to_string(),
                })
        })
    }

    fn rpc<Req: ProstMessage, Resp: ProstMessage + Default>(
        &self,
        opcode: Opcode,
        req: &Req,
    ) -> Result<Resp, FfiError> {
        self.rpc_with_timeout(opcode, req, DEFAULT_RPC_TIMEOUT)
    }

    fn rpc_with_timeout<Req: ProstMessage, Resp: ProstMessage + Default>(
        &self,
        opcode: Opcode,
        req: &Req,
        timeout: Duration,
    ) -> Result<Resp, FfiError> {
        let request_id = self.next_request_id.fetch_add(1, Ordering::Relaxed);
        let mut buf = Vec::new();
        req.encode(&mut buf).map_err(|e| FfiError::ProtocolError {
            msg: format!("protobuf encode error: {e}"),
        })?;
        let msg =
            KairoMessage::with_opcode(MessageKind::Request, opcode, request_id, Bytes::from(buf));
        let encoded = msg.encode().map_err(|e| FfiError::ProtocolError {
            msg: format!("frame encode error: {e}"),
        })?;

        let (out_tx, pending) = {
            let guard = self.connection.lock().map_err(|_| FfiError::NotConnected)?;
            let conn = guard.as_ref().ok_or(FfiError::NotConnected)?;
            if !conn.connected.load(Ordering::SeqCst) {
                return Err(FfiError::NotConnected);
            }
            (conn.out_tx.clone(), Arc::clone(&conn.pending))
        };

        let response = self.runtime.block_on(async {
            let (tx, rx) = oneshot::channel::<KairoMessage>();
            {
                let mut map = pending.lock().await;
                map.insert(request_id, tx);
            }

            if out_tx.send(ws_binary(encoded)).await.is_err() {
                let mut map = pending.lock().await;
                map.remove(&request_id);
                return Err(FfiError::ConnectionFailed {
                    msg: "session writer channel closed".to_string(),
                });
            }

            let res = tokio::time::timeout(timeout, rx).await;
            match res {
                Ok(Ok(reply)) => Ok(reply),
                Ok(Err(_)) => Err(FfiError::ConnectionFailed {
                    msg: "connection closed while waiting for response".to_string(),
                }),
                Err(_) => {
                    let mut map = pending.lock().await;
                    map.remove(&request_id);
                    Err(FfiError::Timeout {
                        msg: format!("RPC {opcode:?} timed out"),
                    })
                }
            }
        })?;

        if response.kind == MessageKind::Error {
            let err =
                KairoError::decode(response.payload).map_err(|e| FfiError::ProtocolError {
                    msg: format!("failed to decode remote error: {e}"),
                })?;
            return Err(FfiError::RemoteError { msg: err.message });
        }

        Resp::decode(response.payload).map_err(|e| FfiError::ProtocolError {
            msg: format!("failed to decode response for {opcode:?}: {e}"),
        })
    }
}

async fn connect_and_handshake(
    url: &str,
    trust_mode: &crate::types::FfiTlsTrustMode,
    auth_token: &str,
    client_id: &str,
    prefer_h264: bool,
    timeout: Duration,
) -> Result<(BoxedWsStream, FfiHandshakeInfo), FfiError> {
    let mut ws = connect_websocket(url, trust_mode, timeout).await?;

    let mut capabilities = vec!["touch.v1".to_string(), "ime.v1".to_string()];
    if prefer_h264 {
        capabilities.push("video:h264".to_string());
    }

    let now_unix = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);

    let init = HandshakeInit {
        protocol_version: 1,
        client_id: if client_id.trim().is_empty() {
            "kairo-android".to_string()
        } else {
            client_id.trim().to_string()
        },
        auth_token: auth_token.to_string(),
        timestamp: now_unix,
        capabilities,
    };

    let mut buf = Vec::new();
    init.encode(&mut buf).map_err(|e| FfiError::ProtocolError {
        msg: format!("failed to encode HandshakeInit: {e}"),
    })?;
    let init_msg = KairoMessage::new(MessageKind::HandshakeInit, 0, Bytes::from(buf));
    let encoded = init_msg.encode().map_err(|e| FfiError::ProtocolError {
        msg: format!("failed to encode HandshakeInit frame: {e}"),
    })?;

    ws.send(ws_binary(encoded))
        .await
        .map_err(|e| FfiError::ConnectionFailed {
            msg: format!("failed to send HandshakeInit: {e}"),
        })?;

    let frame = tokio::time::timeout(timeout, ws.next())
        .await
        .map_err(|_| FfiError::Timeout {
            msg: "handshake acknowledgement timed out".to_string(),
        })?
        .ok_or_else(FfiError::connection_closed_handshake)?
        .map_err(|e| FfiError::ConnectionFailed {
            msg: format!("handshake receive error: {e}"),
        })?;

    let raw = match frame {
        WsMessage::Binary(b) => b,
        other => {
            return Err(FfiError::ProtocolError {
                msg: format!("expected binary handshake ack, got {other:?}"),
            });
        }
    };

    let ack_msg = KairoMessage::decode(raw).map_err(|e| FfiError::ProtocolError {
        msg: format!("invalid handshake ack frame: {e}"),
    })?;
    if ack_msg.kind != MessageKind::HandshakeAck {
        return Err(FfiError::ProtocolError {
            msg: format!("expected HandshakeAck, got {:?}", ack_msg.kind),
        });
    }

    let ack = HandshakeAck::decode(ack_msg.payload).map_err(|e| FfiError::ProtocolError {
        msg: format!("invalid HandshakeAck payload: {e}"),
    })?;
    if !ack.authenticated {
        return Err(FfiError::AuthenticationFailed {
            msg: if ack.error_message.is_empty() {
                "authentication rejected by agent".to_string()
            } else {
                ack.error_message
            },
        });
    }

    let system_profile = ack.system_profile.map(map_system_profile);
    let info = FfiHandshakeInfo {
        agent_id: ack.agent_id,
        session_id: ack.session_id,
        capabilities: ack.capabilities,
        system_profile,
    };

    Ok((ws, info))
}

trait HandshakeErrorExt {
    fn connection_closed_handshake() -> FfiError;
}

impl HandshakeErrorExt for FfiError {
    fn connection_closed_handshake() -> FfiError {
        FfiError::ConnectionFailed {
            msg: "server closed connection before HandshakeAck".to_string(),
        }
    }
}

async fn handle_incoming_event(
    msg: KairoMessage,
    jitter_ref: &Arc<StdMutex<SurfaceJitterTracker>>,
    last_kf_recovery: &mut HashMap<String, Instant>,
    out_tx: &mpsc::Sender<WsMessage>,
    events_ref: &Arc<StdMutex<VecDeque<FfiClientEvent>>>,
    listener_ref: &Arc<StdMutex<Option<Arc<dyn KairoEventListener>>>>,
) {
    let opcode = msg.opcode();
    match opcode {
        Opcode::SurfaceFrame => {
            let Ok(frame) = SurfaceFrame::decode(msg.payload) else {
                return;
            };
            let decision = jitter_ref
                .lock()
                .ok()
                .map(|mut tracker| {
                    tracker.evaluate_frame(
                        &frame.surface_id,
                        &frame.codec,
                        frame.sequence,
                        frame.is_keyframe,
                    )
                })
                .unwrap_or(FrameAcceptDecision::Deliver);

            match decision {
                FrameAcceptDecision::Deliver => {
                    dispatch_event(
                        FfiClientEvent::SurfaceFrame {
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
                            geometry_revision: frame.geometry_revision,
                        },
                        events_ref,
                        listener_ref,
                    );
                }
                FrameAcceptDecision::DropUntilKeyframeAndRecover => {
                    let now = Instant::now();
                    let should_request = last_kf_recovery
                        .get(&frame.surface_id)
                        .is_none_or(|prev| now.duration_since(*prev) >= KEYFRAME_RECOVERY_THROTTLE);
                    if should_request {
                        last_kf_recovery.insert(frame.surface_id.clone(), now);
                        let req = RequestKeyframeRequest {
                            surface_id: frame.surface_id.clone(),
                        };
                        let mut buf = Vec::new();
                        if req.encode(&mut buf).is_ok() {
                            let kf_msg = KairoMessage::with_opcode(
                                MessageKind::Request,
                                Opcode::SurfaceRequestKeyframe,
                                0,
                                Bytes::from(buf),
                            );
                            if let Ok(encoded) = kf_msg.encode() {
                                let _ = out_tx.try_send(ws_binary(encoded));
                            }
                        }
                        dispatch_event(
                            FfiClientEvent::KeyframeRequested {
                                surface_id: frame.surface_id.clone(),
                            },
                            events_ref,
                            listener_ref,
                        );
                    }
                }
            }
        }
        Opcode::SurfaceLifecycle => {
            if let Ok(ev) = SurfaceLifecycleEvent::decode(msg.payload) {
                if ev.state == "closed" || ev.state == "destroyed" {
                    last_kf_recovery.remove(&ev.surface_id);
                    if let Ok(mut tracker) = jitter_ref.lock() {
                        tracker.reset_surface(&ev.surface_id);
                    }
                }
                dispatch_event(
                    FfiClientEvent::SurfaceLifecycle {
                        surface_id: ev.surface_id,
                        state: ev.state,
                        title: ev.title,
                        x: ev.x,
                        y: ev.y,
                        width: ev.width,
                        height: ev.height,
                        parent_id: ev.parent_id,
                        is_transient: ev.is_transient,
                        app_id: ev.app_id,
                        launch_id: ev.launch_id,
                        geometry_revision: ev.geometry_revision,
                    },
                    events_ref,
                    listener_ref,
                );
            }
        }
        Opcode::TerminalOutput => {
            if let Ok(ev) = PtyOutput::decode(msg.payload) {
                dispatch_event(
                    FfiClientEvent::TerminalOutput {
                        pty_id: ev.pty_id,
                        data: ev.data,
                    },
                    events_ref,
                    listener_ref,
                );
            }
        }
        Opcode::OsImageChanged => {
            if let Ok(event) = OsImageChangedEvent::decode(msg.payload) {
                dispatch_event(
                    FfiClientEvent::OsImageChanged {
                        event: event.into(),
                    },
                    events_ref,
                    listener_ref,
                );
            }
        }
        Opcode::NotificationEvent => {
            if let Ok(ev) = NotificationEvent::decode(msg.payload) {
                if let Some(n) = ev.notification {
                    dispatch_event(
                        FfiClientEvent::Notification {
                            id: n.id,
                            app_name: n.app_name,
                            summary: n.title,
                            body: n.body,
                        },
                        events_ref,
                        listener_ref,
                    );
                }
            }
        }
        Opcode::MediaStateEvent => {
            if let Ok(ev) = MediaStateChangeEvent::decode(msg.payload) {
                if let Some(p) = ev.player {
                    let mapped = map_media_player(p);
                    dispatch_event(
                        FfiClientEvent::MediaState {
                            player_id: mapped.player_id,
                            player_name: mapped.player_name,
                            status: mapped.status,
                            title: mapped.title,
                            artist: mapped.artist,
                            album: mapped.album,
                        },
                        events_ref,
                        listener_ref,
                    );
                }
            }
        }
        _ => {}
    }
}

fn dispatch_event(
    event: FfiClientEvent,
    events_ref: &Arc<StdMutex<VecDeque<FfiClientEvent>>>,
    listener_ref: &Arc<StdMutex<Option<Arc<dyn KairoEventListener>>>>,
) {
    let listener = listener_ref.lock().ok().and_then(|g| g.clone());
    if let Some(cb) = listener {
        cb.on_event(event);
    } else if let Ok(mut q) = events_ref.lock() {
        while q.len() >= MAX_EVENT_QUEUE_LEN {
            let _ = q.pop_front();
        }
        q.push_back(event);
    }
}

fn map_fs_scope(scope: FfiFsScope) -> FsTarget {
    match scope {
        FfiFsScope::Session => FsTarget::Session,
        FfiFsScope::Managed => FsTarget::Managed,
        FfiFsScope::Host => FsTarget::Host,
    }
}

fn map_service_action(action: FfiServiceAction) -> Result<ServiceAction, FfiError> {
    match action {
        FfiServiceAction::Start => Ok(ServiceAction::Start),
        FfiServiceAction::Stop => Ok(ServiceAction::Stop),
        FfiServiceAction::Restart => Ok(ServiceAction::Restart),
        FfiServiceAction::Enable | FfiServiceAction::Disable => Err(FfiError::InvalidConfig {
            msg: "service enable/disable is not supported in protocol v1".to_string(),
        }),
    }
}

fn map_media_player(p: kairo_protocol::v1::MediaPlayerInfo) -> FfiMediaPlayerInfo {
    let status =
        match PlaybackState::try_from(p.playback_state).unwrap_or(PlaybackState::Unknown) {
            PlaybackState::Playing => "playing",
            PlaybackState::Paused => "paused",
            PlaybackState::Stopped => "stopped",
            PlaybackState::Unknown => "unknown",
        }
        .to_string();
    let track = p.track.unwrap_or_default();
    FfiMediaPlayerInfo {
        player_id: p.player_id,
        player_name: p.name,
        status,
        title: track.title,
        artist: track.artist,
        album: track.album,
    }
}

fn map_system_profile(p: SystemProfile) -> FfiSystemProfile {
    let os_family = match OsFamily::try_from(p.os_family).unwrap_or(OsFamily::Unknown) {
        OsFamily::Linux => "linux",
        OsFamily::Windows => "windows",
        OsFamily::Macos => "macos",
        OsFamily::Unknown => "unknown",
    }
    .to_string();

    let architecture =
        match Architecture::try_from(p.architecture).unwrap_or(Architecture::Unknown) {
            Architecture::X8664 => "x86_64",
            Architecture::Aarch64 => "aarch64",
            Architecture::X86 => "x86",
            Architecture::Arm => "arm",
            Architecture::Riscv64 => "riscv64",
            Architecture::Unknown => "unknown",
        }
        .to_string();

    let display_server =
        match DisplayServer::try_from(p.display_server).unwrap_or(DisplayServer::None) {
            DisplayServer::X11 => "x11",
            DisplayServer::Wayland => "wayland",
            DisplayServer::Both => "x11+wayland",
            DisplayServer::None => "none",
        }
        .to_string();

    let package_manager = p
        .package_managers
        .iter()
        .find(|m| m.is_usable)
        .map(|m| m.name.clone())
        .or_else(|| p.package_managers.first().map(|m| m.name.clone()))
        .unwrap_or_else(|| "none".to_string());

    let service_manager = match kairo_protocol::v1::InitSystem::try_from(p.init_system)
        .unwrap_or(kairo_protocol::v1::InitSystem::Unknown)
    {
        kairo_protocol::v1::InitSystem::Systemd => "systemd",
        kairo_protocol::v1::InitSystem::Openrc => "openrc",
        kairo_protocol::v1::InitSystem::Runit => "runit",
        kairo_protocol::v1::InitSystem::Sysvinit => "sysvinit",
        kairo_protocol::v1::InitSystem::Launchd => "launchd",
        kairo_protocol::v1::InitSystem::Winsvc => "winsvc",
        kairo_protocol::v1::InitSystem::Upstart => "upstart",
        kairo_protocol::v1::InitSystem::Unknown => "unknown",
    }
    .to_string();

    FfiSystemProfile {
        os_name: p.os_pretty_name.if_empty(&p.os_name),
        os_family,
        distro: p.os_id,
        architecture,
        cpu_cores: p.cpu_cores,
        memory_total_bytes: p.memory_total_bytes,
        display_server,
        display_backends: p.display_backends,
        video_encoders: p.video_encoders,
        audio_backends: p.audio_backends,
        package_manager,
        service_manager,
        dbus_session_available: p.dbus_session_available,
        has_hardware_encoder: p.gpu.is_some_and(|g| g.has_hardware_encoder),
        shell_program: p.shell_program,
        app_format: p.app_format,
        supported_os_apis: p.supported_os_apis,
    }
}

trait StrFallback {
    fn if_empty(self, fallback: &str) -> String;
}

impl StrFallback for String {
    fn if_empty(self, fallback: &str) -> String {
        if self.trim().is_empty() {
            fallback.to_string()
        } else {
            self
        }
    }
}
