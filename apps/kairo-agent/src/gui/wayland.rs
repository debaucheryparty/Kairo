use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use async_trait::async_trait;
use tokio::sync::{Mutex, RwLock, broadcast, mpsc, watch};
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
    },
    Input {
        event: GuiInputEvent,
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
}

pub struct WaylandBackend {
    wayland_display: RwLock<String>,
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
            GuiError::SpawnError(
                "no headless Wayland compositor found (expected sway or cage in PATH)".to_string(),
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
            if let Some(display) = list_wayland_sockets(runtime_dir).into_iter().next() {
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
            "Wayland compositor {} did not create a socket",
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
    select_compositor_from_availability(command_exists("sway"), command_exists("cage"))
}

#[must_use]
pub fn select_compositor_from_availability(
    has_sway: bool,
    has_cage: bool,
) -> Option<WaylandCompositor> {
    if has_sway {
        Some(WaylandCompositor::Sway)
    } else if has_cage {
        Some(WaylandCompositor::Cage)
    } else {
        None
    }
}

#[must_use]
pub fn build_sway_headless_config(width: u32, height: u32) -> String {
    let w = width.max(320);
    let h = height.max(240);
    format!(
        "output * resolution {w}x{h}\nfocus_follows_mouse no\ndefault_border none\nbar {{ mode invisible }}\n"
    )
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

fn command_exists(bin: &str) -> bool {
    let Ok(path_var) = std::env::var("PATH") else {
        return false;
    };
    for dir in std::env::split_paths(&path_var) {
        let full = dir.join(bin);
        if full.is_file() {
            return true;
        }
    }
    false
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

fn capture_grim_frame(runtime_dir: &Path, display: &str) -> Option<(u32, u32, Vec<u8>)> {
    let output = std::process::Command::new("grim")
        .args(["-t", "ppm", "-"])
        .env("XDG_RUNTIME_DIR", runtime_dir)
        .env("WAYLAND_DISPLAY", display)
        .env_remove("WAYLAND_SOCKET")
        .env_remove("SWAYSOCK")
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    parse_ppm_p6(&output.stdout)
}

fn run_wayland_tool(program: &str, args: &[String], runtime_dir: &Path, display: &str) -> bool {
    let mut command = std::process::Command::new(program);
    command.env_remove("SWAYSOCK");
    if program == "swaymsg" {
        let socket = std::fs::read_dir(runtime_dir)
            .ok()
            .into_iter()
            .flatten()
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .find(|path| {
                path.file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| name.starts_with("sway-ipc.") && name.ends_with(".sock"))
            });
        let Some(socket) = socket else { return false };
        command.arg("-s").arg(socket);
    }
    let Ok(status) = command
        .args(args)
        .env("XDG_RUNTIME_DIR", runtime_dir)
        .env("WAYLAND_DISPLAY", display)
        .env_remove("WAYLAND_SOCKET")
        .env_remove("SWAYSOCK")
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
    else {
        return false;
    };
    status.success()
}

fn apply_wayland_resize(runtime_dir: &Path, display: &str, width: u32, height: u32, dpi: u32) {
    let sway_args = build_sway_output_args(DEFAULT_WAYLAND_OUTPUT, width, height, dpi);
    if run_wayland_tool("swaymsg", &sway_args, runtime_dir, display) {
        return;
    }
    let wlr_args = build_wlr_randr_args(DEFAULT_WAYLAND_OUTPUT, width, height, dpi);
    let _ = run_wayland_tool("wlr-randr", &wlr_args, runtime_dir, display);
}

fn dispatch_wayland_input(runtime_dir: &Path, display: &str, event: GuiInputEvent) {
    match event {
        GuiInputEvent::MouseMove { x, y } => {
            let args = vec![
                "seat".to_string(),
                "-".to_string(),
                "cursor".to_string(),
                "set".to_string(),
                x.to_string(),
                y.to_string(),
            ];
            let _ = run_wayland_tool("swaymsg", &args, runtime_dir, display);
        }
        GuiInputEvent::MouseDown { button, x, y } => {
            let move_args = vec![
                "seat".to_string(),
                "-".to_string(),
                "cursor".to_string(),
                "set".to_string(),
                x.to_string(),
                y.to_string(),
            ];
            let _ = run_wayland_tool("swaymsg", &move_args, runtime_dir, display);
            let btn = match button {
                2 => "button273",
                1 => "button274",
                _ => "button272",
            };
            let click_args = vec![
                "seat".to_string(),
                "-".to_string(),
                "cursor".to_string(),
                "press".to_string(),
                btn.to_string(),
            ];
            let _ = run_wayland_tool("swaymsg", &click_args, runtime_dir, display);
        }
        GuiInputEvent::MouseUp { button, x, y } => {
            let move_args = vec![
                "seat".to_string(),
                "-".to_string(),
                "cursor".to_string(),
                "set".to_string(),
                x.to_string(),
                y.to_string(),
            ];
            let _ = run_wayland_tool("swaymsg", &move_args, runtime_dir, display);
            let btn = match button {
                2 => "button273",
                1 => "button274",
                _ => "button272",
            };
            let rel_args = vec![
                "seat".to_string(),
                "-".to_string(),
                "cursor".to_string(),
                "release".to_string(),
                btn.to_string(),
            ];
            let _ = run_wayland_tool("swaymsg", &rel_args, runtime_dir, display);
        }
        GuiInputEvent::KeyDown { key, .. } => {
            let args = build_wtype_key_args(&key, true);
            let _ = run_wayland_tool("wtype", &args, runtime_dir, display);
        }
        GuiInputEvent::KeyUp { key, .. } => {
            let args = build_wtype_key_args(&key, false);
            let _ = run_wayland_tool("wtype", &args, runtime_dir, display);
        }
        GuiInputEvent::TextInput { text } => {
            let args = vec![text];
            let _ = run_wayland_tool("wtype", &args, runtime_dir, display);
        }
        GuiInputEvent::Wheel { delta_y, .. } => {
            let dir = if delta_y >= 0 { "down" } else { "up" };
            let args = vec![
                "mousemove".to_string(),
                "--wheel".to_string(),
                dir.to_string(),
            ];
            let _ = run_wayland_tool("ydotool", &args, runtime_dir, display);
        }
        GuiInputEvent::Touch { action, x, y, .. } => {
            let action_lower = action.to_lowercase();
            let pos_args = vec![
                "seat".to_string(),
                "-".to_string(),
                "cursor".to_string(),
                "set".to_string(),
                x.to_string(),
                y.to_string(),
            ];
            let _ = run_wayland_tool("swaymsg", &pos_args, runtime_dir, display);
            if action_lower == "touchstart" || action_lower == "down" {
                let press_args = vec![
                    "seat".to_string(),
                    "-".to_string(),
                    "cursor".to_string(),
                    "press".to_string(),
                    "button272".to_string(),
                ];
                let _ = run_wayland_tool("swaymsg", &press_args, runtime_dir, display);
            } else if action_lower == "touchend"
                || action_lower == "touchcancel"
                || action_lower == "up"
                || action_lower == "cancel"
            {
                let rel_args = vec![
                    "seat".to_string(),
                    "-".to_string(),
                    "cursor".to_string(),
                    "release".to_string(),
                    "button272".to_string(),
                ];
                let _ = run_wayland_tool("swaymsg", &rel_args, runtime_dir, display);
            }
        }
    }
}

#[async_trait]
impl RemoteGuiBackend for WaylandBackend {
    fn backend_name(&self) -> &'static str {
        "wayland-wlroots"
    }

    async fn start(&self) -> Result<(), GuiError> {
        let _start = self.start_lock.lock().await;
        if self.running.load(Ordering::Relaxed) {
            return Ok(());
        }

        let runtime = self.start_compositor().await?;
        let runtime_dir = runtime.path().to_path_buf();
        *self.runtime_dir.lock().await = Some(runtime);

        let cmd_rx_opt = self.cmd_rx.lock().await.take();
        let Some(mut cmd_rx) = cmd_rx_opt else {
            return Ok(());
        };

        self.running.store(true, Ordering::Relaxed);
        let running_clone = self.running.clone();
        let display_name = self.wayland_display.read().await.clone();
        let dpi_atomic = self.dpi_scale.clone();
        let codec_atomic = self.stream_codec.clone();
        let frame_tx = self.frame_tx.clone();
        let lifecycle_tx = self.lifecycle_tx.clone();
        let surfaces_store = self.surfaces.clone();
        let has_grim = command_exists("grim");
        let h264_available = is_ffmpeg_x264_available();

        std::thread::spawn(move || {
            let mut tracked: HashMap<String, WaylandTrackedSurface> = HashMap::new();
            let mut encoders: HashMap<String, H264StreamEncoder> = HashMap::new();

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
                            };
                            tracked.insert(surface_id.clone(), entry);
                            let surface = RemoteSurface {
                                surface_id,
                                app_id,
                                title,
                                x: 0,
                                y: 0,
                                width: DEFAULT_WIDTH,
                                height: DEFAULT_HEIGHT,
                                state: SurfaceLifecycleState::Created,
                                is_transient: false,
                                parent_surface_id: None,
                                pid: Some(pid),
                            };
                            let _ = lifecycle_tx.send(SurfaceLifecycleNotification {
                                surface,
                                state: SurfaceLifecycleState::Created,
                            });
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
                                let _ = lifecycle_tx.send(SurfaceLifecycleNotification {
                                    surface: RemoteSurface {
                                        surface_id: surf.surface_id.clone(),
                                        app_id: surf.app_id.clone(),
                                        title: surf.title.clone(),
                                        x: 0,
                                        y: 0,
                                        width: surf.width,
                                        height: surf.height,
                                        state: SurfaceLifecycleState::Configured,
                                        is_transient: false,
                                        parent_surface_id: None,
                                        pid: Some(surf.pid),
                                    },
                                    state: SurfaceLifecycleState::Configured,
                                });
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
                        WaylandCommand::Focus { surface_id } => {
                            if let Some(surf) = tracked.get(&surface_id) {
                                let _ = lifecycle_tx.send(SurfaceLifecycleNotification {
                                    surface: RemoteSurface {
                                        surface_id: surf.surface_id.clone(),
                                        app_id: surf.app_id.clone(),
                                        title: surf.title.clone(),
                                        x: 0,
                                        y: 0,
                                        width: surf.width,
                                        height: surf.height,
                                        state: SurfaceLifecycleState::Focused,
                                        is_transient: false,
                                        parent_surface_id: None,
                                        pid: Some(surf.pid),
                                    },
                                    state: SurfaceLifecycleState::Focused,
                                });
                            }
                        }
                        WaylandCommand::Input { event } => {
                            dispatch_wayland_input(&runtime_dir, &display_name, event);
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
                                let _ = lifecycle_tx.send(SurfaceLifecycleNotification {
                                    surface: RemoteSurface {
                                        surface_id: surf.surface_id,
                                        app_id: surf.app_id,
                                        title: surf.title,
                                        x: 0,
                                        y: 0,
                                        width: surf.width,
                                        height: surf.height,
                                        state: SurfaceLifecycleState::Destroyed,
                                        is_transient: false,
                                        parent_surface_id: None,
                                        pid: Some(surf.pid),
                                    },
                                    state: SurfaceLifecycleState::Destroyed,
                                });
                            }
                        }
                    }
                }

                if has_grim && !tracked.is_empty() {
                    if let Some((w, h, rgba)) = capture_grim_frame(&runtime_dir, &display_name) {
                        let active_codec = u8_to_codec(codec_atomic.load(Ordering::Relaxed));
                        let use_h264 = active_codec == StreamCodec::H264 && h264_available;
                        let frame_hash = fnv1a64(&rgba);
                        let timestamp_us = SystemTime::now()
                            .duration_since(UNIX_EPOCH)
                            .unwrap_or_default()
                            .as_micros() as u64;

                        for surf in tracked.values_mut() {
                            let changed = surf.last_frame_hash != Some(frame_hash);
                            if !surf.needs_full_frame && !changed {
                                continue;
                            }
                            surf.last_frame_hash = Some(frame_hash);
                            surf.width = w;
                            surf.height = h;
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
                                        continue;
                                    }
                                    Ok(None) => continue,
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
                                data: rgba.clone(),
                                timestamp_us,
                                is_full_frame: true,
                                is_keyframe: true,
                                fps_hint: DEFAULT_FPS_HINT,
                            });
                        }
                    }
                }

                let current_surfaces: HashMap<String, RemoteSurface> = tracked
                    .values()
                    .map(|s| {
                        (
                            s.surface_id.clone(),
                            RemoteSurface {
                                surface_id: s.surface_id.clone(),
                                app_id: s.app_id.clone(),
                                title: s.title.clone(),
                                x: 0,
                                y: 0,
                                width: s.width,
                                height: s.height,
                                state: SurfaceLifecycleState::Created,
                                is_transient: false,
                                parent_surface_id: None,
                                pid: Some(s.pid),
                            },
                        )
                    })
                    .collect();

                if let Ok(mut lock) = surfaces_store.try_write() {
                    *lock = current_surfaces;
                }

                std::thread::sleep(Duration::from_millis(33));
            }
        });

        let active_display = self.wayland_display.read().await.clone();
        info!(
            wayland_display = %active_display,
            codec = %self.current_codec().as_str(),
            has_grim,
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

        let (mut cmd, scope_unit) = kairo_core::build_scoped_tokio_command(
            kairo_core::ScopeCategory::App,
            app_id,
            binary,
            &resolved_args,
            256,
        );
        if !working_directory.is_empty() {
            cmd.current_dir(working_directory);
        }

        let display_name = self.wayland_display.read().await.clone();
        let dpi = self.dpi_scale.load(Ordering::Relaxed);
        let scale_factor = (f64::from(dpi) / 96.0).clamp(1.0, 3.0);

        let runtime = self.runtime_dir.lock().await;
        let runtime_dir = runtime.as_ref().ok_or_else(|| {
            GuiError::ConnectionError("Wayland backend is not running".to_string())
        })?;
        cmd.env("XDG_RUNTIME_DIR", runtime_dir.path());
        cmd.env_remove("WAYLAND_SOCKET");
        cmd.env_remove("SWAYSOCK");
        cmd.env("WAYLAND_DISPLAY", &display_name);
        cmd.env("GDK_BACKEND", "wayland");
        cmd.env("QT_QPA_PLATFORM", "wayland");
        cmd.env("MOZ_ENABLE_WAYLAND", "1");
        cmd.env_remove("DISPLAY");

        if scale_factor > 1.05 {
            cmd.env("QT_SCALE_FACTOR", format!("{scale_factor:.2}"));
            cmd.env("GDK_DPI_SCALE", format!("{scale_factor:.2}"));
        }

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
        self.cmd_tx
            .send(WaylandCommand::Focus {
                surface_id: surface_id.to_string(),
            })
            .await
            .map_err(|e| GuiError::BackendError(e.to_string()))
    }

    async fn send_input(&self, surface_id: &str, event: GuiInputEvent) -> Result<(), GuiError> {
        let _ = surface_id;
        self.cmd_tx
            .send(WaylandCommand::Input { event })
            .await
            .map_err(|e| GuiError::BackendError(e.to_string()))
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
    fn selects_compositor_with_sway_preferred_over_cage() {
        assert_eq!(
            select_compositor_from_availability(true, true),
            Some(WaylandCompositor::Sway)
        );
        assert_eq!(
            select_compositor_from_availability(false, true),
            Some(WaylandCompositor::Cage)
        );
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
