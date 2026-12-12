use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use async_trait::async_trait;
use serde::Deserialize;
use tokio::sync::{Mutex, RwLock, broadcast, mpsc, oneshot, watch};
use tracing::{debug, info, warn};

use super::encoder::{H264StreamEncoder, is_ffmpeg_x264_available};
use super::{
    ApplicationProcess, GuiError, GuiInputEvent, RemoteGuiBackend, RemoteSurface, StreamCodec,
    SurfaceDamageFrame, SurfaceLifecycleNotification, SurfaceLifecycleState,
};

const DEFAULT_FPS_HINT: u32 = 30;
const DEFAULT_WIDTH: u32 = 1280;
const DEFAULT_HEIGHT: u32 = 720;
const DEFAULT_DPI: u32 = 96;
const DEFAULT_WAYLAND_OUTPUT: &str = "HEADLESS-1";
const XWAYLAND_DISPLAY_FILE: &str = "kairo-xwayland-display";
const PROBE_TIMEOUT: Duration = Duration::from_secs(3);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WaylandCompositor {
    Sway,
    Cage,
}

impl WaylandCompositor {
    #[must_use]
    pub fn binary(self) -> &'static str {
        match self {
            Self::Sway => "sway",
            Self::Cage => "cage",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompositorLaunchSpec {
    pub program: &'static str,
    pub args: Vec<String>,
    pub env: Vec<(String, String)>,
}

enum WaylandCommand {
    Configure {
        surface_id: String,
        width: u32,
        height: u32,
        scale_dpi: u32,
        orientation: String,
    },
    Focus {
        surface_id: String,
        result: oneshot::Sender<Result<(), GuiError>>,
    },
    Input {
        surface_id: String,
        event: GuiInputEvent,
        result: oneshot::Sender<Result<(), GuiError>>,
    },
    Refresh {
        surface_id: Option<String>,
        force_keyframe: bool,
    },
    SetCodec(StreamCodec),
    SetDpiScale {
        dpi: u32,
        orientation: String,
    },
    SpawnedApp {
        surface_id: String,
        pid: u32,
        app_id: String,
        title: String,
    },
    ProcessExited {
        surface_id: String,
    },
}

#[derive(Clone, Debug)]
struct WaylandTrackedSurface {
    surface_id: String,
    pid: u32,
    app_id: String,
    title: String,
    width: u32,
    height: u32,
    sequence: u64,
    needs_full_frame: bool,
    last_frame_hash: Option<u64>,
    state: SurfaceLifecycleState,
}

impl WaylandTrackedSurface {
    fn snapshot(&self, state: SurfaceLifecycleState) -> RemoteSurface {
        RemoteSurface {
            surface_id: self.surface_id.clone(),
            app_id: self.app_id.clone(),
            title: self.title.clone(),
            x: 0,
            y: 0,
            width: self.width,
            height: self.height,
            state,
            is_transient: false,
            parent_surface_id: None,
            pid: Some(self.pid),
        }
    }

    fn notify(
        &self,
        lifecycle_tx: &broadcast::Sender<SurfaceLifecycleNotification>,
        state: SurfaceLifecycleState,
    ) {
        let _ = lifecycle_tx.send(SurfaceLifecycleNotification {
            surface: self.snapshot(state),
            state,
        });
    }
}

pub struct WaylandBackend {
    wayland_display: RwLock<String>,
    xwayland_display: RwLock<Option<String>>,
    runtime_dir: Mutex<Option<tempfile::TempDir>>,
    start_lock: Mutex<()>,
    running_apps: Arc<RwLock<HashMap<String, watch::Sender<()>>>>,
    running: Arc<AtomicBool>,
    compositor_child: RwLock<Option<tokio::process::Child>>,
    frame_tx: broadcast::Sender<SurfaceDamageFrame>,
    lifecycle_tx: broadcast::Sender<SurfaceLifecycleNotification>,
    surfaces: Arc<RwLock<HashMap<String, RemoteSurface>>>,
    processes: Arc<RwLock<HashMap<u32, ApplicationProcess>>>,
    cmd_tx: mpsc::Sender<WaylandCommand>,
    cmd_rx: Mutex<Option<mpsc::Receiver<WaylandCommand>>>,
    stream_codec: Arc<AtomicU8>,
    dpi_scale: Arc<AtomicU32>,
    orientation: Arc<RwLock<String>>,
}

impl WaylandBackend {
    #[must_use]
    pub fn new(wayland_display: Option<String>) -> Self {
        let display = wayland_display
            .filter(|d| !d.trim().is_empty())
            .unwrap_or_else(|| format!("kairo-wayland-{}", std::process::id()));
        let (frame_tx, _) = broadcast::channel(256);
        let (lifecycle_tx, _) = broadcast::channel(256);
        let (cmd_tx, cmd_rx) = mpsc::channel(256);

        Self {
            wayland_display: RwLock::new(display),
            xwayland_display: RwLock::new(None),
            runtime_dir: Mutex::new(None),
            start_lock: Mutex::new(()),
            running_apps: Arc::new(RwLock::new(HashMap::new())),
            running: Arc::new(AtomicBool::new(false)),
            compositor_child: RwLock::new(None),
            frame_tx,
            lifecycle_tx,
            surfaces: Arc::new(RwLock::new(HashMap::new())),
            processes: Arc::new(RwLock::new(HashMap::new())),
            cmd_tx,
            cmd_rx: Mutex::new(Some(cmd_rx)),
            stream_codec: Arc::new(AtomicU8::new(codec_to_u8(StreamCodec::RawRgba))),
            dpi_scale: Arc::new(AtomicU32::new(DEFAULT_DPI)),
            orientation: Arc::new(RwLock::new("portrait".to_string())),
        }
    }

    fn current_codec(&self) -> StreamCodec {
        u8_to_codec(self.stream_codec.load(Ordering::Relaxed))
    }

    async fn start_compositor(&self) -> Result<tempfile::TempDir, GuiError> {
        let mut builder = tempfile::Builder::new();
        builder.prefix("kairo-wl-");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            builder.permissions(std::fs::Permissions::from_mode(0o700));
        }
        let runtime = builder.tempdir().map_err(|e| {
            GuiError::SpawnError(format!("cannot create Wayland runtime directory: {e}"))
        })?;
        let runtime_dir = runtime.path();

        let compositor = detect_wayland_compositor().ok_or_else(|| {
            GuiError::CapabilityUnavailable(
                "Wayland compositor",
                "sway is required in PATH".to_string(),
            )
        })?;

        let sway_cfg_path = runtime_dir.join("kairo-sway.conf");
        if compositor == WaylandCompositor::Sway {
            let cfg = build_sway_headless_config(DEFAULT_WIDTH, DEFAULT_HEIGHT);
            std::fs::write(&sway_cfg_path, cfg).map_err(|e| {
                GuiError::SpawnError(format!(
                    "failed to write sway headless config {}: {e}",
                    sway_cfg_path.display()
                ))
            })?;
        }

        let spec = build_compositor_launch_spec(
            compositor,
            runtime_dir,
            Some(&sway_cfg_path),
            DEFAULT_WIDTH,
            DEFAULT_HEIGHT,
        );

        let mut cmd = tokio::process::Command::new(spec.program);
        cmd.args(&spec.args)
            .env_remove("DISPLAY")
            .env_remove("XAUTHORITY")
            .env_remove("WAYLAND_DISPLAY")
            .env_remove("WAYLAND_SOCKET")
            .env_remove("SWAYSOCK")
            .kill_on_drop(true);
        kairo_core::apply_unix_process_fallback(&mut cmd);
        for (k, v) in &spec.env {
            cmd.env(k, v);
        }
        cmd.stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null());

        let mut child = cmd.spawn().map_err(|e| {
            GuiError::SpawnError(format!(
                "failed to launch headless compositor {}: {e}",
                spec.program
            ))
        })?;

        for _ in 0..50 {
            if let (Some(display), Ok(xwayland)) = (
                list_wayland_sockets(runtime_dir).into_iter().next(),
                tokio::fs::read_to_string(runtime_dir.join(XWAYLAND_DISPLAY_FILE)).await,
            ) {
                validate_runtime(runtime_dir, &display).await?;
                *self.xwayland_display.write().await =
                    (!xwayland.trim().is_empty()).then(|| xwayland.trim().to_owned());
                *self.wayland_display.write().await = display;
                *self.compositor_child.write().await = Some(child);
                return Ok(runtime);
            }
            if child.try_wait().is_ok_and(|status| status.is_some()) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }

        Err(GuiError::ConnectionError(format!(
            "Wayland compositor {} did not initialize its private session",
            spec.program
        )))
    }
}

impl Drop for WaylandBackend {
    fn drop(&mut self) {
        self.running.store(false, Ordering::Relaxed);
        let child = self.compositor_child.get_mut();
        if let Some(child) = child {
            kairo_core::signal_kill_scoped(child.id(), None);
        }
    }
}

fn list_wayland_sockets(runtime_dir: &Path) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(runtime_dir) else {
        return Vec::new();
    };
    entries
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().to_string();
            if name.starts_with("wayland-") && !name.ends_with(".lock") {
                Some(name)
            } else {
                None
            }
        })
        .collect()
}

#[must_use]
pub fn detect_wayland_compositor() -> Option<WaylandCompositor> {
    select_compositor_from_availability(
        super::path_has_binary("sway"),
        super::path_has_binary("cage"),
    )
}

pub(super) fn check_dependencies() -> Result<(), GuiError> {
    for (capability, binary) in [
        ("Wayland compositor", "sway"),
        ("Wayland capture", "grim"),
        ("Wayland surface focus and pointer input", "swaymsg"),
        ("Wayland keyboard input", "wtype"),
    ] {
        if !super::path_has_binary(binary) {
            return Err(GuiError::CapabilityUnavailable(
                capability,
                format!("{binary} is required in PATH"),
            ));
        }
    }
    Ok(())
}

#[must_use]
pub fn select_compositor_from_availability(
    has_sway: bool,
    _has_cage: bool,
) -> Option<WaylandCompositor> {
    // Only Sway provides `swaymsg` multi-window IPC and output management;
    // avoid advertising Cage until a single-surface fallback without `swaymsg` exists.
    has_sway.then_some(WaylandCompositor::Sway)
}

#[must_use]
pub fn build_sway_headless_config(width: u32, height: u32) -> String {
    let w = width.max(320);
    let h = height.max(240);
    format!(
        "output * resolution {w}x{h}\nfocus_follows_mouse no\ndefault_border none\nworkspace_layout tabbed\n\
         exec printf '%s\\n' \"$DISPLAY\" > \"$XDG_RUNTIME_DIR/{XWAYLAND_DISPLAY_FILE}.tmp\" && mv \"$XDG_RUNTIME_DIR/{XWAYLAND_DISPLAY_FILE}.tmp\" \"$XDG_RUNTIME_DIR/{XWAYLAND_DISPLAY_FILE}\"\n"
    )
}

#[must_use]
pub fn build_wayland_app_env(
    runtime_dir: &Path,
    display: &str,
    xwayland_display: Option<&str>,
) -> Vec<(&'static str, std::ffi::OsString)> {
    let xwayland_display = xwayland_display.filter(|display| !display.trim().is_empty());
    let (gdk_backend, qt_platform) = if xwayland_display.is_some() {
        ("wayland,x11", "wayland;xcb")
    } else {
        ("wayland", "wayland")
    };
    let mut env = vec![
        ("XDG_RUNTIME_DIR", runtime_dir.as_os_str().to_owned()),
        ("XDG_SESSION_TYPE", "wayland".into()),
        ("WAYLAND_DISPLAY", display.into()),
        ("GDK_BACKEND", gdk_backend.into()),
        ("QT_QPA_PLATFORM", qt_platform.into()),
        ("MOZ_ENABLE_WAYLAND", "1".into()),
    ];
    if let Some(xwayland_display) = xwayland_display {
        env.push(("DISPLAY", xwayland_display.into()));
    }
    env
}

#[must_use]
pub fn build_compositor_launch_spec(
    compositor: WaylandCompositor,
    runtime_dir: &Path,
    sway_config: Option<&Path>,
    width: u32,
    height: u32,
) -> CompositorLaunchSpec {
    let mut env = vec![
        ("WLR_BACKENDS".to_string(), "headless".to_string()),
        ("WLR_LIBINPUT_NO_DEVICES".to_string(), "1".to_string()),
        ("WLR_RENDERER".to_string(), "pixman".to_string()),
        (
            "XDG_RUNTIME_DIR".to_string(),
            runtime_dir.to_string_lossy().to_string(),
        ),
        (
            "KAIRO_WAYLAND_INIT_SIZE".to_string(),
            format!("{width}x{height}"),
        ),
    ];

    let args = match compositor {
        WaylandCompositor::Sway => {
            if let Some(cfg) = sway_config {
                vec!["-c".to_string(), cfg.to_string_lossy().to_string()]
            } else {
                Vec::new()
            }
        }
        WaylandCompositor::Cage => {
            env.push(("XDG_SESSION_TYPE".to_string(), "wayland".to_string()));
            vec![
                "--".to_string(),
                "sleep".to_string(),
                "infinity".to_string(),
            ]
        }
    };

    CompositorLaunchSpec {
        program: compositor.binary(),
        args,
        env,
    }
}

#[must_use]
pub fn build_sway_output_args(output: &str, width: u32, height: u32, dpi: u32) -> Vec<String> {
    let w = width.max(320);
    let h = height.max(240);
    let scale = (f64::from(dpi.clamp(72, 480)) / 96.0).clamp(1.0, 3.0);
    vec![
        "output".to_string(),
        output.to_string(),
        "resolution".to_string(),
        format!("{w}x{h}"),
        "scale".to_string(),
        format!("{scale:.2}"),
    ]
}

#[must_use]
pub fn build_wlr_randr_args(output: &str, width: u32, height: u32, dpi: u32) -> Vec<String> {
    let w = width.max(320);
    let h = height.max(240);
    let scale = (f64::from(dpi.clamp(72, 480)) / 96.0).clamp(1.0, 3.0);
    vec![
        "--output".to_string(),
        output.to_string(),
        "--custom-mode".to_string(),
        format!("{w}x{h}"),
        "--scale".to_string(),
        format!("{scale:.2}"),
    ]
}

#[must_use]
pub fn map_web_key_to_wtype(key: &str) -> &str {
    match key {
        "Enter" => "Return",
        "Escape" => "Escape",
        "Backspace" => "BackSpace",
        "Tab" => "Tab",
        "ArrowUp" => "Up",
        "ArrowDown" => "Down",
        "ArrowLeft" => "Left",
        "ArrowRight" => "Right",
        "Control" => "Control_L",
        "Alt" => "Alt_L",
        "Shift" => "Shift_L",
        "Super" | "Meta" => "Super_L",
        "Home" => "Home",
        "End" => "End",
        "PageUp" => "Prior",
        "PageDown" => "Next",
        "Delete" => "Delete",
        " " => "space",
        other => other,
    }
}

#[must_use]
pub fn build_wtype_key_args(key: &str, pressed: bool) -> Vec<String> {
    let mapped = map_web_key_to_wtype(key);
    let flag = if pressed { "-P" } else { "-p" };
    vec![flag.to_string(), mapped.to_string()]
}

/// Parses a binary PPM (`P6`) image emitted by `grim -t ppm -` into `(width, height, rgba_bytes)`.
#[must_use]
pub fn parse_ppm_p6(bytes: &[u8]) -> Option<(u32, u32, Vec<u8>)> {
    if bytes.len() < 9 || &bytes[..2] != b"P6" {
        return None;
    }

    let mut pos = 2usize;
    let mut tokens = [0u32; 3];
    let mut found = 0usize;

    while found < 3 && pos < bytes.len() {
        while pos < bytes.len() && bytes[pos].is_ascii_whitespace() {
            pos += 1;
        }
        if pos < bytes.len() && bytes[pos] == b'#' {
            while pos < bytes.len() && bytes[pos] != b'\n' {
                pos += 1;
            }
            continue;
        }
        let start = pos;
        while pos < bytes.len() && bytes[pos].is_ascii_digit() {
            pos += 1;
        }
        if start == pos {
            return None;
        }
        let token_str = std::str::from_utf8(&bytes[start..pos]).ok()?;
        tokens[found] = token_str.parse::<u32>().ok()?;
        found += 1;
    }

    if found < 3 || pos >= bytes.len() || !bytes[pos].is_ascii_whitespace() {
        return None;
    }
    pos += 1; // single whitespace separator before binary raster data

    let width = tokens[0];
    let height = tokens[1];
    let maxval = tokens[2];
    if width == 0 || height == 0 || maxval == 0 || maxval > 255 {
        return None;
    }

    let pixel_count = (width as usize).checked_mul(height as usize)?;
    let rgb_len = pixel_count.checked_mul(3)?;
    let rgb = bytes.get(pos..pos.checked_add(rgb_len)?)?;

    let mut rgba = Vec::with_capacity(pixel_count.checked_mul(4)?);
    for chunk in rgb.as_chunks::<3>().0 {
        rgba.push(chunk[0]);
        rgba.push(chunk[1]);
        rgba.push(chunk[2]);
        rgba.push(255);
    }

    Some((width, height, rgba))
}

#[must_use]
pub fn rgba_to_bgra(rgba: &[u8]) -> Vec<u8> {
    let mut bgra = rgba.to_vec();
    for px in bgra.as_chunks_mut::<4>().0 {
        px.swap(0, 2);
    }
    bgra
}

fn fnv1a64(bytes: &[u8]) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for &b in bytes {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    hash
}

fn codec_to_u8(codec: StreamCodec) -> u8 {
    match codec {
        StreamCodec::RawRgba => 0,
        StreamCodec::H264 => 1,
    }
}

fn u8_to_codec(val: u8) -> StreamCodec {
    match val {
        1 => StreamCodec::H264,
        _ => StreamCodec::RawRgba,
    }
}

async fn validate_runtime(runtime_dir: &Path, display: &str) -> Result<(), GuiError> {
    let sway_socket = sway_ipc_socket(runtime_dir).ok_or_else(|| {
        GuiError::CapabilityUnavailable(
            "Wayland surface focus and pointer input",
            "the private Sway IPC socket is missing".to_string(),
        )
    })?;
    for (capability, program, args) in [
        ("Wayland capture", "grim", &["-t", "ppm", "-"][..]),
        ("Wayland keyboard input", "wtype", &["-s", "1"][..]),
        (
            "Wayland surface focus and pointer input",
            "swaymsg",
            &["seat", "-", "cursor", "set", "0", "0"][..],
        ),
    ] {
        let mut command = tokio::process::Command::new(program);
        if program == "swaymsg" {
            command.arg("-s").arg(&sway_socket);
        }
        command
            .args(args)
            .env("XDG_RUNTIME_DIR", runtime_dir)
            .env("WAYLAND_DISPLAY", display)
            .env_remove("WAYLAND_SOCKET")
            .env_remove("SWAYSOCK")
            .kill_on_drop(true);
        let result = tokio::time::timeout(PROBE_TIMEOUT, command.output()).await;
        match result {
            Ok(Ok(output))
                if output.status.success()
                    && (program != "grim" || parse_ppm_p6(&output.stdout).is_some()) => {}
            Ok(Ok(output)) => {
                return Err(GuiError::CapabilityUnavailable(
                    capability,
                    format!(
                        "{program} probe failed: {}",
                        String::from_utf8_lossy(&output.stderr).trim()
                    ),
                ));
            }
            Ok(Err(error)) => {
                return Err(GuiError::CapabilityUnavailable(
                    capability,
                    format!("{program}: {error}"),
                ));
            }
            Err(_) => {
                return Err(GuiError::CapabilityUnavailable(
                    capability,
                    format!("{program} probe timed out"),
                ));
            }
        }
    }
    Ok(())
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
struct ViewRect {
    x: i32,
    y: i32,
    width: u32,
    height: u32,
}

#[derive(Debug, Deserialize)]
struct SwayNode {
    id: u64,
    pid: Option<i64>,
    focused: bool,
    rect: ViewRect,
    #[serde(default)]
    nodes: Vec<Self>,
    #[serde(default)]
    floating_nodes: Vec<Self>,
}

impl SwayNode {
    fn pid(&self) -> Option<u32> {
        u32::try_from(self.pid?).ok().filter(|pid| *pid > 0)
    }

    fn find_view(&self, matches: &impl Fn(&Self, u32) -> bool) -> Option<&Self> {
        if self.pid().is_some_and(|pid| matches(self, pid)) {
            return Some(self);
        }
        self.nodes
            .iter()
            .chain(&self.floating_nodes)
            .find_map(|node| node.find_view(matches))
    }
}

fn process_belongs_to(mut pid: u32, app_pid: u32) -> bool {
    for _ in 0..64 {
        if pid == app_pid {
            return true;
        }
        let Ok(stat) = std::fs::read_to_string(format!("/proc/{pid}/stat")) else {
            return false;
        };
        let Some(parent) = stat
            .rsplit_once(')')
            .and_then(|(_, fields)| fields.split_whitespace().nth(1))
            .and_then(|value| value.parse::<u32>().ok())
        else {
            return false;
        };
        if parent <= 1 || parent == pid {
            return false;
        }
        pid = parent;
    }
    false
}

fn capture_grim_frame(
    runtime_dir: &Path,
    display: &str,
    rect: ViewRect,
) -> Option<(u32, u32, Vec<u8>)> {
    if rect.width == 0 || rect.height == 0 {
        return None;
    }
    let geometry = format!("{},{} {}x{}", rect.x, rect.y, rect.width, rect.height);
    let output = wayland_tool("grim", runtime_dir, display)?
        .args(["-g", &geometry, "-s", "1", "-t", "ppm", "-"])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    parse_ppm_p6(&output.stdout)
}

fn sway_ipc_socket(runtime_dir: &Path) -> Option<std::path::PathBuf> {
    std::fs::read_dir(runtime_dir)
        .ok()?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .find(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with("sway-ipc.") && name.ends_with(".sock"))
        })
}

fn wayland_tool(program: &str, runtime_dir: &Path, display: &str) -> Option<std::process::Command> {
    let mut command = std::process::Command::new(program);
    if program == "swaymsg" {
        command.arg("-s").arg(sway_ipc_socket(runtime_dir)?);
    }
    command
        .env("XDG_RUNTIME_DIR", runtime_dir)
        .env("WAYLAND_DISPLAY", display)
        .env_remove("WAYLAND_SOCKET")
        .env_remove("SWAYSOCK")
        .stderr(std::process::Stdio::null());
    Some(command)
}

fn sway_tree(runtime_dir: &Path, display: &str) -> Option<SwayNode> {
    let output = wayland_tool("swaymsg", runtime_dir, display)?
        .args(["-r", "-t", "get_tree"])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    serde_json::from_slice(&output.stdout).ok()
}

fn run_wayland_tool(program: &str, args: &[String], runtime_dir: &Path, display: &str) -> bool {
    wayland_tool(program, runtime_dir, display).is_some_and(|mut command| {
        command
            .args(args)
            .stdout(std::process::Stdio::null())
            .status()
            .is_ok_and(|status| status.success())
    })
}

fn apply_wayland_resize(runtime_dir: &Path, display: &str, width: u32, height: u32, dpi: u32) {
    let sway_args = build_sway_output_args(DEFAULT_WAYLAND_OUTPUT, width, height, dpi);
    if run_wayland_tool("swaymsg", &sway_args, runtime_dir, display) {
        return;
    }
    let wlr_args = build_wlr_randr_args(DEFAULT_WAYLAND_OUTPUT, width, height, dpi);
    let _ = run_wayland_tool("wlr-randr", &wlr_args, runtime_dir, display);
}

fn dispatch_wayland_input(
    runtime_dir: &Path,
    display: &str,
    rect: ViewRect,
    event: GuiInputEvent,
) -> Result<(), GuiError> {
    let run = |program, args: &[String]| {
        run_wayland_tool(program, args, runtime_dir, display)
            .then_some(())
            .ok_or_else(|| {
                GuiError::CapabilityUnavailable(
                    "Wayland input",
                    format!("{program} could not inject input"),
                )
            })
    };
    let cursor = |args: &[String]| {
        let mut command = vec!["seat".into(), "-".into(), "cursor".into()];
        command.extend_from_slice(args);
        run("swaymsg", &command)
    };
    let move_cursor = |x: i32, y: i32| {
        let x = x.clamp(0, rect.width.saturating_sub(1) as i32);
        let y = y.clamp(0, rect.height.saturating_sub(1) as i32);
        cursor(&[
            "set".into(),
            rect.x.saturating_add(x).to_string(),
            rect.y.saturating_add(y).to_string(),
        ])
    };
    let click = |button, pressed| {
        let button = match button {
            2 => "button273",
            1 => "button274",
            _ => "button272",
        };
        cursor(&[
            (if pressed { "press" } else { "release" }).into(),
            button.into(),
        ])
    };

    match event {
        GuiInputEvent::MouseMove { x, y } => move_cursor(x, y),
        GuiInputEvent::MouseDown { button, x, y } => {
            move_cursor(x, y)?;
            click(button, true)
        }
        GuiInputEvent::MouseUp { button, x, y } => {
            move_cursor(x, y)?;
            click(button, false)
        }
        GuiInputEvent::KeyDown { key, .. } => run("wtype", &build_wtype_key_args(&key, true)),
        GuiInputEvent::KeyUp { key, .. } => run("wtype", &build_wtype_key_args(&key, false)),
        GuiInputEvent::TextInput { text } => run("wtype", &["--".into(), text]),
        GuiInputEvent::Wheel { .. } => Err(GuiError::CapabilityUnavailable(
            "Wayland wheel input",
            "the private headless seat has no scroll input device".to_string(),
        )),
        GuiInputEvent::Touch { action, x, y, .. } => {
            move_cursor(x, y)?;
            match action.to_ascii_lowercase().as_str() {
                "touchstart" | "down" => click(0, true),
                "touchend" | "touchcancel" | "up" | "cancel" => click(0, false),
                _ => Ok(()),
            }
        }
    }
}

fn sync_focus(
    tracked: &mut HashMap<String, WaylandTrackedSurface>,
    surfaces: &RwLock<HashMap<String, RemoteSurface>>,
    lifecycle_tx: &broadcast::Sender<SurfaceLifecycleNotification>,
    active: &mut Option<String>,
    target: Option<String>,
) {
    if *active == target {
        return;
    }
    let mut surfaces = surfaces.blocking_write();
    if let Some(previous) = active.as_ref().and_then(|id| tracked.get_mut(id)) {
        previous.state = SurfaceLifecycleState::Unfocused;
        surfaces.insert(
            previous.surface_id.clone(),
            previous.snapshot(previous.state),
        );
        previous.notify(lifecycle_tx, previous.state);
    }
    if let Some(next) = target.as_ref().and_then(|id| tracked.get_mut(id)) {
        next.state = SurfaceLifecycleState::Focused;
        next.needs_full_frame = true;
        surfaces.insert(next.surface_id.clone(), next.snapshot(next.state));
        next.notify(lifecycle_tx, next.state);
    }
    *active = target;
}

#[async_trait]
impl RemoteGuiBackend for WaylandBackend {
    fn backend_name(&self) -> &'static str {
        "wayland-wlroots"
    }

    async fn start(&self) -> Result<(), GuiError> {
        let _start = self.start_lock.lock().await;
        if self.running.load(Ordering::Relaxed) {
            if let Some(child) = self.compositor_child.write().await.as_mut()
                && let Some(status) = child
                    .try_wait()
                    .map_err(|e| GuiError::ConnectionError(e.to_string()))?
            {
                return Err(GuiError::ConnectionError(format!(
                    "the private Wayland compositor exited with {status}"
                )));
            }
            return Ok(());
        }

        check_dependencies()?;
        let runtime = self.start_compositor().await?;
        let runtime_dir = runtime.path().to_path_buf();
        *self.runtime_dir.lock().await = Some(runtime);

        let cmd_rx_opt = self.cmd_rx.lock().await.take();
        let Some(mut cmd_rx) = cmd_rx_opt else {
            if let Some(mut child) = self.compositor_child.write().await.take() {
                kairo_core::signal_kill_scoped(child.id(), None);
                let _ = child.kill().await;
            }
            *self.runtime_dir.lock().await = None;
            *self.xwayland_display.write().await = None;
            self.wayland_display.write().await.clear();
            return Err(GuiError::BackendError(
                "Wayland command receiver is unavailable".to_string(),
            ));
        };

        self.running.store(true, Ordering::Relaxed);
        let running_clone = self.running.clone();
        let display_name = self.wayland_display.read().await.clone();
        let dpi_atomic = self.dpi_scale.clone();
        let codec_atomic = self.stream_codec.clone();
        let frame_tx = self.frame_tx.clone();
        let lifecycle_tx = self.lifecycle_tx.clone();
        let surfaces_store = self.surfaces.clone();
        let h264_available = is_ffmpeg_x264_available();

        std::thread::spawn(move || {
            let mut tracked: HashMap<String, WaylandTrackedSurface> = HashMap::new();
            let mut encoders: HashMap<String, H264StreamEncoder> = HashMap::new();
            let mut active_surface = None;

            while running_clone.load(Ordering::Relaxed) {
                while let Ok(cmd) = cmd_rx.try_recv() {
                    match cmd {
                        WaylandCommand::SpawnedApp {
                            surface_id,
                            pid,
                            app_id,
                            title,
                        } => {
                            let entry = WaylandTrackedSurface {
                                surface_id: surface_id.clone(),
                                pid,
                                app_id: app_id.clone(),
                                title: title.clone(),
                                width: DEFAULT_WIDTH,
                                height: DEFAULT_HEIGHT,
                                sequence: 0,
                                needs_full_frame: true,
                                last_frame_hash: None,
                                state: SurfaceLifecycleState::Created,
                            };
                            surfaces_store
                                .blocking_write()
                                .insert(surface_id.clone(), entry.snapshot(entry.state));
                            entry.notify(&lifecycle_tx, entry.state);
                            tracked.insert(surface_id, entry);
                        }
                        WaylandCommand::Configure {
                            surface_id,
                            width,
                            height,
                            scale_dpi,
                            orientation,
                        } => {
                            debug!(%surface_id, %orientation, scale_dpi, width, height, "configuring Wayland output");
                            let effective_dpi = if scale_dpi > 0 {
                                dpi_atomic.store(scale_dpi, Ordering::Relaxed);
                                scale_dpi
                            } else {
                                dpi_atomic.load(Ordering::Relaxed)
                            };
                            apply_wayland_resize(
                                &runtime_dir,
                                &display_name,
                                width,
                                height,
                                effective_dpi,
                            );
                            if let Some(surf) = tracked.get_mut(&surface_id) {
                                surf.width = width.max(320);
                                surf.height = height.max(240);
                                surf.needs_full_frame = true;
                                encoders.remove(&surface_id);
                                surfaces_store
                                    .blocking_write()
                                    .insert(surface_id, surf.snapshot(surf.state));
                                surf.notify(&lifecycle_tx, SurfaceLifecycleState::Configured);
                            }
                        }
                        WaylandCommand::SetCodec(new_codec) => {
                            codec_atomic.store(codec_to_u8(new_codec), Ordering::Relaxed);
                            if new_codec != StreamCodec::H264 {
                                encoders.clear();
                            }
                            for enc in encoders.values_mut() {
                                enc.force_keyframe();
                            }
                            for surf in tracked.values_mut() {
                                surf.needs_full_frame = true;
                            }
                        }
                        WaylandCommand::SetDpiScale { dpi, orientation } => {
                            debug!(dpi, %orientation, "updating Wayland display dpi scale");
                            if dpi > 0 {
                                dpi_atomic.store(dpi, Ordering::Relaxed);
                            }
                        }
                        WaylandCommand::Focus { surface_id, result } => {
                            let outcome = tracked
                                .get(&surface_id)
                                .ok_or_else(|| GuiError::SurfaceNotFound(surface_id.clone()))
                                .and_then(|surface| {
                                    let tree = sway_tree(&runtime_dir, &display_name);
                                    let view =
                                        tree.as_ref()
                                            .and_then(|tree| {
                                                tree.find_view(&|node, pid| {
                                                    node.focused
                                                        && process_belongs_to(pid, surface.pid)
                                                })
                                                .or_else(|| {
                                                    tree.find_view(&|_, pid| {
                                                        process_belongs_to(pid, surface.pid)
                                                    })
                                                })
                                            })
                                            .ok_or_else(|| {
                                                GuiError::BackendError(format!(
                                                    "no compositor window for surface {surface_id}"
                                                ))
                                            })?;
                                    let args =
                                        vec![format!("[con_id={}]", view.id), "focus".into()];
                                    let focused = view.focused
                                        || (run_wayland_tool(
                                            "swaymsg",
                                            &args,
                                            &runtime_dir,
                                            &display_name,
                                        ) && sway_tree(&runtime_dir, &display_name)
                                            .is_some_and(|tree| {
                                                tree.find_view(&|node, _| node.focused)
                                                    .is_some_and(|node| node.id == view.id)
                                            }));
                                    if !focused {
                                        return Err(GuiError::BackendError(format!(
                                            "Sway could not focus surface {surface_id}"
                                        )));
                                    }
                                    Ok(())
                                });
                            if outcome.is_ok() {
                                sync_focus(
                                    &mut tracked,
                                    &surfaces_store,
                                    &lifecycle_tx,
                                    &mut active_surface,
                                    Some(surface_id),
                                );
                            }
                            let _ = result.send(outcome);
                        }
                        WaylandCommand::Input {
                            surface_id,
                            event,
                            result,
                        } => {
                            let outcome = tracked
                                .get(&surface_id)
                                .ok_or_else(|| GuiError::SurfaceNotFound(surface_id.clone()))
                                .and_then(|surface| {
                                    let tree = sway_tree(&runtime_dir, &display_name);
                                    let view = tree
                                        .as_ref()
                                        .and_then(|tree| {
                                            tree.find_view(&|node, pid| {
                                                node.focused && process_belongs_to(pid, surface.pid)
                                            })
                                        })
                                        .ok_or_else(|| {
                                            GuiError::BackendError(format!(
                                                "Wayland surface {surface_id} is not focused"
                                            ))
                                        })?;
                                    dispatch_wayland_input(
                                        &runtime_dir,
                                        &display_name,
                                        view.rect,
                                        event,
                                    )
                                });
                            let _ = result.send(outcome);
                        }
                        WaylandCommand::Refresh {
                            surface_id,
                            force_keyframe,
                        } => {
                            for (sid, surf) in &mut tracked {
                                if surface_id.as_deref().is_none_or(|id| id == sid.as_str()) {
                                    surf.needs_full_frame = true;
                                    if force_keyframe && let Some(enc) = encoders.get_mut(sid) {
                                        enc.force_keyframe();
                                    }
                                }
                            }
                        }
                        WaylandCommand::ProcessExited { surface_id } => {
                            encoders.remove(&surface_id);
                            if let Some(surf) = tracked.remove(&surface_id) {
                                if active_surface.as_deref() == Some(&surface_id) {
                                    active_surface = None;
                                }
                                surfaces_store.blocking_write().remove(&surface_id);
                                surf.notify(&lifecycle_tx, SurfaceLifecycleState::Destroyed);
                            }
                        }
                    }
                }

                if !tracked.is_empty() {
                    let tree = sway_tree(&runtime_dir, &display_name);
                    let active_view = tree
                        .as_ref()
                        .and_then(|tree| tree.find_view(&|node, _| node.focused));
                    let target = active_view.and_then(|view| {
                        tracked
                            .values()
                            .find(|surface| {
                                view.pid()
                                    .is_some_and(|pid| process_belongs_to(pid, surface.pid))
                            })
                            .map(|surface| surface.surface_id.clone())
                    });
                    sync_focus(
                        &mut tracked,
                        &surfaces_store,
                        &lifecycle_tx,
                        &mut active_surface,
                        target,
                    );

                    if let Some(view) = active_view
                        && let Some(surf) =
                            active_surface.as_ref().and_then(|id| tracked.get_mut(id))
                        && let Some((w, h, rgba)) =
                            capture_grim_frame(&runtime_dir, &display_name, view.rect)
                        && sway_tree(&runtime_dir, &display_name).is_some_and(|tree| {
                            tree.find_view(&|node, _| node.focused)
                                .is_some_and(|focused| {
                                    focused.id == view.id && focused.rect == view.rect
                                })
                        })
                    {
                        let active_codec = u8_to_codec(codec_atomic.load(Ordering::Relaxed));
                        let use_h264 = active_codec == StreamCodec::H264 && h264_available;
                        let frame_hash = fnv1a64(&rgba);
                        let timestamp_us = SystemTime::now()
                            .duration_since(UNIX_EPOCH)
                            .unwrap_or_default()
                            .as_micros() as u64;

                        let changed = surf.last_frame_hash != Some(frame_hash);
                        if surf.needs_full_frame || changed {
                            surf.last_frame_hash = Some(frame_hash);
                            if surf.width != w || surf.height != h {
                                surf.width = w;
                                surf.height = h;
                                surfaces_store
                                    .blocking_write()
                                    .insert(surf.surface_id.clone(), surf.snapshot(surf.state));
                                encoders.remove(&surf.surface_id);
                                surf.needs_full_frame = true;
                            }
                            let force_idr = surf.needs_full_frame;

                            if use_h264 {
                                let bgra = rgba_to_bgra(&rgba);
                                let enc_res = if let Some(enc) = encoders.get_mut(&surf.surface_id)
                                {
                                    if force_idr {
                                        enc.force_keyframe();
                                    }
                                    enc.encode_bgra(&bgra, w, h)
                                } else {
                                    match H264StreamEncoder::new(w, h, DEFAULT_FPS_HINT) {
                                        Ok(mut enc) => {
                                            let out = enc.encode_bgra(&bgra, w, h);
                                            encoders.insert(surf.surface_id.clone(), enc);
                                            out
                                        }
                                        Err(e) => Err(e),
                                    }
                                };

                                match enc_res {
                                    Ok(Some(au)) => {
                                        surf.sequence += 1;
                                        if au.is_keyframe {
                                            surf.needs_full_frame = false;
                                        }
                                        let _ = frame_tx.send(SurfaceDamageFrame {
                                            surface_id: surf.surface_id.clone(),
                                            sequence: surf.sequence,
                                            x: 0,
                                            y: 0,
                                            width: au.width,
                                            height: au.height,
                                            codec: "h264".to_string(),
                                            data: au.data,
                                            timestamp_us,
                                            is_full_frame: au.is_keyframe,
                                            is_keyframe: au.is_keyframe,
                                            fps_hint: DEFAULT_FPS_HINT,
                                        });
                                        std::thread::sleep(Duration::from_millis(33));
                                        continue;
                                    }
                                    Ok(None) => {
                                        std::thread::sleep(Duration::from_millis(33));
                                        continue;
                                    }
                                    Err(e) => {
                                        warn!(surface_id = %surf.surface_id, error = %e, "Wayland H.264 encode failed, falling back to raw_rgba");
                                        encoders.remove(&surf.surface_id);
                                    }
                                }
                            }

                            surf.sequence += 1;
                            surf.needs_full_frame = false;
                            let _ = frame_tx.send(SurfaceDamageFrame {
                                surface_id: surf.surface_id.clone(),
                                sequence: surf.sequence,
                                x: 0,
                                y: 0,
                                width: w,
                                height: h,
                                codec: "raw_rgba".to_string(),
                                data: rgba,
                                timestamp_us,
                                is_full_frame: true,
                                is_keyframe: true,
                                fps_hint: DEFAULT_FPS_HINT,
                            });
                        }
                    }
                }

                std::thread::sleep(Duration::from_millis(33));
            }
        });

        let active_display = self.wayland_display.read().await.clone();
        info!(
            wayland_display = %active_display,
            codec = %self.current_codec().as_str(),
            h264_available,
            "Wayland Remote GUI Backend initialized and running"
        );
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
        exec: &str,
        args: &[String],
        working_directory: &str,
        owner_id: Option<&str>,
    ) -> Result<u32, GuiError> {
        let mut parts = exec.split_whitespace();
        let binary = parts.next().unwrap_or(app_id);
        let mut resolved_args: Vec<String> = parts
            .filter(|arg| !arg.starts_with('%'))
            .map(ToString::to_string)
            .collect();
        for arg in args {
            resolved_args.push(arg.clone());
        }

        let display_name = self.wayland_display.read().await.clone();
        let dpi = self.dpi_scale.load(Ordering::Relaxed);
        let scale_factor = (f64::from(dpi) / 96.0).clamp(1.0, 3.0);

        let runtime = self.runtime_dir.lock().await;
        let runtime_dir = runtime.as_ref().ok_or_else(|| {
            GuiError::ConnectionError("Wayland backend is not running".to_string())
        })?;
        let xwayland_display = self.xwayland_display.read().await;
        let mut app_env = build_wayland_app_env(
            runtime_dir.path(),
            &display_name,
            xwayland_display.as_deref(),
        );
        if scale_factor > 1.05 {
            app_env.push(("QT_SCALE_FACTOR", format!("{scale_factor:.2}").into()));
            app_env.push(("GDK_DPI_SCALE", format!("{scale_factor:.2}").into()));
        }

        let use_systemd_scope = kairo_core::systemd_user_scope_available();
        let (program, args) = if use_systemd_scope {
            ("env", &[][..])
        } else {
            (binary, resolved_args.as_slice())
        };
        let (mut cmd, scope_unit) = kairo_core::build_scoped_tokio_command(
            kairo_core::ScopeCategory::App,
            app_id,
            program,
            args,
            256,
        );
        let clear = ["WAYLAND_SOCKET", "SWAYSOCK", "XAUTHORITY", "DISPLAY"];
        if use_systemd_scope {
            // systemd-run needs the user runtime directory to connect to its manager.
            // Apply the private compositor environment after entering the scope.
            for key in clear {
                cmd.args(["-u", key]);
            }
            cmd.arg("--");
            for (key, value) in app_env {
                let mut assignment = std::ffi::OsString::from(key);
                assignment.push("=");
                assignment.push(value);
                cmd.arg(assignment);
            }
            cmd.arg(binary).args(&resolved_args);
        } else {
            for key in clear {
                cmd.env_remove(key);
            }
            cmd.envs(app_env);
        }
        if !working_directory.is_empty() {
            cmd.current_dir(working_directory);
        }
        cmd.kill_on_drop(true);

        let mut child = cmd
            .spawn()
            .map_err(|e| GuiError::SpawnError(format!("Failed to spawn {exec}: {e}")))?;

        let pid = child.id().unwrap_or(0);
        let surface_id = format!("wl-{pid}-{}", uuid::Uuid::new_v4().simple());
        let start_time = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();

        let app_proc = ApplicationProcess {
            pid,
            app_id: app_id.to_string(),
            state: "running".to_string(),
            start_time,
            exit_code: None,
            surface_ids: vec![surface_id.clone()],
            owner_id: owner_id.map(ToString::to_string),
        };

        self.processes.write().await.insert(pid, app_proc);
        let (close, shutdown) = watch::channel(());
        self.running_apps
            .write()
            .await
            .insert(surface_id.clone(), close);

        let _ = self
            .cmd_tx
            .send(WaylandCommand::SpawnedApp {
                surface_id: surface_id.clone(),
                pid,
                app_id: app_id.to_string(),
                title: app_id.to_string(),
            })
            .await;

        let cmd_tx_clone = self.cmd_tx.clone();
        let running_apps = Arc::downgrade(&self.running_apps);
        let processes_clone = self.processes.clone();
        tokio::spawn(async move {
            let status =
                super::wait_for_app(&mut child, pid, scope_unit.as_deref(), shutdown).await;
            let exit_code = status.ok().and_then(|s| s.code());
            if let Some(running_apps) = running_apps.upgrade() {
                running_apps.write().await.remove(&surface_id);
            }
            if let Some(p) = processes_clone.write().await.get_mut(&pid) {
                p.state = "exited".to_string();
                p.exit_code = exit_code;
            }
            let _ = cmd_tx_clone
                .send(WaylandCommand::ProcessExited { surface_id })
                .await;
        });

        Ok(pid)
    }

    async fn configure_surface(
        &self,
        surface_id: &str,
        x: i32,
        y: i32,
        width: u32,
        height: u32,
    ) -> Result<(), GuiError> {
        let dpi = self.dpi_scale.load(Ordering::Relaxed);
        let orient = self.orientation.read().await.clone();
        self.configure_surface_display(surface_id, x, y, width, height, dpi, &orient)
            .await
    }

    async fn configure_surface_display(
        &self,
        surface_id: &str,
        _x: i32,
        _y: i32,
        width: u32,
        height: u32,
        scale_dpi: u32,
        orientation: &str,
    ) -> Result<(), GuiError> {
        if !orientation.trim().is_empty() {
            let mut lock = self.orientation.write().await;
            *lock = orientation.to_string();
        }
        if scale_dpi > 0 {
            self.dpi_scale.store(scale_dpi, Ordering::Relaxed);
        }
        self.cmd_tx
            .send(WaylandCommand::Configure {
                surface_id: surface_id.to_string(),
                width,
                height,
                scale_dpi,
                orientation: orientation.to_string(),
            })
            .await
            .map_err(|e| GuiError::BackendError(e.to_string()))
    }

    async fn set_stream_codec(&self, codec: StreamCodec) -> Result<(), GuiError> {
        self.stream_codec
            .store(codec_to_u8(codec), Ordering::Relaxed);
        let _ = self.cmd_tx.send(WaylandCommand::SetCodec(codec)).await;
        Ok(())
    }

    async fn set_dpi_scale(&self, dpi: u32, orientation: &str) -> Result<(), GuiError> {
        if !orientation.trim().is_empty() {
            let mut lock = self.orientation.write().await;
            *lock = orientation.to_string();
        }
        if dpi > 0 {
            self.dpi_scale.store(dpi, Ordering::Relaxed);
        }
        let _ = self
            .cmd_tx
            .send(WaylandCommand::SetDpiScale {
                dpi,
                orientation: orientation.to_string(),
            })
            .await;
        Ok(())
    }

    async fn focus_surface(&self, surface_id: &str) -> Result<(), GuiError> {
        if !self.surfaces.read().await.contains_key(surface_id) {
            return Err(GuiError::SurfaceNotFound(surface_id.to_string()));
        }
        let (result, response) = oneshot::channel();
        self.cmd_tx
            .send(WaylandCommand::Focus {
                surface_id: surface_id.to_string(),
                result,
            })
            .await
            .map_err(|e| GuiError::BackendError(e.to_string()))?;
        response
            .await
            .map_err(|e| GuiError::BackendError(e.to_string()))?
    }

    async fn send_input(&self, surface_id: &str, event: GuiInputEvent) -> Result<(), GuiError> {
        if !self.surfaces.read().await.contains_key(surface_id) {
            return Err(GuiError::SurfaceNotFound(surface_id.to_string()));
        }
        let (result, response) = oneshot::channel();
        self.cmd_tx
            .send(WaylandCommand::Input {
                surface_id: surface_id.to_string(),
                event,
                result,
            })
            .await
            .map_err(|e| GuiError::BackendError(e.to_string()))?;
        response
            .await
            .map_err(|e| GuiError::BackendError(e.to_string()))?
    }

    async fn close_surface(&self, surface_id: &str) -> Result<bool, GuiError> {
        Ok(self.running_apps.write().await.remove(surface_id).is_some())
    }

    async fn list_surfaces(&self) -> Vec<RemoteSurface> {
        self.surfaces.read().await.values().cloned().collect()
    }

    async fn list_processes(&self) -> Vec<ApplicationProcess> {
        self.processes.read().await.values().cloned().collect()
    }

    async fn refresh_surface(&self, surface_id: Option<&str>) -> Result<(), GuiError> {
        self.cmd_tx
            .send(WaylandCommand::Refresh {
                surface_id: surface_id.map(ToString::to_string),
                force_keyframe: false,
            })
            .await
            .map_err(|e| GuiError::BackendError(e.to_string()))
    }

    async fn request_keyframe(&self, surface_id: Option<&str>) -> Result<(), GuiError> {
        self.cmd_tx
            .send(WaylandCommand::Refresh {
                surface_id: surface_id.map(ToString::to_string),
                force_keyframe: true,
            })
            .await
            .map_err(|e| GuiError::BackendError(e.to_string()))
    }

    fn subscribe_frames(&self) -> broadcast::Receiver<SurfaceDamageFrame> {
        self.frame_tx.subscribe()
    }

    fn subscribe_lifecycle(&self) -> broadcast::Receiver<SurfaceLifecycleNotification> {
        self.lifecycle_tx.subscribe()
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn parses_valid_ppm_p6_with_comments() {
        let mut ppm = b"P6\n# grim capture\n2 1\n255\n".to_vec();
        ppm.extend_from_slice(&[10, 20, 30, 40, 50, 60]);

        let (w, h, rgba) = parse_ppm_p6(&ppm).expect("should parse P6");
        assert_eq!((w, h), (2, 1));
        assert_eq!(rgba, vec![10, 20, 30, 255, 40, 50, 60, 255]);
    }

    #[test]
    fn rejects_invalid_ppm_headers_or_truncated_raster() {
        assert!(parse_ppm_p6(b"P3\n1 1\n255\n1 2 3").is_none());
        assert!(parse_ppm_p6(b"P6\n2 2\n255\n123").is_none());
        assert!(parse_ppm_p6(b"P6\n0 2\n255\n").is_none());
        assert!(parse_ppm_p6(b"P6\n1 1\n65535\n123456").is_none());
    }

    #[test]
    fn converts_rgba_to_bgra() {
        assert_eq!(
            rgba_to_bgra(&[1, 2, 3, 255, 10, 20, 30, 128]),
            vec![3, 2, 1, 255, 30, 20, 10, 128]
        );
    }

    #[test]
    fn requires_sway_compositor_for_multi_window_ipc() {
        assert_eq!(
            select_compositor_from_availability(true, true),
            Some(WaylandCompositor::Sway)
        );
        assert_eq!(select_compositor_from_availability(false, true), None);
        assert_eq!(select_compositor_from_availability(false, false), None);
    }

    #[test]
    fn builds_headless_compositor_launch_spec() {
        let rt = Path::new("/tmp/test-runtime");
        let cfg = Path::new("/tmp/test-runtime/kairo-sway.conf");
        let spec = build_compositor_launch_spec(WaylandCompositor::Sway, rt, Some(cfg), 1080, 2400);
        assert_eq!(spec.program, "sway");
        assert_eq!(spec.args, vec!["-c", "/tmp/test-runtime/kairo-sway.conf"]);
        assert!(
            spec.env
                .contains(&("WLR_BACKENDS".to_string(), "headless".to_string()))
        );
        assert!(
            spec.env
                .contains(&("WLR_LIBINPUT_NO_DEVICES".to_string(), "1".to_string()))
        );
        assert!(
            spec.env
                .contains(&("WLR_RENDERER".to_string(), "pixman".to_string()))
        );

        let cage_spec = build_compositor_launch_spec(WaylandCompositor::Cage, rt, None, 1280, 720);
        assert_eq!(cage_spec.program, "cage");
        assert_eq!(cage_spec.args, vec!["--", "sleep", "infinity"]);
    }

    #[test]
    fn builds_output_resize_and_wtype_args() {
        let sway = build_sway_output_args("HEADLESS-1", 1080, 2400, 192);
        assert_eq!(
            sway,
            vec![
                "output",
                "HEADLESS-1",
                "resolution",
                "1080x2400",
                "scale",
                "2.00"
            ]
        );

        let wlr = build_wlr_randr_args("HEADLESS-1", 200, 100, 96);
        assert_eq!(
            wlr,
            vec![
                "--output",
                "HEADLESS-1",
                "--custom-mode",
                "320x240",
                "--scale",
                "1.00"
            ]
        );

        assert_eq!(build_wtype_key_args("Enter", true), vec!["-P", "Return"]);
        assert_eq!(
            build_wtype_key_args("Backspace", false),
            vec!["-p", "BackSpace"]
        );
    }

    #[tokio::test]
    async fn wayland_backend_reports_name_and_empty_initial_state() {
        let backend = WaylandBackend::new(Some("wayland-test-1".to_string()));
        assert_eq!(backend.backend_name(), "wayland-wlroots");
        assert!(backend.list_surfaces().await.is_empty());
        assert!(backend.list_processes().await.is_empty());
        assert!(!backend.close_surface("wl-999").await.unwrap());
        backend.set_stream_codec(StreamCodec::H264).await.unwrap();
        assert_eq!(backend.current_codec(), StreamCodec::H264);
    }
}
