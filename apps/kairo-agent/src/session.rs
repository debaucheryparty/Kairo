use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use futures_util::{SinkExt, StreamExt};
use kairo_bridge::PlatformBridge;
use kairo_common::KairoId;
use kairo_core::{
    AuthContext, ConfigDocument, CoreConfig, CoreError, EntryKind, ExecutionTarget, FsScope,
    KairoCore, load_state,
};
use kairo_discovery;
use kairo_protocol::v1::{
    AppListScope, AppProvisionResult, AttachPtyRequest, AttachPtyResponse, AuthIssueTokenRequest,
    AuthIssueTokenResponse, AuthRevokeTokenRequest, AuthRevokeTokenResponse,
    CloseNotificationRequest, CloseNotificationResponse, ClosePtyRequest, CloseSurfaceRequest,
    CloseSurfaceResponse, ConfigureSurfaceRequest, ConfigureSurfaceResponse, ContainerAction,
    ContainerLogsRequest, CoreAuditListRequest, CoreAuditListResponse, CoreConfigRequest,
    CoreConfigResponse, CoreManagedPackagesRequest, CoreManagedPackagesResponse,
    CoreManagedServiceActionRequest, CoreManagedServiceActionResponse, CoreManagedServicesRequest,
    CoreManagedServicesResponse, CoreStatusRequest, CoreStatusResponse, CreatePtyRequest,
    CreatePtyResponse, DeleteFileRequest, DeleteFileResponse, EnsureAppsRequest,
    EnsureAppsResponse, ErrorCode, FileEntry, FileType, FocusSurfaceRequest, FocusSurfaceResponse,
    FsTarget, GetGpuInfoRequest, GetMetricsRequest, GetMetricsResponse, HandshakeAck,
    HandshakeInit, InstallPackagesRequest, InstallPackagesResponse,
    InvokeNotificationActionRequest, InvokeNotificationActionResponse, KairoError,
    KillProcessRequest, LaunchAppRequest, ListAppsRequest, ListAppsResponse, ListContainersRequest,
    ListDirectoryRequest, ListDirectoryResponse, ListNotificationsResponse, ListPackagesRequest,
    ListPackagesResponse, ListProcessesRequest, ListProcessesResponse, ListPtysRequest,
    ListPtysResponse, ListServicesRequest, ListServicesResponse, ListSurfacesRequest,
    ListSurfacesResponse, ManageContainerRequest, ManageServiceRequest, ManageServiceResponse,
    MediaControlRequest, MediaControlResponse, PtyInput, PtyOutput, ReadFileRequest,
    ReadFileResponse, RemovePackagesRequest, RemovePackagesResponse, RequestKeyframeRequest,
    ResizePtyRequest, ServiceAction, SnapshotSurfaceRequest, SnapshotSurfaceResponse,
    StartGpuStreamRequest, StopGpuStreamRequest, StopGpuStreamResponse, SurfaceInputEvent,
    WatchRequest, WatchResponse, WriteFileRequest, WriteFileResponse,
};
use kairo_protocol::{KairoMessage, MessageKind, Opcode, ProtocolError};
use prost::Message as ProstMessage;
use thiserror::Error;
use tokio::sync::{Mutex, Notify, mpsc};
use tokio::time::timeout;
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::Message as WsMessage;
use tokio_tungstenite::tungstenite::protocol::CloseFrame;
use tokio_tungstenite::tungstenite::protocol::frame::coding::CloseCode;
use tracing::{Instrument, debug, error, info, warn};

use crate::app_catalog::AppCatalog;
use crate::app_manager::{AppError, AppManager};
use crate::auth::{ActorPrincipal, TokenManager};
use crate::config::AgentConfig;
use crate::gpu::{GpuError, GpuManager};
use crate::gui::StreamCodec;
use crate::gui::encoder::SurfaceFrameQueue;
use crate::media::MediaManager;
use crate::metrics::MetricsCollector;
use crate::notification::NotificationManager;
use crate::process::ProcessManager;
use crate::pty::{PtyError, PtyManager};
use crate::system::{SystemError, SystemManager};

const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);

/// Maximum time an authenticated session may go without receiving a single
/// client frame before the agent closes it.
///
/// Without this bound, a client that completes the WebSocket handshake and
/// then goes silent (no reads, no frames, no close) keeps a spawned session
/// task, its writer task, event subscriptions and the underlying socket alive
/// forever. On a small VPS a handful of such half-dead clients is enough to
/// exhaust memory and file descriptors, so we reclaim the session after a
/// generous idle window that no healthy client would hit (pings, responses and
/// all real traffic reset the window).
const SESSION_IDLE_TIMEOUT: Duration = Duration::from_secs(90);

#[derive(Debug, Error)]
pub enum SessionError {
    #[error("handshake timed out")]
    HandshakeTimeout,

    #[error("authentication failed")]
    AuthenticationFailed,

    #[error("connection closed: {0}")]
    ConnectionClosed(String),

    #[error("protocol error: {0}")]
    Protocol(#[from] ProtocolError),

    #[error("protobuf decode failed: {0}")]
    ProtobufDecode(#[from] prost::DecodeError),

    #[error("protobuf encode failed: {0}")]
    ProtobufEncode(#[from] prost::EncodeError),

    #[error("pty error: {0}")]
    Pty(#[from] PtyError),

    #[error("system error: {0}")]
    System(#[from] SystemError),

    #[error("gpu error: {0}")]
    Gpu(#[from] GpuError),

    #[error("unexpected message kind: expected {expected:?}, got {actual:?}")]
    UnexpectedKind {
        expected: MessageKind,
        actual: MessageKind,
    },

    #[error("version mismatch: expected {expected}, got {actual}")]
    VersionMismatch { expected: u32, actual: u32 },
}

impl SessionError {
    /// Coarse failure category used for log filtering and alert routing.
    #[must_use]
    pub fn classification(&self) -> &'static str {
        match self {
            Self::AuthenticationFailed => "auth",
            Self::ConnectionClosed(_) | Self::HandshakeTimeout => "transport",
            Self::Protocol(_)
            | Self::ProtobufDecode(_)
            | Self::ProtobufEncode(_)
            | Self::UnexpectedKind { .. }
            | Self::VersionMismatch { .. } => "protocol",
            Self::Pty(_) | Self::System(_) | Self::Gpu(_) => "backend",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionState {
    Authenticating,
    Ready,
    Terminated,
}

struct ActiveWatcher {
    _watcher: notify::RecommendedWatcher,
    abort_handle: tokio::task::AbortHandle,
}

impl Drop for ActiveWatcher {
    fn drop(&mut self) {
        self.abort_handle.abort();
    }
}

pub struct Session {
    session_id: KairoId,
    config: Arc<AgentConfig>,
    tokens: Arc<TokenManager>,
    authenticated_actor: String,
    principal: ActorPrincipal,
    state: SessionState,
    pty: Arc<PtyManager>,
    pty_streams: HashMap<String, tokio::task::AbortHandle>,
    metrics: Arc<MetricsCollector>,
    process: Arc<ProcessManager>,
    system: Arc<SystemManager>,
    bridge: Arc<PlatformBridge>,
    core: Arc<KairoCore>,
    app: Arc<AppManager>,
    gpu: Arc<GpuManager>,
    media: Arc<MediaManager>,
    notification: Arc<NotificationManager>,
    watcher: Option<ActiveWatcher>,
}

impl Drop for Session {
    fn drop(&mut self) {
        for stream in self.pty_streams.values() {
            stream.abort();
        }
        if self.state == SessionState::Ready {
            self.pty.close_session(&self.principal);
        }
    }
}

impl Session {
    #[must_use]
    pub fn with_pty(config: Arc<AgentConfig>, pty: Arc<PtyManager>) -> Self {
        let app = Arc::new(AppManager::from_preference(config.gui_backend));
        Self::with_components(
            config,
            pty,
            app,
            Arc::new(GpuManager::new()),
            Arc::new(MediaManager::new()),
            Arc::new(NotificationManager::new()),
        )
    }

    #[must_use]
    pub fn with_components(
        config: Arc<AgentConfig>,
        pty: Arc<PtyManager>,
        app: Arc<AppManager>,
        gpu: Arc<GpuManager>,
        media: Arc<MediaManager>,
        notification: Arc<NotificationManager>,
    ) -> Self {
        let profile = kairo_discovery::discover();
        let bridge = Arc::new(PlatformBridge::from_profile(&profile));
        let core = Arc::new(KairoCore::new(
            bridge.clone(),
            profile,
            CoreConfig {
                data_dir: config.data_dir.clone(),
                audit_capacity: 1000,
            },
        ));
        Self::with_core(config, core, pty, app, gpu, media, notification)
    }

    /// Builds a session around an externally owned core so that all sessions
    /// of one agent process share the same managed state and supervisor.
    #[must_use]
    pub fn with_core(
        config: Arc<AgentConfig>,
        core: Arc<KairoCore>,
        pty: Arc<PtyManager>,
        app: Arc<AppManager>,
        gpu: Arc<GpuManager>,
        media: Arc<MediaManager>,
        notification: Arc<NotificationManager>,
    ) -> Self {
        let tokens = Arc::new(TokenManager::new(config.auth_token.clone(), config.no_auth));
        Self::with_core_and_tokens(config, tokens, core, pty, app, gpu, media, notification)
    }

    #[must_use]
    pub fn with_core_and_tokens(
        config: Arc<AgentConfig>,
        tokens: Arc<TokenManager>,
        core: Arc<KairoCore>,
        pty: Arc<PtyManager>,
        app: Arc<AppManager>,
        gpu: Arc<GpuManager>,
        media: Arc<MediaManager>,
        notification: Arc<NotificationManager>,
    ) -> Self {
        if let Ok(home) = std::env::var("HOME").or_else(|_| std::env::var("USERPROFILE")) {
            let standard_dirs = [
                "Desktop",
                "Documents",
                "Downloads",
                "Movies",
                "Music",
                "Pictures",
                "Public",
                "Code",
            ];
            for dir in standard_dirs {
                let _ = std::fs::create_dir_all(std::path::Path::new(&home).join(dir));
            }
        }
        let metrics = Arc::new(MetricsCollector::new());
        let process = Arc::new(ProcessManager::new());
        let bridge = Arc::new(PlatformBridge::from_profile(
            &core.system().profile().clone(),
        ));
        let system = Arc::new(SystemManager::with_bridge(Arc::clone(&bridge)));
        let session_id = KairoId::new();
        let authenticated_actor = session_id.to_string();
        let principal = ActorPrincipal::for_session(
            authenticated_actor.clone(),
            false,
            &session_id.to_string(),
        );
        Self {
            session_id,
            config,
            tokens,
            authenticated_actor,
            principal,
            state: SessionState::Authenticating,
            pty,
            pty_streams: HashMap::new(),
            metrics,
            process,
            system,
            bridge,
            core,
            app,
            gpu,
            media,
            notification,
            watcher: None,
        }
    }

    #[must_use]
    pub fn new(config: Arc<AgentConfig>) -> Self {
        Self::with_pty(config, Arc::new(PtyManager::new()))
    }

    #[must_use]
    pub fn session_id(&self) -> &KairoId {
        &self.session_id
    }

    #[must_use]
    pub fn state(&self) -> SessionState {
        self.state
    }

    fn auth_context(&self, confirmed: bool) -> AuthContext {
        let profile = self.core.system().profile();
        AuthContext::new(
            self.authenticated_actor.clone(),
            profile.is_elevated,
            profile.has_sudo,
        )
        .with_confirmed(confirmed)
    }

    fn map_fs_target(target: i32) -> FsScope {
        match FsTarget::try_from(target).unwrap_or(FsTarget::Session) {
            FsTarget::Session => FsScope::Session,
            FsTarget::Managed => FsScope::Managed,
            FsTarget::Host => FsScope::Host,
        }
    }

    pub async fn run<S>(&mut self, stream: WebSocketStream<S>) -> Result<(), SessionError>
    where
        S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send + 'static,
    {
        let span = tracing::info_span!("session", session_id = %self.session_id);
        self.run_inner(stream, span.clone()).instrument(span).await
    }

    async fn run_inner<S>(
        &mut self,
        mut stream: WebSocketStream<S>,
        span: tracing::Span,
    ) -> Result<(), SessionError>
    where
        S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send + 'static,
    {
        let handshake_res = timeout(HANDSHAKE_TIMEOUT, self.handle_handshake(&mut stream)).await;
        match handshake_res {
            Ok(Ok(())) => {
                self.state = SessionState::Ready;
                info!(session_id = %self.session_id, "session authenticated and ready");
            }
            Ok(Err(e)) => {
                self.state = SessionState::Terminated;
                warn!(error = %e, "handshake failed");
                let _ = stream.close(None).await;
                return Err(e);
            }
            Err(_) => {
                self.state = SessionState::Terminated;
                warn!("handshake timed out");
                let _ = stream.close(None).await;
                return Err(SessionError::HandshakeTimeout);
            }
        }

        let (mut ws_tx, mut ws_rx) = stream.split();
        let (high_tx, mut high_rx) = mpsc::channel::<WsMessage>(512);
        let frame_queue: Arc<Mutex<SurfaceFrameQueue>> =
            Arc::new(Mutex::new(SurfaceFrameQueue::new(60)));
        let frame_notify = Arc::new(Notify::new());

        let pending_frames_writer = frame_queue.clone();
        let frame_notify_writer = frame_notify.clone();

        let writer_handle = tokio::spawn(async move {
            loop {
                tokio::select! {
                    biased;
                    high_msg = high_rx.recv() => {
                        let Some(high_msg) = high_msg else { break };
                        let res = ws_tx.send(high_msg).await;
                        if res.is_err() {
                            break;
                        }
                    }
                    _ = frame_notify_writer.notified() => {
                        let next_frame = {
                            let mut lock = pending_frames_writer.lock().await;
                            lock.pop_next().map(|(_, f)| WsMessage::Binary(Bytes::from(f.payload)))
                        };

                        if let Some(frame_msg) = next_frame {
                            {
                                let lock = pending_frames_writer.lock().await;
                                if !lock.is_empty() {
                                    frame_notify_writer.notify_one();
                                }
                            }

                            let write_start = std::time::Instant::now();
                            let len = frame_msg.len();
                            let res = ws_tx.send(frame_msg).await;
                            let elapsed = write_start.elapsed();
                            if elapsed > Duration::from_millis(30) {
                                warn!("[AGENT WS_TX SLOW] ws_tx.send took {:?} for {} bytes", elapsed, len);
                            }
                            if res.is_err() {
                                break;
                            }
                        }
                    }
                    else => break,
                }
            }
        }
        .instrument(span));

        // Attach this session to the AppManager event stream
        let app_handles = self.app.attach_session(
            self.principal.clone(),
            high_tx.clone(),
            frame_queue.clone(),
            frame_notify.clone(),
        );

        let mut media_rx = self.media.subscribe();
        let high_tx_media = high_tx.clone();
        let media_handle = tokio::spawn(async move {
            while let Ok(event) = media_rx.recv().await {
                let mut buf = Vec::new();
                if event.encode(&mut buf).is_ok() {
                    let msg = KairoMessage::with_opcode(
                        MessageKind::Event,
                        Opcode::MediaStateEvent,
                        0,
                        Bytes::from(buf),
                    );
                    if let Ok(encoded) = msg.encode() {
                        let _ = high_tx_media.send(WsMessage::Binary(encoded)).await;
                    }
                }
            }
        });

        let mut notif_rx = self.notification.subscribe();
        let high_tx_notif = high_tx.clone();
        let notif_handle = tokio::spawn(async move {
            while let Ok(event) = notif_rx.recv().await {
                let mut buf = Vec::new();
                if event.encode(&mut buf).is_ok() {
                    let msg = KairoMessage::with_opcode(
                        MessageKind::Event,
                        Opcode::NotificationEvent,
                        0,
                        Bytes::from(buf),
                    );
                    if let Ok(encoded) = msg.encode() {
                        let _ = high_tx_notif.send(WsMessage::Binary(encoded)).await;
                    }
                }
            }
        });

        let mut token_changes = self.tokens.subscribe();
        let mut expiry_checks = tokio::time::interval(Duration::from_secs(1));
        let result = async {
            loop {
                if !self.tokens.is_active(&self.principal.token_id) {
                    break;
                }
                let next = tokio::select! {
                    biased;
                    _ = token_changes.changed() => continue,
                    _ = expiry_checks.tick() => continue,
                    next = ws_rx.next() => next,
                    // A silent peer held the session open forever. Bound every
                    // wait for a client frame so half-dead sockets are reclaimed.
                    _ = tokio::time::sleep(SESSION_IDLE_TIMEOUT) => {
                        warn!(
                            session_id = %self.session_id,
                            idle_secs = SESSION_IDLE_TIMEOUT.as_secs(),
                            "closing idle session after no client activity",
                        );
                        // Queue a normal Close frame so the writer flushes it
                        // (drained before other frames), then end the session.
                        let _ = high_tx
                            .send(WsMessage::Close(Some(CloseFrame {
                                code: CloseCode::Away,
                                reason: "idle timeout".into(),
                            })))
                            .await;
                        break;
                    }
                };
                let Some(msg_res) = next else { break };
                let ws_msg = msg_res.map_err(|e| SessionError::ConnectionClosed(e.to_string()))?;

                match ws_msg {
                    WsMessage::Binary(data) => {
                        self.handle_message(&high_tx, data).await?;
                    }
                    WsMessage::Close(_) => {
                        info!(session_id = %self.session_id, "client closed connection");
                        break;
                    }
                    WsMessage::Ping(payload) => {
                        let _ = high_tx.send(WsMessage::Pong(payload)).await;
                    }
                    _ => {}
                }
            }

            Ok(())
        }
        .await;

        self.state = SessionState::Terminated;
        self.watcher = None;
        for stream in self.pty_streams.drain().map(|(_, stream)| stream) {
            stream.abort();
        }
        self.pty.close_session(&self.principal);
        for h in app_handles {
            h.abort();
        }
        media_handle.abort();
        notif_handle.abort();
        drop(high_tx);
        let mut writer_handle = writer_handle;
        if timeout(Duration::from_secs(1), &mut writer_handle)
            .await
            .is_err()
        {
            writer_handle.abort();
            let _ = writer_handle.await;
        }

        result
    }

    async fn handle_handshake<S>(
        &mut self,
        stream: &mut WebSocketStream<S>,
    ) -> Result<(), SessionError>
    where
        S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send + 'static,
    {
        let ws_msg = stream
            .next()
            .await
            .ok_or_else(|| SessionError::ConnectionClosed("stream ended before handshake".into()))?
            .map_err(|e| SessionError::ConnectionClosed(e.to_string()))?;

        let data = match ws_msg {
            WsMessage::Binary(bytes) => bytes,
            other => {
                return Err(SessionError::ConnectionClosed(format!(
                    "expected binary frame, got {other:?}"
                )));
            }
        };

        let message = KairoMessage::decode(data)?;
        if message.kind != MessageKind::HandshakeInit {
            return Err(SessionError::UnexpectedKind {
                expected: MessageKind::HandshakeInit,
                actual: message.kind,
            });
        }

        let init = HandshakeInit::decode(message.payload)?;
        if init.protocol_version != 1 {
            return Err(SessionError::VersionMismatch {
                expected: 1,
                actual: init.protocol_version,
            });
        }

        debug!(
            client_id = %init.client_id,
            version = init.protocol_version,
            "received valid HandshakeInit"
        );

        let Some(validated) = self.tokens.validate(&init.auth_token) else {
            warn!("client handshake authentication failed: invalid token");
            let ack = HandshakeAck {
                protocol_version: 1,
                agent_id: self.config.agent_id.to_string(),
                session_id: self.session_id.to_string(),
                capabilities: Vec::new(),
                authenticated: false,
                error_message: "authentication failed: invalid or missing auth token".to_string(),
                system_profile: None,
            };
            let mut payload_buf = Vec::new();
            let _ = ack.encode(&mut payload_buf);
            let ack_message = KairoMessage::new(
                MessageKind::HandshakeAck,
                message.request_id,
                Bytes::from(payload_buf),
            );
            let _ = stream.send(WsMessage::Binary(ack_message.encode()?)).await;
            return Err(SessionError::AuthenticationFailed);
        };

        let is_admin = validated.token_id == "bootstrap"
            || self.config.no_auth
            || !self.tokens.requires_auth();
        self.principal = ActorPrincipal::for_session(
            validated.token_id.clone(),
            is_admin,
            &self.session_id.to_string(),
        );
        self.authenticated_actor = if init.client_id.trim().is_empty() {
            validated.token_id
        } else {
            format!("{}:{}", validated.token_id, init.client_id.trim())
        };

        let home_capability = std::env::var("HOME")
            .or_else(|_| std::env::var("USERPROFILE"))
            .map(|h| format!("home:{h}"))
            .unwrap_or_else(|_| "home:/".to_string());

        if init.capabilities.iter().any(|c| c == "video:h264") {
            self.app.set_stream_codec(StreamCodec::H264).await;
        }

        let mut system_profile = self.core.system().profile().clone();
        system_profile.native_adapter_available =
            self.bridge.adapter().name() != "unsupported-platform";

        let ack = HandshakeAck {
            protocol_version: 1,
            agent_id: self.config.agent_id.to_string(),
            session_id: self.session_id.to_string(),
            capabilities: vec![
                "filesystem.v1".to_string(),
                "terminal.v1".to_string(),
                "process.v1".to_string(),
                "metrics.v1".to_string(),
                "docker.v1".to_string(),
                "system.v1".to_string(),
                "bridge.v1".to_string(),
                "package.v1".to_string(),
                "core.v1".to_string(),
                "auth.v1".to_string(),
                "app.v1".to_string(),
                "video.h264.v1".to_string(),
                "touch.v1".to_string(),
                "ime.v1".to_string(),
                "gpu.v1".to_string(),
                "media.v1".to_string(),
                "notification.v1".to_string(),
                "discovery.v1".to_string(),
                home_capability,
            ],
            authenticated: true,
            error_message: String::new(),
            system_profile: Some(system_profile),
        };

        let mut payload_buf = Vec::new();
        ack.encode(&mut payload_buf)?;

        let ack_message = KairoMessage::new(
            MessageKind::HandshakeAck,
            message.request_id,
            Bytes::from(payload_buf),
        );

        let encoded = ack_message.encode()?;
        stream
            .send(WsMessage::Binary(encoded))
            .await
            .map_err(|e| SessionError::ConnectionClosed(e.to_string()))?;

        Ok(())
    }

    /// Resolve the app list for a scope through the OS image catalog so that
    /// core apps, home/dock placement, native launch routing and hidden-app
    /// suppression are all applied before the client sees anything.
    async fn list_apps(&self, scope: AppListScope) -> Vec<kairo_protocol::v1::LinuxApp> {
        let discovered = self.app.list_applications().await;
        let (image, bindings) = match self.core.os_image().active_image() {
            Ok((_, image, bindings)) => (image, bindings),
            Err(e) => {
                warn!(error = %e, "os image unavailable; returning discovered apps unclassified");
                return discovered;
            }
        };
        AppCatalog::new(&image, bindings, discovered).list(scope)
    }

    async fn handle_message(
        &mut self,
        out_tx: &mpsc::Sender<WsMessage>,
        data: Bytes,
    ) -> Result<(), SessionError> {
        let message = match KairoMessage::decode(data) {
            Ok(m) => m,
            Err(e) => {
                error!(error = %e, "failed to decode incoming message");
                return Ok(());
            }
        };

        match message.kind {
            MessageKind::Request => self.handle_request(out_tx, message).await,
            _ => {
                debug!(kind = ?message.kind, "ignoring unhandled message kind");
                Ok(())
            }
        }
    }

    fn forward_pty_output(
        &mut self,
        out_tx: &mpsc::Sender<WsMessage>,
        pty_id: String,
        mut output: tokio::sync::broadcast::Receiver<Vec<u8>>,
    ) {
        if let Some(previous) = self.pty_streams.remove(&pty_id) {
            previous.abort();
        }
        let out_tx = out_tx.clone();
        let stream_id = pty_id.clone();
        let stream = tokio::spawn(async move {
            loop {
                let chunk = match output.recv().await {
                    Ok(chunk) => chunk,
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                };
                let output = PtyOutput {
                    pty_id: stream_id.clone(),
                    data: chunk,
                };
                let message = KairoMessage::with_opcode(
                    MessageKind::Event,
                    Opcode::TerminalOutput,
                    0,
                    output.encode_to_vec().into(),
                );
                if let Ok(encoded) = message.encode()
                    && out_tx.send(WsMessage::Binary(encoded)).await.is_err()
                {
                    break;
                }
            }
        });
        self.pty_streams.insert(pty_id, stream.abort_handle());
    }

    async fn handle_request(
        &mut self,
        out_tx: &mpsc::Sender<WsMessage>,
        message: KairoMessage,
    ) -> Result<(), SessionError> {
        let opcode = message.opcode();
        let request_id = message.request_id;

        match opcode {
            Opcode::FsListDirectory => {
                let req = ListDirectoryRequest::decode(message.payload)?;
                let scope = Self::map_fs_target(req.target);
                let auth = self.auth_context(false);
                match self
                    .core
                    .fs()
                    .list_scoped(scope, Path::new(&req.path), &auth)
                {
                    Ok(entries) => {
                        let proto_entries = entries
                            .into_iter()
                            .map(|entry| FileEntry {
                                path: entry.name,
                                file_type: match entry.kind {
                                    EntryKind::File => FileType::File as i32,
                                    EntryKind::Directory => FileType::Directory as i32,
                                    EntryKind::Symlink => FileType::Symlink as i32,
                                },
                                size: entry.size,
                                modified_at: entry.modified_secs,
                                revision: entry.revision,
                            })
                            .collect();
                        let resp = ListDirectoryResponse {
                            entries: proto_entries,
                        };
                        let mut buf = Vec::new();
                        resp.encode(&mut buf)?;
                        let msg = KairoMessage::with_opcode(
                            MessageKind::Response,
                            Opcode::FsListDirectory,
                            request_id,
                            Bytes::from(buf),
                        );
                        self.send_frame(out_tx, msg).await?;
                    }
                    Err(e) => self.send_core_error(out_tx, opcode, request_id, e).await?,
                }
            }
            Opcode::FsReadFile => {
                let req = ReadFileRequest::decode(message.payload)?;
                let scope = Self::map_fs_target(req.target);
                let auth = self.auth_context(false);
                match self.core.fs().read_scoped_range(
                    scope,
                    Path::new(&req.path),
                    req.offset,
                    req.length,
                    &auth,
                ) {
                    Ok((content, revision)) => {
                        let resp = ReadFileResponse { content, revision };
                        let mut buf = Vec::new();
                        resp.encode(&mut buf)?;
                        let msg = KairoMessage::with_opcode(
                            MessageKind::Response,
                            Opcode::FsReadFile,
                            request_id,
                            Bytes::from(buf),
                        );
                        self.send_frame(out_tx, msg).await?;
                    }
                    Err(e) => self.send_core_error(out_tx, opcode, request_id, e).await?,
                }
            }
            Opcode::FsWriteFile => {
                let req = WriteFileRequest::decode(message.payload)?;
                let scope = Self::map_fs_target(req.target);
                let auth = self.auth_context(true);
                let expected = if req.expected_revision.is_empty() {
                    None
                } else {
                    Some(req.expected_revision.as_str())
                };

                match self.core.fs().write_scoped_checked(
                    scope,
                    Path::new(&req.path),
                    &req.content,
                    expected,
                    &auth,
                ) {
                    Ok(revision) => {
                        let resp = WriteFileResponse { revision };
                        let mut buf = Vec::new();
                        resp.encode(&mut buf)?;
                        let msg = KairoMessage::with_opcode(
                            MessageKind::Response,
                            Opcode::FsWriteFile,
                            request_id,
                            Bytes::from(buf),
                        );
                        self.send_frame(out_tx, msg).await?;
                    }
                    Err(e) => self.send_core_error(out_tx, opcode, request_id, e).await?,
                }
            }
            Opcode::FsDelete => {
                let req = DeleteFileRequest::decode(message.payload)?;
                let scope = Self::map_fs_target(req.target);
                let auth = self.auth_context(true);
                match self
                    .core
                    .fs()
                    .delete_scoped(scope, Path::new(&req.path), &auth)
                {
                    Ok(()) => {
                        let resp = DeleteFileResponse { success: true };
                        let mut buf = Vec::new();
                        resp.encode(&mut buf)?;
                        let msg = KairoMessage::with_opcode(
                            MessageKind::Response,
                            Opcode::FsDelete,
                            request_id,
                            Bytes::from(buf),
                        );
                        self.send_frame(out_tx, msg).await?;
                    }
                    Err(e) => self.send_core_error(out_tx, opcode, request_id, e).await?,
                }
            }
            Opcode::FsWatch => {
                let req = WatchRequest::decode(message.payload)?;
                let scope = Self::map_fs_target(req.target);
                let auth = self.auth_context(false);
                match self
                    .core
                    .fs()
                    .resolve_watch_root(scope, Path::new(&req.path), &auth)
                {
                    Ok((base, resolved)) => {
                        match crate::fs_watch::watch_resolved(base, &resolved, req.recursive) {
                            Ok((watcher, mut rx)) => {
                                self.watcher = None;

                                let out_tx_clone = out_tx.clone();
                                let task = tokio::spawn(async move {
                                    while let Some(event) = rx.recv().await {
                                        let mut buf = Vec::new();
                                        if event.encode(&mut buf).is_ok() {
                                            let msg = KairoMessage::with_opcode(
                                                MessageKind::Event,
                                                Opcode::FsWatch,
                                                0,
                                                Bytes::from(buf),
                                            );
                                            if let Ok(encoded) = msg.encode()
                                                && out_tx_clone
                                                    .send(WsMessage::Binary(encoded))
                                                    .await
                                                    .is_err()
                                            {
                                                break;
                                            }
                                        }
                                    }
                                });

                                self.watcher = Some(ActiveWatcher {
                                    _watcher: watcher,
                                    abort_handle: task.abort_handle(),
                                });

                                let resp = WatchResponse { success: true };
                                let mut buf = Vec::new();
                                resp.encode(&mut buf)?;
                                let msg = KairoMessage::with_opcode(
                                    MessageKind::Response,
                                    Opcode::FsWatch,
                                    request_id,
                                    Bytes::from(buf),
                                );
                                self.send_frame(out_tx, msg).await?;
                            }
                            Err(e) => self.send_core_error(out_tx, opcode, request_id, e).await?,
                        }
                    }
                    Err(e) => self.send_core_error(out_tx, opcode, request_id, e).await?,
                }
            }
            Opcode::TerminalCreatePty => {
                let req = CreatePtyRequest::decode(message.payload)?;
                let shell = if req.shell.is_empty() {
                    None
                } else {
                    Some(req.shell.as_str())
                };
                let cwd = if req.working_directory.is_empty() {
                    None
                } else {
                    Some(Path::new(&req.working_directory))
                };

                match self.pty.create_pty(
                    &self.principal,
                    shell,
                    req.cols as u16,
                    req.rows as u16,
                    cwd,
                ) {
                    Ok((pty_id, pty_rx)) => {
                        self.forward_pty_output(out_tx, pty_id.to_string(), pty_rx);
                        let resp = CreatePtyResponse {
                            pty_id: pty_id.to_string(),
                        };
                        let mut buf = Vec::new();
                        resp.encode(&mut buf)?;
                        let msg = KairoMessage::with_opcode(
                            MessageKind::Response,
                            Opcode::TerminalCreatePty,
                            request_id,
                            Bytes::from(buf),
                        );
                        self.send_frame(out_tx, msg).await?;
                    }
                    Err(e) => {
                        self.send_pty_error(out_tx, opcode, request_id, "pty.create", e)
                            .await?;
                    }
                }
            }
            Opcode::TerminalAttach => {
                let req = AttachPtyRequest::decode(message.payload)?;
                match self.pty.attach_pty(&self.principal, &req.pty_id) {
                    Ok((backlog, pty_rx)) => {
                        self.forward_pty_output(out_tx, req.pty_id.clone(), pty_rx);
                        let resp = AttachPtyResponse {
                            pty_id: req.pty_id,
                            backlog,
                        };
                        let mut buf = Vec::new();
                        resp.encode(&mut buf)?;
                        let msg = KairoMessage::with_opcode(
                            MessageKind::Response,
                            Opcode::TerminalAttach,
                            request_id,
                            Bytes::from(buf),
                        );
                        self.send_frame(out_tx, msg).await?;
                    }
                    Err(e) => {
                        self.send_pty_error(out_tx, opcode, request_id, "pty.attach", e)
                            .await?;
                    }
                }
            }
            Opcode::TerminalList => {
                let _req = ListPtysRequest::decode(message.payload)?;
                match self.pty.list_ptys(&self.principal) {
                    Ok(sessions) => {
                        let resp = ListPtysResponse { sessions };
                        let mut buf = Vec::new();
                        resp.encode(&mut buf)?;
                        let msg = KairoMessage::with_opcode(
                            MessageKind::Response,
                            Opcode::TerminalList,
                            request_id,
                            Bytes::from(buf),
                        );
                        self.send_frame(out_tx, msg).await?;
                    }
                    Err(e) => {
                        self.send_pty_error(out_tx, opcode, request_id, "pty.list", e)
                            .await?;
                    }
                }
            }
            Opcode::TerminalInput => {
                let req = PtyInput::decode(message.payload)?;
                if let Err(e) = self
                    .pty
                    .write_input(&self.principal, &req.pty_id, &req.data)
                {
                    if let PtyError::PermissionDenied(msg) = e {
                        self.send_permission_denied(out_tx, opcode, request_id, "pty.input", msg)
                            .await?;
                    } else {
                        warn!(error = %e, "pty write input failed");
                    }
                }
            }
            Opcode::TerminalResize => {
                let req = ResizePtyRequest::decode(message.payload)?;
                if let Err(e) = self.pty.resize(
                    &self.principal,
                    &req.pty_id,
                    req.cols as u16,
                    req.rows as u16,
                ) {
                    if let PtyError::PermissionDenied(msg) = e {
                        self.send_permission_denied(out_tx, opcode, request_id, "pty.resize", msg)
                            .await?;
                    } else {
                        warn!(error = %e, "pty resize failed");
                    }
                }
            }
            Opcode::TerminalClose => {
                let req = ClosePtyRequest::decode(message.payload)?;
                match self.pty.close(&self.principal, &req.pty_id) {
                    Ok(()) => {
                        if let Some(stream) = self.pty_streams.remove(&req.pty_id) {
                            stream.abort();
                        }
                    }
                    Err(e) => {
                        self.send_pty_error(out_tx, opcode, request_id, "pty.close", e)
                            .await?;
                    }
                }
            }
            Opcode::MetricsGet => {
                let _req = GetMetricsRequest::decode(message.payload)?;
                let metrics = self.metrics.collect();
                let resp = GetMetricsResponse {
                    metrics: Some(metrics),
                };
                let mut buf = Vec::new();
                resp.encode(&mut buf)?;
                let msg = KairoMessage::with_opcode(
                    MessageKind::Response,
                    Opcode::MetricsGet,
                    request_id,
                    Bytes::from(buf),
                );
                self.send_frame(out_tx, msg).await?;
            }
            Opcode::ProcessList => {
                let _req = ListProcessesRequest::decode(message.payload)?;
                let processes = self.process.list_processes();
                let resp = ListProcessesResponse { processes };
                let mut buf = Vec::new();
                resp.encode(&mut buf)?;
                let msg = KairoMessage::with_opcode(
                    MessageKind::Response,
                    Opcode::ProcessList,
                    request_id,
                    Bytes::from(buf),
                );
                self.send_frame(out_tx, msg).await?;
            }
            Opcode::ProcessKill => {
                let req = KillProcessRequest::decode(message.payload)?;
                if let Err(e) = self.process.kill_process(&req.process_id, req.signal) {
                    warn!(error = %e, pid = %req.process_id, "failed to kill process");
                }
            }
            Opcode::DockerListContainers => {
                let req = ListContainersRequest::decode(message.payload)?;
                let resp = self.system.list_containers(req.all);
                let mut buf = Vec::new();
                resp.encode(&mut buf)?;
                let msg = KairoMessage::with_opcode(
                    MessageKind::Response,
                    Opcode::DockerListContainers,
                    request_id,
                    Bytes::from(buf),
                );
                self.send_frame(out_tx, msg).await?;
            }
            Opcode::DockerManageContainer => {
                let req = ManageContainerRequest::decode(message.payload)?;
                let action =
                    ContainerAction::try_from(req.action).unwrap_or(ContainerAction::Unspecified);
                let resp = self.system.manage_container(&req.container_id, action)?;
                let mut buf = Vec::new();
                resp.encode(&mut buf)?;
                let msg = KairoMessage::with_opcode(
                    MessageKind::Response,
                    Opcode::DockerManageContainer,
                    request_id,
                    Bytes::from(buf),
                );
                self.send_frame(out_tx, msg).await?;
            }
            Opcode::DockerContainerLogs => {
                let req = ContainerLogsRequest::decode(message.payload)?;
                let resp = self
                    .system
                    .container_logs(&req.container_id, req.tail.min(2000))?;
                let mut buf = Vec::new();
                resp.encode(&mut buf)?;
                let msg = KairoMessage::with_opcode(
                    MessageKind::Response,
                    Opcode::DockerContainerLogs,
                    request_id,
                    Bytes::from(buf),
                );
                self.send_frame(out_tx, msg).await?;
            }
            Opcode::SystemListServices => {
                let _req = ListServicesRequest::decode(message.payload)?;
                let caps = self.core.system().capabilities();
                let services = match self.core.services().list_services(ExecutionTarget::Host) {
                    Ok(s) => s,
                    Err(e) => {
                        warn!("Failed to list services: {e}");
                        Vec::new()
                    }
                };
                let is_systemd = caps.service_manager_name == "systemd" && caps.can_manage_services;
                let resp = ListServicesResponse {
                    services,
                    systemd_available: is_systemd,
                    service_manager_available: caps.can_manage_services,
                    manager_name: caps.service_manager_name,
                };
                let mut buf = Vec::new();
                resp.encode(&mut buf)?;
                let msg = KairoMessage::with_opcode(
                    MessageKind::Response,
                    Opcode::SystemListServices,
                    request_id,
                    Bytes::from(buf),
                );
                self.send_frame(out_tx, msg).await?;
            }
            Opcode::SystemManageService => {
                let req = ManageServiceRequest::decode(message.payload)?;
                let action =
                    ServiceAction::try_from(req.action).unwrap_or(ServiceAction::Unspecified);
                let auth = self.auth_context(true);
                let resp = match self
                    .core
                    .services()
                    .manage_service(&req.service_name, action, ExecutionTarget::Host, &auth)
                    .await
                {
                    Ok(resp) => resp,
                    Err(e) => ManageServiceResponse {
                        success: false,
                        message: e.to_string(),
                    },
                };
                let mut buf = Vec::new();
                resp.encode(&mut buf)?;
                let msg = KairoMessage::with_opcode(
                    MessageKind::Response,
                    Opcode::SystemManageService,
                    request_id,
                    Bytes::from(buf),
                );
                self.send_frame(out_tx, msg).await?;
            }
            Opcode::PackageList => {
                let req = ListPackagesRequest::decode(message.payload)?;
                let caps = self.core.system().capabilities();
                let filter = if req.filter.trim().is_empty() {
                    None
                } else {
                    Some(req.filter.as_str())
                };
                let packages = match self
                    .core
                    .packages()
                    .list_installed(filter, ExecutionTarget::Host)
                {
                    Ok(pkgs) => pkgs,
                    Err(e) => {
                        warn!("Failed to list packages: {e}");
                        Vec::new()
                    }
                };
                let resp = ListPackagesResponse {
                    packages,
                    package_manager_available: caps.can_query_packages,
                    manager_name: caps.package_manager_name,
                };
                let mut buf = Vec::new();
                resp.encode(&mut buf)?;
                let msg = KairoMessage::with_opcode(
                    MessageKind::Response,
                    Opcode::PackageList,
                    request_id,
                    Bytes::from(buf),
                );
                self.send_frame(out_tx, msg).await?;
            }
            Opcode::PackageInstall => {
                let req = InstallPackagesRequest::decode(message.payload)?;
                let names: Vec<&str> = req.package_names.iter().map(|s| s.as_str()).collect();
                let auth = self.auth_context(true);
                let resp = match self
                    .core
                    .packages()
                    .install(&names, ExecutionTarget::Host, &auth)
                {
                    Ok(resp) => resp,
                    Err(e) => InstallPackagesResponse {
                        success: false,
                        message: e.to_string(),
                        installed_packages: Vec::new(),
                        failed_packages: req.package_names,
                        app_results: Vec::new(),
                    },
                };
                let mut buf = Vec::new();
                resp.encode(&mut buf)?;
                let msg = KairoMessage::with_opcode(
                    MessageKind::Response,
                    Opcode::PackageInstall,
                    request_id,
                    Bytes::from(buf),
                );
                self.send_frame(out_tx, msg).await?;
            }
            Opcode::PackageRemove => {
                let req = RemovePackagesRequest::decode(message.payload)?;
                let names: Vec<&str> = req.package_names.iter().map(|s| s.as_str()).collect();
                let auth = self.auth_context(true);
                let resp = match self
                    .core
                    .packages()
                    .remove(&names, ExecutionTarget::Host, &auth)
                {
                    Ok(resp) => resp,
                    Err(e) => RemovePackagesResponse {
                        success: false,
                        message: e.to_string(),
                        removed_packages: Vec::new(),
                        failed_packages: req.package_names,
                    },
                };
                let mut buf = Vec::new();
                resp.encode(&mut buf)?;
                let msg = KairoMessage::with_opcode(
                    MessageKind::Response,
                    Opcode::PackageRemove,
                    request_id,
                    Bytes::from(buf),
                );
                self.send_frame(out_tx, msg).await?;
            }
            Opcode::EnsureApps => {
                // Package managers can take minutes. The work is spawned so this
                // session keeps answering input and forwarding frames while apt
                // or dnf runs, and the reply is sent when it finishes.
                let req = EnsureAppsRequest::decode(message.payload)?;
                let core = Arc::clone(&self.core);
                let auth = self.auth_context(true);
                let out_tx = out_tx.clone();
                tokio::spawn(async move {
                    let report =
                        crate::provisioning::ensure_image_apps(core, req.app_ids, auth).await;
                    let response = EnsureAppsResponse {
                        success: report.success,
                        message: report.message,
                        results: report
                            .outcomes
                            .iter()
                            .map(|outcome| AppProvisionResult {
                                app_id: outcome.app_id.clone(),
                                package_name: outcome.package.clone(),
                                status: outcome.status.as_str().to_string(),
                                message: outcome.message.clone(),
                            })
                            .collect(),
                        manager_name: report.manager_name,
                    };
                    let mut buf = Vec::new();
                    if response.encode(&mut buf).is_err() {
                        return;
                    }
                    let msg = KairoMessage::with_opcode(
                        MessageKind::Response,
                        Opcode::EnsureApps,
                        request_id,
                        Bytes::from(buf),
                    );
                    if let Ok(encoded) = msg.encode() {
                        let _ = out_tx.send(WsMessage::Binary(encoded)).await;
                    }
                });
            }
            Opcode::CoreStatus => {
                let _req = CoreStatusRequest::decode(message.payload)?;
                let userspace = self.core.userspace();
                let managed_root = self
                    .core
                    .system()
                    .boundaries()
                    .managed_root
                    .to_string_lossy()
                    .to_string();
                let managed_packages_count = self
                    .core
                    .packages()
                    .list_installed(None, ExecutionTarget::Managed)
                    .map_or(0, |v| v.len() as u32);
                let managed_services_count = self.core.services().managed_status().len() as u32;
                let audit_events_count = self.core.audit().len() as u32;
                let config_applied_version = userspace
                    .and_then(|space| {
                        load_state::<ConfigDocument>(
                            &space.root().join("state").join("applied-config.json"),
                            "kairo-applied-config",
                        )
                        .ok()
                        .flatten()
                    })
                    .map(|doc| format!("v{} (gen {})", doc.data.version, doc.generation))
                    .unwrap_or_default();

                let resp = CoreStatusResponse {
                    userspace_initialized: userspace.is_some(),
                    managed_root,
                    managed_packages_count,
                    managed_services_count,
                    audit_events_count,
                    config_applied_version,
                };
                let mut buf = Vec::new();
                resp.encode(&mut buf)?;
                let msg = KairoMessage::with_opcode(
                    MessageKind::Response,
                    Opcode::CoreStatus,
                    request_id,
                    Bytes::from(buf),
                );
                self.send_frame(out_tx, msg).await?;
            }
            Opcode::CoreConfigApply => {
                let req = CoreConfigRequest::decode(message.payload)?;
                let resp = match serde_json::from_str::<ConfigDocument>(&req.document_json) {
                    Ok(doc) => {
                        let auth = self.auth_context(true);
                        match kairo_core::config::apply(&self.core, &doc, &auth).await {
                            Ok(report) => CoreConfigResponse {
                                success: report.success,
                                report_json: serde_json::to_string(&report)
                                    .unwrap_or_else(|_| "{}".to_string()),
                                message: if report.success {
                                    "configuration applied".to_string()
                                } else {
                                    "configuration apply failed and rolled back".to_string()
                                },
                            },
                            Err(e) => CoreConfigResponse {
                                success: false,
                                report_json: String::new(),
                                message: e.to_string(),
                            },
                        }
                    }
                    Err(e) => CoreConfigResponse {
                        success: false,
                        report_json: String::new(),
                        message: format!("invalid config document JSON: {e}"),
                    },
                };
                let mut buf = Vec::new();
                resp.encode(&mut buf)?;
                let msg = KairoMessage::with_opcode(
                    MessageKind::Response,
                    Opcode::CoreConfigApply,
                    request_id,
                    Bytes::from(buf),
                );
                self.send_frame(out_tx, msg).await?;
            }
            Opcode::CoreConfigDrift => {
                let req = CoreConfigRequest::decode(message.payload)?;
                let resp = match serde_json::from_str::<ConfigDocument>(&req.document_json) {
                    Ok(doc) => match kairo_core::config::drift(&self.core, &doc) {
                        Ok(items) => CoreConfigResponse {
                            success: items.is_empty(),
                            report_json: serde_json::to_string(&items)
                                .unwrap_or_else(|_| "[]".to_string()),
                            message: if items.is_empty() {
                                "no drift detected".to_string()
                            } else {
                                format!("{} drift item(s) detected", items.len())
                            },
                        },
                        Err(e) => CoreConfigResponse {
                            success: false,
                            report_json: String::new(),
                            message: e.to_string(),
                        },
                    },
                    Err(e) => CoreConfigResponse {
                        success: false,
                        report_json: String::new(),
                        message: format!("invalid config document JSON: {e}"),
                    },
                };
                let mut buf = Vec::new();
                resp.encode(&mut buf)?;
                let msg = KairoMessage::with_opcode(
                    MessageKind::Response,
                    Opcode::CoreConfigDrift,
                    request_id,
                    Bytes::from(buf),
                );
                self.send_frame(out_tx, msg).await?;
            }
            Opcode::CoreManagedPackages => {
                let _req = CoreManagedPackagesRequest::decode(message.payload)?;
                let pkgs = self
                    .core
                    .packages()
                    .list_installed(None, ExecutionTarget::Managed)
                    .unwrap_or_default();
                let serializable: Vec<serde_json::Value> = pkgs
                    .into_iter()
                    .map(|p| {
                        serde_json::json!({
                            "name": p.name,
                            "version": p.version,
                            "architecture": p.architecture,
                            "description": p.description,
                        })
                    })
                    .collect();
                let resp = CoreManagedPackagesResponse {
                    packages_json: serde_json::to_string(&serializable)
                        .unwrap_or_else(|_| "[]".to_string()),
                };
                let mut buf = Vec::new();
                resp.encode(&mut buf)?;
                let msg = KairoMessage::with_opcode(
                    MessageKind::Response,
                    Opcode::CoreManagedPackages,
                    request_id,
                    Bytes::from(buf),
                );
                self.send_frame(out_tx, msg).await?;
            }
            Opcode::CoreManagedServices => {
                let _req = CoreManagedServicesRequest::decode(message.payload)?;
                let services = self.core.services().managed_status();
                let resp = CoreManagedServicesResponse {
                    services_json: serde_json::to_string(&services)
                        .unwrap_or_else(|_| "[]".to_string()),
                };
                let mut buf = Vec::new();
                resp.encode(&mut buf)?;
                let msg = KairoMessage::with_opcode(
                    MessageKind::Response,
                    Opcode::CoreManagedServices,
                    request_id,
                    Bytes::from(buf),
                );
                self.send_frame(out_tx, msg).await?;
            }
            Opcode::CoreManagedServiceAction => {
                let req = CoreManagedServiceActionRequest::decode(message.payload)?;
                let action =
                    ServiceAction::try_from(req.action).unwrap_or(ServiceAction::Unspecified);
                let auth = self.auth_context(true);
                let resp = match self
                    .core
                    .services()
                    .manage_service(&req.service_name, action, ExecutionTarget::Managed, &auth)
                    .await
                {
                    Ok(r) => CoreManagedServiceActionResponse {
                        success: r.success,
                        message: r.message,
                    },
                    Err(e) => CoreManagedServiceActionResponse {
                        success: false,
                        message: e.to_string(),
                    },
                };
                let mut buf = Vec::new();
                resp.encode(&mut buf)?;
                let msg = KairoMessage::with_opcode(
                    MessageKind::Response,
                    Opcode::CoreManagedServiceAction,
                    request_id,
                    Bytes::from(buf),
                );
                self.send_frame(out_tx, msg).await?;
            }
            Opcode::CoreAuditList => {
                let req = CoreAuditListRequest::decode(message.payload)?;
                let limit = (req.limit as usize).clamp(1, 500);
                let events = self.core.audit().get_recent(limit);
                let resp = CoreAuditListResponse {
                    events_json: serde_json::to_string(&events)
                        .unwrap_or_else(|_| "[]".to_string()),
                };
                let mut buf = Vec::new();
                resp.encode(&mut buf)?;
                let msg = KairoMessage::with_opcode(
                    MessageKind::Response,
                    Opcode::CoreAuditList,
                    request_id,
                    Bytes::from(buf),
                );
                self.send_frame(out_tx, msg).await?;
            }
            Opcode::AuthIssueToken => {
                let req = AuthIssueTokenRequest::decode(message.payload)?;
                if !self.principal.is_admin {
                    self.send_permission_denied(
                        out_tx,
                        opcode,
                        request_id,
                        "auth.issue_token",
                        "only admin/bootstrap token may issue new tokens".to_string(),
                    )
                    .await?;
                } else {
                    let issued = match self.tokens.issue(&req.label, req.ttl_seconds) {
                        Ok(record) => record,
                        Err(e) => return self.send_core_error(out_tx, opcode, request_id, e).await,
                    };
                    self.core.audit().record(
                        &self.authenticated_actor,
                        ExecutionTarget::Managed,
                        "auth.issue_token",
                        kairo_core::AuditSeverity::Info,
                        true,
                        &format!("issued token {}", issued.token_id),
                    );
                    let resp = AuthIssueTokenResponse {
                        token: issued.token,
                        token_id: issued.token_id,
                        expires_at_unix: issued.expires_at_unix,
                    };
                    let mut buf = Vec::new();
                    resp.encode(&mut buf)?;
                    let msg = KairoMessage::with_opcode(
                        MessageKind::Response,
                        Opcode::AuthIssueToken,
                        request_id,
                        Bytes::from(buf),
                    );
                    self.send_frame(out_tx, msg).await?;
                }
            }
            Opcode::AuthRevokeToken => {
                let req = AuthRevokeTokenRequest::decode(message.payload)?;
                let target_id = req.token_id.trim();
                let is_self_revoke = !target_id.is_empty() && target_id == self.principal.token_id;
                if !self.principal.is_admin && !is_self_revoke {
                    self.send_permission_denied(
                        out_tx,
                        opcode,
                        request_id,
                        "auth.revoke_token",
                        format!("cannot revoke token '{target_id}' owned by another actor"),
                    )
                    .await?;
                } else {
                    let revoked = match self.tokens.revoke(target_id) {
                        Ok(revoked) => revoked,
                        Err(e) => return self.send_core_error(out_tx, opcode, request_id, e).await,
                    };
                    self.core.audit().record(
                        &self.authenticated_actor,
                        ExecutionTarget::Managed,
                        "auth.revoke_token",
                        kairo_core::AuditSeverity::Warning,
                        revoked,
                        &format!("revoked token {target_id}"),
                    );
                    let resp = AuthRevokeTokenResponse { revoked };
                    let mut buf = Vec::new();
                    resp.encode(&mut buf)?;
                    let msg = KairoMessage::with_opcode(
                        MessageKind::Response,
                        Opcode::AuthRevokeToken,
                        request_id,
                        Bytes::from(buf),
                    );
                    self.send_frame(out_tx, msg).await?;
                }
            }
            Opcode::AppList => {
                let req = ListAppsRequest::decode(message.payload)?;
                let apps = self.list_apps(req.scope()).await;
                let resp = ListAppsResponse { apps };
                let mut buf = Vec::new();
                resp.encode(&mut buf)?;
                let msg = KairoMessage::with_opcode(
                    MessageKind::Response,
                    Opcode::AppList,
                    request_id,
                    Bytes::from(buf),
                );
                self.send_frame(out_tx, msg).await?;
            }
            Opcode::AppLaunch => {
                let req = LaunchAppRequest::decode(message.payload)?;
                let catalog_entry = self
                    .list_apps(AppListScope::Catalog)
                    .await
                    .into_iter()
                    .find(|entry| {
                        crate::app_catalog::desktop_ids_match(&entry.app_id, &req.app_id)
                    });
                match self
                    .app
                    .launch_app_planned(&self.principal, req, catalog_entry.as_ref())
                    .await
                {
                    Ok(resp) => {
                        let mut buf = Vec::new();
                        resp.encode(&mut buf)?;
                        let msg = KairoMessage::with_opcode(
                            MessageKind::Response,
                            Opcode::AppLaunch,
                            request_id,
                            Bytes::from(buf),
                        );
                        self.send_frame(out_tx, msg).await?;
                    }
                    Err(AppError::PermissionDenied(msg)) => {
                        self.send_permission_denied(out_tx, opcode, request_id, "app.launch", msg)
                            .await?;
                    }
                    Err(e) => {
                        let err = KairoError {
                            code: ErrorCode::Internal as i32,
                            message: e.to_string(),
                            request_id: request_id.to_string(),
                        };
                        let mut buf = Vec::new();
                        err.encode(&mut buf)?;
                        let msg = KairoMessage::with_opcode(
                            MessageKind::Error,
                            Opcode::AppLaunch,
                            request_id,
                            Bytes::from(buf),
                        );
                        self.send_frame(out_tx, msg).await?;
                    }
                }
            }
            Opcode::SurfaceClose => {
                let req = CloseSurfaceRequest::decode(message.payload)?;
                match self
                    .app
                    .close_surface(&self.principal, &req.surface_id)
                    .await
                {
                    Ok(success) => {
                        let resp = CloseSurfaceResponse { success };
                        let mut buf = Vec::new();
                        resp.encode(&mut buf)?;
                        let msg = KairoMessage::with_opcode(
                            MessageKind::Response,
                            Opcode::SurfaceClose,
                            request_id,
                            Bytes::from(buf),
                        );
                        self.send_frame(out_tx, msg).await?;
                    }
                    Err(AppError::PermissionDenied(msg)) => {
                        self.send_permission_denied(
                            out_tx,
                            opcode,
                            request_id,
                            "surface.close",
                            msg,
                        )
                        .await?;
                    }
                    Err(e) => {
                        let code = match e {
                            AppError::SurfaceNotFound(_) => ErrorCode::NotFound,
                            _ => ErrorCode::Internal,
                        };
                        self.send_error(out_tx, opcode, request_id, code, e.to_string())
                            .await?;
                    }
                }
            }
            Opcode::SurfaceInput => {
                let a0 = std::time::Instant::now();
                let req = SurfaceInputEvent::decode(message.payload)?;
                debug!(
                    "[AGENT WS] received input surface_id={} event_type={} x={} y={} (decode: {:?})",
                    req.surface_id,
                    req.event_type,
                    req.x,
                    req.y,
                    a0.elapsed()
                );
                if let Err(e) = self.app.handle_surface_input(&self.principal, req).await {
                    if let AppError::PermissionDenied(msg) = e {
                        self.send_permission_denied(
                            out_tx,
                            opcode,
                            request_id,
                            "surface.input",
                            msg,
                        )
                        .await?;
                    } else {
                        debug!(error = %e, "surface input ignored");
                    }
                }
            }
            Opcode::SurfaceConfigure => {
                let req = ConfigureSurfaceRequest::decode(message.payload)?;
                match self
                    .app
                    .configure_surface_display(
                        &self.principal,
                        &req.surface_id,
                        req.x,
                        req.y,
                        req.width,
                        req.height,
                        req.scale_dpi,
                        &req.orientation,
                    )
                    .await
                {
                    Ok(()) => {
                        let resp = ConfigureSurfaceResponse {
                            success: true,
                            ..Default::default()
                        };
                        let mut buf = Vec::new();
                        resp.encode(&mut buf)?;
                        let msg = KairoMessage::with_opcode(
                            MessageKind::Response,
                            Opcode::SurfaceConfigure,
                            request_id,
                            Bytes::from(buf),
                        );
                        self.send_frame(out_tx, msg).await?;
                    }
                    Err(AppError::PermissionDenied(msg)) => {
                        self.send_permission_denied(
                            out_tx,
                            opcode,
                            request_id,
                            "surface.configure",
                            msg,
                        )
                        .await?;
                    }
                    Err(_) => {
                        let resp = ConfigureSurfaceResponse::default();
                        let mut buf = Vec::new();
                        resp.encode(&mut buf)?;
                        let msg = KairoMessage::with_opcode(
                            MessageKind::Response,
                            Opcode::SurfaceConfigure,
                            request_id,
                            Bytes::from(buf),
                        );
                        self.send_frame(out_tx, msg).await?;
                    }
                }
            }
            Opcode::SurfaceFocus => {
                let req = FocusSurfaceRequest::decode(message.payload)?;
                match self
                    .app
                    .focus_surface(&self.principal, &req.surface_id)
                    .await
                {
                    Ok(()) => {
                        let resp = FocusSurfaceResponse { success: true };
                        let mut buf = Vec::new();
                        resp.encode(&mut buf)?;
                        let msg = KairoMessage::with_opcode(
                            MessageKind::Response,
                            Opcode::SurfaceFocus,
                            request_id,
                            Bytes::from(buf),
                        );
                        self.send_frame(out_tx, msg).await?;
                    }
                    Err(AppError::PermissionDenied(msg)) => {
                        self.send_permission_denied(
                            out_tx,
                            opcode,
                            request_id,
                            "surface.focus",
                            msg,
                        )
                        .await?;
                    }
                    Err(_) => {
                        let resp = FocusSurfaceResponse { success: false };
                        let mut buf = Vec::new();
                        resp.encode(&mut buf)?;
                        let msg = KairoMessage::with_opcode(
                            MessageKind::Response,
                            Opcode::SurfaceFocus,
                            request_id,
                            Bytes::from(buf),
                        );
                        self.send_frame(out_tx, msg).await?;
                    }
                }
            }
            Opcode::SurfaceSnapshot => {
                let req = SnapshotSurfaceRequest::decode(message.payload)?;
                let (resp, deny) = match self
                    .app
                    .snapshot_surface(&self.principal, &req.surface_id, req.max_dimension)
                    .await
                {
                    Ok(still) => (
                        SnapshotSurfaceResponse {
                            success: true,
                            rgba: still.rgba,
                            width: still.width,
                            height: still.height,
                            error: String::new(),
                        },
                        None,
                    ),
                    Err(AppError::PermissionDenied(msg)) => {
                        (SnapshotSurfaceResponse::default(), Some(msg))
                    }
                    Err(error) => (
                        SnapshotSurfaceResponse {
                            success: false,
                            error: error.to_string(),
                            ..Default::default()
                        },
                        None,
                    ),
                };
                if let Some(msg) = deny {
                    self.send_permission_denied(
                        out_tx,
                        opcode,
                        request_id,
                        "surface.snapshot",
                        msg,
                    )
                    .await?;
                } else {
                    let mut buf = Vec::new();
                    resp.encode(&mut buf)?;
                    let msg = KairoMessage::with_opcode(
                        MessageKind::Response,
                        Opcode::SurfaceSnapshot,
                        request_id,
                        Bytes::from(buf),
                    );
                    self.send_frame(out_tx, msg).await?;
                }
            }
            Opcode::SurfaceList => {
                let _req = ListSurfacesRequest::decode(message.payload)?;
                let surfaces = self.app.list_surfaces(&self.principal).await;
                let resp = ListSurfacesResponse { surfaces };
                let mut buf = Vec::new();
                resp.encode(&mut buf)?;
                let msg = KairoMessage::with_opcode(
                    MessageKind::Response,
                    Opcode::SurfaceList,
                    request_id,
                    Bytes::from(buf),
                );
                self.send_frame(out_tx, msg).await?;
            }
            Opcode::SurfaceRequestKeyframe => {
                let req = RequestKeyframeRequest::decode(message.payload)?;
                if let Err(AppError::PermissionDenied(msg)) = self
                    .app
                    .request_keyframe(&self.principal, &req.surface_id)
                    .await
                {
                    self.send_permission_denied(
                        out_tx,
                        opcode,
                        request_id,
                        "surface.request_keyframe",
                        msg,
                    )
                    .await?;
                }
            }
            Opcode::GpuGetInfo => {
                let _req = GetGpuInfoRequest::decode(message.payload)?;
                let resp = self.gpu.get_gpu_info().await;
                let mut buf = Vec::new();
                resp.encode(&mut buf)?;
                let msg = KairoMessage::with_opcode(
                    MessageKind::Response,
                    Opcode::GpuGetInfo,
                    request_id,
                    Bytes::from(buf),
                );
                self.send_frame(out_tx, msg).await?;
            }
            Opcode::GpuStartStream => {
                let req = StartGpuStreamRequest::decode(message.payload)?;
                match self.gpu.start_stream(req).await {
                    Ok(resp) => {
                        let mut buf = Vec::new();
                        resp.encode(&mut buf)?;
                        let msg = KairoMessage::with_opcode(
                            MessageKind::Response,
                            Opcode::GpuStartStream,
                            request_id,
                            Bytes::from(buf),
                        );
                        self.send_frame(out_tx, msg).await?;
                    }
                    Err(e) => {
                        let err = KairoError {
                            code: ErrorCode::Internal as i32,
                            message: e.to_string(),
                            request_id: request_id.to_string(),
                        };
                        let mut buf = Vec::new();
                        err.encode(&mut buf)?;
                        let msg = KairoMessage::with_opcode(
                            MessageKind::Error,
                            Opcode::GpuStartStream,
                            request_id,
                            Bytes::from(buf),
                        );
                        self.send_frame(out_tx, msg).await?;
                    }
                }
            }
            Opcode::GpuStopStream => {
                let req = StopGpuStreamRequest::decode(message.payload)?;
                let success = self.gpu.stop_stream(&req.stream_id).await;
                let resp = StopGpuStreamResponse { success };
                let mut buf = Vec::new();
                resp.encode(&mut buf)?;
                let msg = KairoMessage::with_opcode(
                    MessageKind::Response,
                    Opcode::GpuStopStream,
                    request_id,
                    Bytes::from(buf),
                );
                self.send_frame(out_tx, msg).await?;
            }
            Opcode::GpuStreamStats => {
                let req = StopGpuStreamRequest::decode(message.payload)?;
                if let Some(stats) = self.gpu.get_stream_stats(&req.stream_id).await {
                    let mut buf = Vec::new();
                    stats.encode(&mut buf)?;
                    let msg = KairoMessage::with_opcode(
                        MessageKind::Response,
                        Opcode::GpuStreamStats,
                        request_id,
                        Bytes::from(buf),
                    );
                    self.send_frame(out_tx, msg).await?;
                }
            }
            Opcode::MediaGetPlayers => {
                let resp = self.media.get_players().await;
                let mut buf = Vec::new();
                resp.encode(&mut buf)?;
                let msg = KairoMessage::with_opcode(
                    MessageKind::Response,
                    Opcode::MediaGetPlayers,
                    request_id,
                    Bytes::from(buf),
                );
                self.send_frame(out_tx, msg).await?;
            }
            Opcode::MediaControl => {
                let req = MediaControlRequest::decode(message.payload)?;
                let resp = self
                    .media
                    .control(req)
                    .await
                    .unwrap_or_else(|e| MediaControlResponse {
                        success: false,
                        message: e.to_string(),
                        player: None,
                    });
                let mut buf = Vec::new();
                resp.encode(&mut buf)?;
                let msg = KairoMessage::with_opcode(
                    MessageKind::Response,
                    Opcode::MediaControl,
                    request_id,
                    Bytes::from(buf),
                );
                self.send_frame(out_tx, msg).await?;
            }
            Opcode::NotificationList => {
                let notifications = self.notification.list().await;
                let resp = ListNotificationsResponse { notifications };
                let mut buf = Vec::new();
                resp.encode(&mut buf)?;
                let msg = KairoMessage::with_opcode(
                    MessageKind::Response,
                    Opcode::NotificationList,
                    request_id,
                    Bytes::from(buf),
                );
                self.send_frame(out_tx, msg).await?;
            }
            Opcode::NotificationClose => {
                let req = CloseNotificationRequest::decode(message.payload)?;
                let success = self.notification.close(&req.id).await;
                let resp = CloseNotificationResponse { success };
                let mut buf = Vec::new();
                resp.encode(&mut buf)?;
                let msg = KairoMessage::with_opcode(
                    MessageKind::Response,
                    Opcode::NotificationClose,
                    request_id,
                    Bytes::from(buf),
                );
                self.send_frame(out_tx, msg).await?;
            }
            Opcode::NotificationAction => {
                let req = InvokeNotificationActionRequest::decode(message.payload)?;
                let success = self
                    .notification
                    .invoke_action(&req.id, &req.action_key)
                    .await;
                let resp = InvokeNotificationActionResponse { success };
                let mut buf = Vec::new();
                resp.encode(&mut buf)?;
                let msg = KairoMessage::with_opcode(
                    MessageKind::Response,
                    Opcode::NotificationAction,
                    request_id,
                    Bytes::from(buf),
                );
                self.send_frame(out_tx, msg).await?;
            }
            _ => {
                warn!(?opcode, "unsupported request opcode");
                let err = KairoError {
                    code: ErrorCode::InvalidArgument as i32,
                    message: format!("unsupported opcode: {opcode:?}"),
                    request_id: request_id.to_string(),
                };
                let mut buf = Vec::new();
                err.encode(&mut buf)?;
                let msg = KairoMessage::with_opcode(
                    MessageKind::Error,
                    opcode,
                    request_id,
                    Bytes::from(buf),
                );
                self.send_frame(out_tx, msg).await?;
            }
        }

        Ok(())
    }

    async fn send_frame(
        &self,
        out_tx: &mpsc::Sender<WsMessage>,
        msg: KairoMessage,
    ) -> Result<(), SessionError> {
        let encoded = msg.encode()?;
        out_tx
            .send(WsMessage::Binary(encoded))
            .await
            .map_err(|e| SessionError::ConnectionClosed(e.to_string()))?;
        Ok(())
    }

    async fn send_core_error(
        &self,
        out_tx: &mpsc::Sender<WsMessage>,
        opcode: Opcode,
        request_id: u64,
        err: CoreError,
    ) -> Result<(), SessionError> {
        let code = match err {
            CoreError::NotFound(_) => ErrorCode::NotFound,
            CoreError::PermissionDenied(_) | CoreError::BoundaryViolation { .. } => {
                ErrorCode::PermissionDenied
            }
            CoreError::Conflict { .. } => ErrorCode::AlreadyExists,
            CoreError::InvalidArgument(_) => ErrorCode::InvalidArgument,
            CoreError::TargetUnsupported(_) => ErrorCode::Unavailable,
            _ => ErrorCode::Internal,
        };

        let proto_err = KairoError {
            code: code as i32,
            message: err.to_string(),
            request_id: request_id.to_string(),
        };

        let mut buf = Vec::new();
        proto_err.encode(&mut buf)?;

        let msg =
            KairoMessage::with_opcode(MessageKind::Error, opcode, request_id, Bytes::from(buf));

        self.send_frame(out_tx, msg).await?;
        Ok(())
    }

    async fn send_error(
        &self,
        out_tx: &mpsc::Sender<WsMessage>,
        opcode: Opcode,
        request_id: u64,
        code: ErrorCode,
        message: String,
    ) -> Result<(), SessionError> {
        let proto_err = KairoError {
            code: code as i32,
            message,
            request_id: request_id.to_string(),
        };

        let mut buf = Vec::new();
        proto_err.encode(&mut buf)?;

        let msg =
            KairoMessage::with_opcode(MessageKind::Error, opcode, request_id, Bytes::from(buf));

        self.send_frame(out_tx, msg).await?;
        Ok(())
    }

    async fn send_permission_denied(
        &self,
        out_tx: &mpsc::Sender<WsMessage>,
        opcode: Opcode,
        request_id: u64,
        action: &str,
        message: String,
    ) -> Result<(), SessionError> {
        self.core.audit().record(
            &self.authenticated_actor,
            ExecutionTarget::Managed,
            action,
            kairo_core::AuditSeverity::Warning,
            false,
            &message,
        );
        self.send_error(
            out_tx,
            opcode,
            request_id,
            ErrorCode::PermissionDenied,
            message,
        )
        .await
    }

    async fn send_pty_error(
        &self,
        out_tx: &mpsc::Sender<WsMessage>,
        opcode: Opcode,
        request_id: u64,
        action: &str,
        err: PtyError,
    ) -> Result<(), SessionError> {
        match err {
            PtyError::PermissionDenied(msg) => {
                self.send_permission_denied(out_tx, opcode, request_id, action, msg)
                    .await
            }
            PtyError::NotFound(msg) => {
                self.send_error(out_tx, opcode, request_id, ErrorCode::NotFound, msg)
                    .await
            }
            other => {
                self.send_error(
                    out_tx,
                    opcode,
                    request_id,
                    ErrorCode::Internal,
                    other.to_string(),
                )
                .await
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_errors_classify_by_category() {
        assert_eq!(SessionError::AuthenticationFailed.classification(), "auth");
        assert_eq!(SessionError::HandshakeTimeout.classification(), "transport");
        assert_eq!(
            SessionError::ConnectionClosed("gone".into()).classification(),
            "transport"
        );
        assert_eq!(
            SessionError::VersionMismatch {
                expected: 1,
                actual: 2
            }
            .classification(),
            "protocol"
        );
        assert_eq!(
            SessionError::Pty(PtyError::NotFound("pty-1".into())).classification(),
            "backend"
        );
    }
}
