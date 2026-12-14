use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use async_trait::async_trait;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::sync::{Mutex, OnceCell, RwLock, broadcast, mpsc, watch};
use tracing::{debug, info, warn};
use x11rb::connection::{Connection, RequestConnection};
use x11rb::protocol::composite::{self, Redirect};
use x11rb::protocol::damage::{self, ReportLevel};
use x11rb::protocol::xproto::*;
use x11rb::protocol::xtest;
use x11rb::wrapper::ConnectionExt as _;

use super::encoder::{H264StreamEncoder, is_ffmpeg_x264_available};
use super::{
    ApplicationProcess, GuiError, GuiInputEvent, RemoteGuiBackend, RemoteSurface, StreamCodec,
    SurfaceDamageFrame, SurfaceLifecycleNotification, SurfaceLifecycleState, SurfaceSnapshot,
};

const DEFAULT_FPS_HINT: u32 = 30;
const SHIFT_KEYSYM: u32 = 0xFFE1;
const X11_COOKIE_AUTH: &[u8] = b"MIT-MAGIC-COOKIE-1";
/// How long a freshly spawned window manager gets to claim the root window
/// before applications are launched into an unmanaged display.
const WM_READY_TIMEOUT: Duration = Duration::from_secs(5);

enum X11Command {
    Configure {
        surface_id: String,
        x: i32,
        y: i32,
        width: u32,
        height: u32,
        scale_dpi: u32,
        orientation: String,
    },
    Focus {
        surface_id: String,
    },
    Snapshot {
        surface_id: String,
        max_dimension: u32,
        reply: tokio::sync::oneshot::Sender<Result<SurfaceSnapshot, GuiError>>,
    },
    Input {
        surface_id: String,
        event: GuiInputEvent,
    },
    Close {
        surface_id: String,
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
    ProcessExited {
        pid: u32,
    },
}

#[derive(Clone, Debug)]
struct X11TrackedWindow {
    surface_id: String,
    xid: u32,
    damage_id: u32,
    app_id: String,
    pid: Option<u32>,
    title: String,
    x: i32,
    y: i32,
    width: u32,
    height: u32,
    is_transient: bool,
    parent_surface_id: Option<String>,
    sequence: u64,
    pending_damage: Option<(i32, i32, u32, u32)>,
    needs_full_frame: bool,
    has_sent_initial_frame: bool,
}

#[inline]
fn bgra_to_rgba_inplace(buf: &mut [u8]) {
    for chunk in buf.as_chunks_mut::<4>().0 {
        chunk.swap(0, 2);
        chunk[3] = 255;
    }
}

/// Reads a whole window and returns a downscaled RGBA still.
///
/// The switcher needs one image per window, not a stream, so this is a plain
/// synchronous capture on the X11 thread. [max_dimension] caps the longest edge;
/// `0` keeps native size. Downscaling is a box average so a thumbnail does not
/// alias the way nearest-neighbour sampling does.
fn capture_window_snapshot(
    conn: &impl Connection,
    xid: u32,
    width: u32,
    height: u32,
    max_dimension: u32,
) -> Result<SurfaceSnapshot, GuiError> {
    if width == 0 || height == 0 {
        return Err(GuiError::BackendError(
            "window has no geometry to capture".to_string(),
        ));
    }
    let reply = get_image(
        conn,
        ImageFormat::Z_PIXMAP,
        xid,
        0,
        0,
        width as u16,
        height as u16,
        !0,
    )
    .map_err(|e| GuiError::ProtocolError(e.to_string()))?
    .reply()
    .map_err(|e| GuiError::ProtocolError(e.to_string()))?;

    let expected = (width as usize) * (height as usize) * 4;
    if reply.data.len() < expected {
        return Err(GuiError::BackendError(format!(
            "capture returned {} bytes for {width}x{height}",
            reply.data.len()
        )));
    }
    let mut rgba = reply.data[..expected].to_vec();
    bgra_to_rgba_inplace(&mut rgba);
    let (rgba, out_w, out_h) = downscale_rgba_box(&rgba, width, height, max_dimension);
    Ok(SurfaceSnapshot {
        rgba,
        width: out_w,
        height: out_h,
    })
}

/// Box-filter downscale of an RGBA8 buffer to [max_dimension] on the long edge.
fn downscale_rgba_box(
    data: &[u8],
    width: u32,
    height: u32,
    max_dimension: u32,
) -> (Vec<u8>, u32, u32) {
    let limit = if max_dimension == 0 {
        u32::MAX
    } else {
        max_dimension.max(16)
    };
    let longest = width.max(height);
    if longest <= limit {
        return (data.to_vec(), width, height);
    }
    let out_w = ((width as f64) * (limit as f64) / (longest as f64))
        .round()
        .max(1.0) as u32;
    let out_h = ((height as f64) * (limit as f64) / (longest as f64))
        .round()
        .max(1.0) as u32;
    let mut out = vec![0u8; (out_w as usize) * (out_h as usize) * 4];
    for oy in 0..out_h {
        let y0 = (oy as u64 * height as u64 / out_h as u64) as u32;
        let y1 = (((oy as u64 + 1) * height as u64) / out_h as u64).max(y0 as u64 + 1) as u32;
        for ox in 0..out_w {
            let x0 = (ox as u64 * width as u64 / out_w as u64) as u32;
            let x1 = (((ox as u64 + 1) * width as u64) / out_w as u64).max(x0 as u64 + 1) as u32;
            let mut sums = [0u32; 4];
            let mut count = 0u32;
            for y in y0..y1.min(height) {
                for x in x0..x1.min(width) {
                    let idx = ((y as usize) * (width as usize) + (x as usize)) * 4;
                    for c in 0..4 {
                        sums[c] += u32::from(data[idx + c]);
                    }
                    count += 1;
                }
            }
            let count = count.max(1);
            let dst = ((oy as usize) * (out_w as usize) + (ox as usize)) * 4;
            for c in 0..4 {
                out[dst + c] = (sums[c] / count) as u8;
            }
        }
    }
    (out, out_w, out_h)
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

fn apply_xrdb_dpi_blocking(display: &str, auth: &Path, dpi: u32) {
    let dpi = dpi.clamp(72, 480);
    let xrdb_res = format!(
        "Xft.antialias: 1\nXft.hinting: 1\nXft.hintstyle: hintslight\nXft.rgba: rgb\nXft.dpi: {dpi}\n"
    );
    if let Ok(mut child) = std::process::Command::new("xrdb")
        .arg("-merge")
        .env("DISPLAY", display)
        .env("XAUTHORITY", auth)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
    {
        if let Some(mut stdin) = child.stdin.take() {
            use std::io::Write;
            let _ = stdin.write_all(xrdb_res.as_bytes());
        }
        let _ = child.wait();
    }
}

fn try_resize_virtual_screen(display: &str, auth: &Path, width: u32, height: u32) {
    let w = width.clamp(320, 3840);
    let h = height.clamp(240, 2160);
    let mode_arg = format!("{w}x{h}");
    let _ = std::process::Command::new("xrandr")
        .args(["--fb", &mode_arg])
        .env("DISPLAY", display)
        .env("XAUTHORITY", auth)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status();
}

/// Window managers to try, best first. The first one present on the host wins.
///
/// Without a WM the raw X server leaves every window unmapped, undecorated and
/// unfocused: clients that honour ICCCM/EWMH wait forever for a manager before
/// drawing. A remote desktop with no WM looks like a black screen, so this is
/// not cosmetic.
const WINDOW_MANAGERS: &[&str] = &["openbox", "fluxbox", "twm"];

/// Start a window manager on `display`. Missing managers are skipped, not fatal.
///
/// Returns `None` when no candidate exists, in which case windows still render
/// through the compositor but lose focus, stacking and decorations.
fn start_window_manager(display_addr: &str, auth: &Path) -> Option<tokio::process::Child> {
    for candidate in WINDOW_MANAGERS {
        let spawned = tokio::process::Command::new(candidate)
            .env("DISPLAY", display_addr)
            .env("XAUTHORITY", auth)
            .env("GDK_BACKEND", "x11")
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .kill_on_drop(true)
            .spawn();
        match spawned {
            Ok(child) => {
                debug!(wm = %candidate, display = %display_addr, "window manager started");
                return Some(child);
            }
            Err(error) => {
                debug!(wm = %candidate, %error, "window manager unavailable");
            }
        }
    }
    warn!(
        tried = ?WINDOW_MANAGERS,
        "no window manager found; windows will be unmanaged (install openbox)"
    );
    None
}

struct KeycodeMapper {
    min_keycode: u8,
    max_keycode: u8,
    keysyms_per_keycode: usize,
    keysyms: Vec<u32>,
}

impl KeycodeMapper {
    fn new(conn: &impl Connection) -> Result<Self, GuiError> {
        let setup = conn.setup();
        let min_keycode = setup.min_keycode;
        let max_keycode = setup.max_keycode;
        let count = max_keycode.saturating_sub(min_keycode) + 1;
        let mapping = get_keyboard_mapping(conn, min_keycode, count)
            .map_err(|e| GuiError::ProtocolError(e.to_string()))?
            .reply()
            .map_err(|e| GuiError::ProtocolError(e.to_string()))?;

        Ok(Self {
            min_keycode,
            max_keycode,
            keysyms_per_keycode: mapping.keysyms_per_keycode as usize,
            keysyms: mapping.keysyms,
        })
    }

    fn char_to_keysym(c: char) -> u32 {
        match c {
            '\n' | '\r' => 0xFF0D,
            '\t' => 0xFF09,
            '\x08' => 0xFF08,
            '\x1b' => 0xFF1B,
            ' ' => 0x0020,
            c if (c as u32) >= 0x20 && (c as u32) <= 0x7E => c as u32,
            c if (c as u32) >= 0xA0 && (c as u32) <= 0xFF => c as u32,
            c => 0x0100_0000 | (c as u32),
        }
    }

    fn web_key_to_keysym(&self, key: &str, _code: &str) -> u32 {
        match key {
            "Enter" => 0xFF0D,
            "Backspace" => 0xFF08,
            "Tab" => 0xFF09,
            "Escape" => 0xFF1B,
            "ArrowLeft" => 0xFF51,
            "ArrowUp" => 0xFF52,
            "ArrowRight" => 0xFF53,
            "ArrowDown" => 0xFF54,
            "Delete" => 0xFFFF,
            "Home" => 0xFF50,
            "End" => 0xFF57,
            "PageUp" => 0xFF55,
            "PageDown" => 0xFF56,
            "Control" => 0xFFE3,
            "Shift" => SHIFT_KEYSYM,
            "Alt" => 0xFFE9,
            "Meta" => 0xFFEB,
            "Insert" => 0xFF63,
            "F1" => 0xFFBE,
            "F2" => 0xFFBF,
            "F3" => 0xFFC0,
            "F4" => 0xFFC1,
            "F5" => 0xFFC2,
            "F6" => 0xFFC3,
            "F7" => 0xFFC4,
            "F8" => 0xFFC5,
            "F9" => 0xFFC6,
            "F10" => 0xFFC7,
            "F11" => 0xFFC8,
            "F12" => 0xFFC9,
            " " => 0x0020,
            s if s.chars().count() == 1 => {
                let c = s.chars().next().unwrap_or(' ');
                Self::char_to_keysym(c)
            }
            _ => 0,
        }
    }

    fn lookup_keycode(&self, keysym: u32) -> Option<(u8, bool)> {
        if keysym == 0 || self.keysyms_per_keycode == 0 {
            return None;
        }
        // Prefer exact unshifted match at column 0 first.
        for (idx, chunk) in self.keysyms.chunks(self.keysyms_per_keycode).enumerate() {
            if chunk.first() == Some(&keysym) {
                return Some((self.min_keycode + idx as u8, false));
            }
        }
        // Fallback to shifted match at column 1.
        for (idx, chunk) in self.keysyms.chunks(self.keysyms_per_keycode).enumerate() {
            if chunk.get(1) == Some(&keysym) {
                return Some((self.min_keycode + idx as u8, true));
            }
        }
        // Fallback to any remaining keysym column.
        for (idx, chunk) in self.keysyms.chunks(self.keysyms_per_keycode).enumerate() {
            if chunk.iter().any(|&s| s == keysym) {
                return Some((self.min_keycode + idx as u8, false));
            }
        }
        None
    }

    fn resolve_or_remap_keycode(
        &mut self,
        conn: &impl Connection,
        keysym: u32,
    ) -> Option<(u8, bool)> {
        if let Some(found) = self.lookup_keycode(keysym) {
            return Some(found);
        }
        if keysym == 0 || self.keysyms_per_keycode == 0 {
            return None;
        }

        // Remap highest spare keycode transiently for arbitrary Unicode/IME keysyms.
        let scratch_kc = self.max_keycode;
        if change_keyboard_mapping(conn, 1, scratch_kc, 1, &[keysym]).is_ok() {
            let _ = conn.sync();
            let idx =
                (scratch_kc.saturating_sub(self.min_keycode)) as usize * self.keysyms_per_keycode;
            if idx < self.keysyms.len() {
                self.keysyms[idx] = keysym;
            }
            return Some((scratch_kc, false));
        }
        None
    }

    fn inject_keysym_tap(&mut self, conn: &impl Connection, root: u32, keysym: u32) {
        let Some((keycode, needs_shift)) = self.resolve_or_remap_keycode(conn, keysym) else {
            return;
        };
        let shift_kc = if needs_shift {
            self.lookup_keycode(SHIFT_KEYSYM).map(|(kc, _)| kc)
        } else {
            None
        };

        if let Some(skc) = shift_kc {
            let _ = xtest::fake_input(conn, 2, skc, x11rb::CURRENT_TIME, root, 0, 0, 0);
        }
        let _ = xtest::fake_input(conn, 2, keycode, x11rb::CURRENT_TIME, root, 0, 0, 0);
        let _ = xtest::fake_input(conn, 3, keycode, x11rb::CURRENT_TIME, root, 0, 0, 0);
        if let Some(skc) = shift_kc {
            let _ = xtest::fake_input(conn, 3, skc, x11rb::CURRENT_TIME, root, 0, 0, 0);
        }
    }
}

struct X11Display {
    address: String,
    auth: tempfile::NamedTempFile,
    #[cfg_attr(not(unix), allow(dead_code))]
    cookie: [u8; 16],
}

impl X11Display {
    fn new(address: String, auth: tempfile::NamedTempFile, cookie: [u8; 16]) -> Self {
        Self {
            address,
            auth,
            cookie,
        }
    }

    /// Path to the Xauthority cookie, needed by helper processes (WM, xrdb).
    fn auth_path(&self) -> PathBuf {
        self.auth.path().to_path_buf()
    }

    #[cfg(unix)]
    fn connect(&self) -> Result<x11rb::rust_connection::RustConnection, GuiError> {
        use std::os::unix::net::UnixStream;
        use x11rb::rust_connection::{DefaultStream, RustConnection};

        let socket = format!("/tmp/.X11-unix/X{}", self.address.trim_start_matches(':'));
        let stream = UnixStream::connect(socket)
            .and_then(DefaultStream::from_unix_stream)
            .map_err(|e| GuiError::ConnectionError(e.to_string()))?;
        RustConnection::connect_to_stream_with_auth_info(
            stream.0,
            0,
            X11_COOKIE_AUTH.to_vec(),
            self.cookie.to_vec(),
        )
        .map_err(|e| GuiError::ConnectionError(e.to_string()))
    }
    #[cfg(not(unix))]
    fn connect(&self) -> Result<x11rb::rust_connection::RustConnection, GuiError> {
        Err(GuiError::ConnectionError(
            "Xvfb requires Unix sockets".into(),
        ))
    }
}

pub struct X11Backend {
    preferred_display: Option<String>,
    display: OnceCell<X11Display>,
    start_lock: Mutex<()>,
    shutdown: watch::Sender<()>,
    running: Arc<AtomicBool>,
    stream_codec: Arc<AtomicU8>,
    dpi_scale: Arc<AtomicU32>,
    orientation: Arc<RwLock<String>>,
    cmd_tx: mpsc::Sender<X11Command>,
    cmd_rx: Arc<Mutex<Option<mpsc::Receiver<X11Command>>>>,
    frame_tx: broadcast::Sender<SurfaceDamageFrame>,
    lifecycle_tx: broadcast::Sender<SurfaceLifecycleNotification>,
    surfaces: Arc<RwLock<HashMap<String, RemoteSurface>>>,
    pid_to_app: Arc<std::sync::RwLock<HashMap<u32, String>>>,
    processes: Arc<std::sync::RwLock<HashMap<u32, ApplicationProcess>>>,
    xvfb_child: Arc<RwLock<Option<tokio::process::Child>>>,
    wm_child: Arc<RwLock<Option<tokio::process::Child>>>,
}

impl X11Backend {
    #[must_use]
    pub fn new(display: Option<String>) -> Self {
        Self::with_codec(display, StreamCodec::RawRgba)
    }

    #[must_use]
    pub fn with_codec(display: Option<String>, codec: StreamCodec) -> Self {
        let (cmd_tx, cmd_rx) = mpsc::channel::<X11Command>(256);
        let (frame_tx, _) = broadcast::channel::<SurfaceDamageFrame>(64);
        let (lifecycle_tx, _) = broadcast::channel::<SurfaceLifecycleNotification>(128);
        let running = Arc::new(AtomicBool::new(false));
        let surfaces = Arc::new(RwLock::new(HashMap::new()));
        let pid_to_app = Arc::new(std::sync::RwLock::new(HashMap::new()));
        let processes = Arc::new(std::sync::RwLock::new(HashMap::new()));

        Self {
            preferred_display: display,
            display: OnceCell::new(),
            start_lock: Mutex::new(()),
            shutdown: watch::channel(()).0,
            running,
            stream_codec: Arc::new(AtomicU8::new(codec_to_u8(codec))),
            dpi_scale: Arc::new(AtomicU32::new(96)),
            orientation: Arc::new(RwLock::new("landscape".to_string())),
            cmd_tx,
            cmd_rx: Arc::new(Mutex::new(Some(cmd_rx))),
            frame_tx,
            lifecycle_tx,
            surfaces,
            pid_to_app,
            processes,
            xvfb_child: Arc::new(RwLock::new(None)),
            wm_child: Arc::new(RwLock::new(None)),
        }
    }

    #[must_use]
    pub fn current_codec(&self) -> StreamCodec {
        u8_to_codec(self.stream_codec.load(Ordering::Relaxed))
    }

    async fn start_xvfb(&self) -> Result<X11Display, GuiError> {
        use std::io::Write;

        let cookie = *uuid::Uuid::new_v4().as_bytes();
        let mut auth = tempfile::NamedTempFile::new()
            .map_err(|e| GuiError::SpawnError(format!("cannot create X authority file: {e}")))?;
        // Xauthority FamilyWild record with empty address and display fields.
        // Xvfb assigns the display number when its socket is ready.
        auth.write_all(&u16::MAX.to_be_bytes())
            .and_then(|()| {
                for field in [&[][..], &[][..], X11_COOKIE_AUTH, &cookie] {
                    auth.write_all(&(field.len() as u16).to_be_bytes())?;
                    auth.write_all(field)?;
                }
                Ok(())
            })
            .map_err(|e| GuiError::SpawnError(format!("cannot write X authority file: {e}")))?;

        let mut cmd = tokio::process::Command::new("Xvfb");
        if let Some(preferred) = &self.preferred_display {
            if preferred
                .strip_prefix(':')
                .and_then(|n| n.parse::<u16>().ok())
                .is_none()
            {
                return Err(GuiError::SpawnError(
                    "invalid Xvfb display number".to_string(),
                ));
            }
            cmd.arg(preferred);
        }

        // Xvfb reserves its own display and reports it only once it owns the socket.
        // Connecting to an already-running server would share another session's desktop.
        let mut child = cmd
            .args([
                "-displayfd",
                "1",
                "-screen",
                "0",
                "1920x1080x24",
                "-nolisten",
                "tcp",
            ])
            .arg("-auth")
            .arg(auth.path())
            .stdout(std::process::Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .map_err(|e| GuiError::SpawnError(format!("failed to start Xvfb: {e}")))?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| GuiError::SpawnError("missing Xvfb display pipe".to_string()))?;
        let mut reply = String::new();
        tokio::time::timeout(
            Duration::from_secs(5),
            BufReader::new(stdout).read_line(&mut reply),
        )
        .await
        .map_err(|_| GuiError::ConnectionError("Xvfb display startup timed out".to_string()))?
        .map_err(|e| GuiError::ConnectionError(e.to_string()))?;
        let number: u16 = reply.trim().parse().map_err(|_| {
            GuiError::ConnectionError("Xvfb did not allocate a display".to_string())
        })?;
        *self.xvfb_child.write().await = Some(child);
        Ok(X11Display::new(format!(":{number}"), auth, cookie))
    }

    fn emit_captured_frame(
        conn: &impl Connection,
        win: &mut X11TrackedWindow,
        capture_x: i16,
        capture_y: i16,
        capture_w: u16,
        capture_h: u16,
        is_full: bool,
        force_idr: bool,
        active_codec: StreamCodec,
        h264_available: bool,
        encoders: &mut HashMap<u32, H264StreamEncoder>,
        frame_tx: &broadcast::Sender<SurfaceDamageFrame>,
    ) {
        if win.width == 0 || win.height == 0 {
            return;
        }

        let use_h264 = active_codec == StreamCodec::H264 && h264_available;
        let (req_x, req_y, req_w, req_h) = if use_h264 {
            // Video codecs encode full frame dimensions cleanly with temporal motion estimation.
            (0i16, 0i16, win.width as u16, win.height as u16)
        } else {
            (capture_x, capture_y, capture_w.max(1), capture_h.max(1))
        };

        let Ok(Ok(reply)) = get_image(
            conn,
            ImageFormat::Z_PIXMAP,
            win.xid,
            req_x,
            req_y,
            req_w,
            req_h,
            !0,
        )
        .map(|c| c.reply()) else {
            return;
        };

        let expected_len = (req_w as usize) * (req_h as usize) * 4;
        if reply.data.len() < expected_len {
            return;
        }

        let timestamp_us = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_micros() as u64;

        if use_h264 {
            let encoder_res = if let Some(enc) = encoders.get_mut(&win.xid) {
                if force_idr || is_full {
                    enc.force_keyframe();
                }
                enc.encode_bgra(&reply.data, req_w as u32, req_h as u32)
            } else {
                match H264StreamEncoder::new(req_w as u32, req_h as u32, DEFAULT_FPS_HINT) {
                    Ok(mut enc) => {
                        let out = enc.encode_bgra(&reply.data, req_w as u32, req_h as u32);
                        encoders.insert(win.xid, enc);
                        out
                    }
                    Err(e) => Err(e),
                }
            };

            match encoder_res {
                Ok(Some(au)) => {
                    win.sequence += 1;
                    let seq = win.sequence;
                    if is_full || au.is_keyframe {
                        win.needs_full_frame = false;
                        win.has_sent_initial_frame = true;
                    }
                    let frame = SurfaceDamageFrame {
                        surface_id: win.surface_id.clone(),
                        sequence: seq,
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
                    };
                    let _ = frame_tx.send(frame);
                    return;
                }
                Ok(None) => return,
                Err(e) => {
                    warn!(xid = win.xid, error = %e, "H.264 encoding failed, falling back to raw_rgba");
                    encoders.remove(&win.xid);
                }
            }
        }

        let mut data = reply.data;
        bgra_to_rgba_inplace(&mut data);

        win.sequence += 1;
        let seq = win.sequence;
        if is_full {
            win.needs_full_frame = false;
            win.has_sent_initial_frame = true;
        }

        let frame = SurfaceDamageFrame {
            surface_id: win.surface_id.clone(),
            sequence: seq,
            x: req_x as i32,
            y: req_y as i32,
            width: req_w as u32,
            height: req_h as u32,
            codec: "raw_rgba".to_string(),
            data,
            timestamp_us,
            is_full_frame: is_full,
            is_keyframe: is_full,
            fps_hint: DEFAULT_FPS_HINT,
        };
        let _ = frame_tx.send(frame);
    }
}

#[async_trait]
impl RemoteGuiBackend for X11Backend {
    async fn start(&self) -> Result<(), GuiError> {
        let _start = self.start_lock.lock().await;
        if self.running.load(Ordering::Relaxed) {
            return Ok(());
        }
        let display = self.display.get_or_try_init(|| self.start_xvfb()).await?;
        let display_addr = &display.address;

        // A manager must be present before clients map their windows, otherwise
        // EWMH-aware apps stall waiting for a manager that will never appear.
        let window_manager_started = {
            let mut wm = self.wm_child.write().await;
            if wm
                .as_mut()
                .is_none_or(|child| child.try_wait().ok().flatten().is_some())
            {
                *wm = start_window_manager(display_addr, &display.auth_path());
            }
            wm.is_some()
        };

        let conn = display.connect()?;
        let screen = &conn.setup().roots[0];
        let root = screen.root;
        let initial_screen_size = (
            u32::from(screen.width_in_pixels),
            u32::from(screen.height_in_pixels),
        );

        // A window manager takes a moment to install its EWMH identity after
        // `spawn()` returns. Applications launched before that point map
        // unmanaged (and can be adopted seconds later or never), so every
        // "surface created" wait inherits that delay. Waiting for the manager to
        // claim the root window makes app launch timing independent of WM
        // start-up speed.
        if window_manager_started {
            let atom = intern_atom(&conn, false, b"_NET_SUPPORTING_WM_CHECK")
                .map_err(|e| GuiError::ProtocolError(e.to_string()))?
                .reply()
                .map_err(|e| GuiError::ProtocolError(e.to_string()))?
                .atom;
            let started = Instant::now();
            let mut ready = false;
            while started.elapsed() < WM_READY_TIMEOUT {
                let claimed = get_property(&conn, false, root, atom, AtomEnum::WINDOW, 0, 1)
                    .ok()
                    .and_then(|cookie| cookie.reply().ok())
                    .is_some_and(|reply| reply.value_len >= 1);
                if claimed {
                    ready = true;
                    break;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            if ready {
                debug!(
                    waited_ms = started.elapsed().as_millis() as u64,
                    "window manager claimed the display"
                );
            } else {
                warn!(
                    waited_ms = started.elapsed().as_millis() as u64,
                    "window manager never claimed the display; windows will be unmanaged"
                );
            }
        }

        composite::query_version(&conn, 0, 4)
            .map_err(|e| GuiError::ProtocolError(e.to_string()))?
            .reply()
            .map_err(|e| GuiError::ProtocolError(e.to_string()))?;

        damage::query_version(&conn, 1, 1)
            .map_err(|e| GuiError::ProtocolError(e.to_string()))?
            .reply()
            .map_err(|e| GuiError::ProtocolError(e.to_string()))?;

        composite::redirect_subwindows(&conn, root, Redirect::AUTOMATIC)
            .map_err(|e| GuiError::ProtocolError(e.to_string()))?
            .check()
            .map_err(|e| GuiError::ProtocolError(e.to_string()))?;

        change_window_attributes(
            &conn,
            root,
            &ChangeWindowAttributesAux::new().event_mask(EventMask::SUBSTRUCTURE_NOTIFY),
        )
        .map_err(|e| GuiError::ProtocolError(e.to_string()))?
        .check()
        .map_err(|e| GuiError::ProtocolError(e.to_string()))?;

        let mut keymapper = KeycodeMapper::new(&conn)?;

        let display_for_xrdb = display_addr.clone();
        let init_dpi = self.dpi_scale.load(Ordering::Relaxed);
        let auth_path = display.auth.path().to_path_buf();
        let auth_for_xrdb = auth_path.clone();
        std::thread::spawn(move || {
            apply_xrdb_dpi_blocking(&display_for_xrdb, &auth_for_xrdb, init_dpi)
        });

        let cmd_rx_opt = self.cmd_rx.lock().await.take();
        let Some(mut cmd_rx) = cmd_rx_opt else {
            return Ok(());
        };

        self.running.store(true, Ordering::Relaxed);
        let running_clone = self.running.clone();
        let display_name = display_addr.clone();
        let dpi_atomic = self.dpi_scale.clone();
        let codec_atomic = self.stream_codec.clone();
        let frame_tx = self.frame_tx.clone();
        let lifecycle_tx = self.lifecycle_tx.clone();
        let surfaces_store = self.surfaces.clone();
        let pid_to_app_clone = self.pid_to_app.clone();
        let processes_clone = self.processes.clone();
        let h264_available = is_ffmpeg_x264_available();

        let _ = conn.flush();

        // Spawn dedicated X11 background thread
        std::thread::spawn(move || {
            let mut tracked_windows: HashMap<u32, X11TrackedWindow> = HashMap::new();
            let mut encoders: HashMap<u32, H264StreamEncoder> = HashMap::new();
            let mut damage_to_xid: HashMap<u32, u32> = HashMap::new();
            let mut xid_to_surface_id: HashMap<u32, String> = HashMap::new();
            let mut surface_id_to_xid: HashMap<String, u32> = HashMap::new();
            // Largest surface geometry seen so far. The virtual screen only ever
            // grows, because shrinking under a live window would clip it.
            let mut framebuffer_size: (u32, u32) = initial_screen_size;
            // Safety net for `MapNotify` races: a window manager can map a
            // client into its frame between our selection and the client's own
            // map, and then no map event is ever delivered for that window.
            // Sweeping the root tree on a timer recovers those clients instead
            // of leaving a running application with no surface.
            let mut last_reconcile = Instant::now();
            const RECONCILE_INTERVAL: Duration = Duration::from_millis(250);

            while running_clone.load(Ordering::Relaxed) {
                // Drain incoming commands
                while let Ok(cmd) = cmd_rx.try_recv() {
                    match cmd {
                        X11Command::Configure {
                            surface_id,
                            x,
                            y,
                            width,
                            height,
                            scale_dpi,
                            orientation,
                        } => {
                            debug!(%surface_id, %orientation, scale_dpi, width, height, "configuring surface display");
                            if scale_dpi > 0 {
                                let prev = dpi_atomic.swap(scale_dpi, Ordering::Relaxed);
                                if prev != scale_dpi {
                                    apply_xrdb_dpi_blocking(&display_name, &auth_path, scale_dpi);
                                }
                            }
                            // Grow the virtual screen to fit the surface, regardless
                            // of orientation. A portrait phone surface (e.g. 800x1600)
                            // must not be letterboxed into a 1920x1080 desktop.
                            let needed_w = width.max(framebuffer_size.0);
                            let needed_h = height.max(framebuffer_size.1);
                            if needed_w > framebuffer_size.0 || needed_h > framebuffer_size.1 {
                                framebuffer_size = (needed_w, needed_h);
                                try_resize_virtual_screen(
                                    &display_name,
                                    &auth_path,
                                    needed_w,
                                    needed_h,
                                );
                                // A screen size change invalidates every cached frame.
                                for win in tracked_windows.values_mut() {
                                    win.needs_full_frame = true;
                                }
                            }
                            if let Some(&xid) = surface_id_to_xid.get(&surface_id) {
                                let values = ConfigureWindowAux::new()
                                    .x(x)
                                    .y(y)
                                    .width(width.max(1))
                                    .height(height.max(1));
                                let _ = configure_window(&conn, xid, &values);
                                let _ = conn.flush();
                                if let Some(win) = tracked_windows.get_mut(&xid) {
                                    win.needs_full_frame = true;
                                }
                            }
                        }
                        X11Command::SetCodec(new_codec) => {
                            codec_atomic.store(codec_to_u8(new_codec), Ordering::Relaxed);
                            if new_codec != StreamCodec::H264 {
                                encoders.clear();
                            }
                            for enc in encoders.values_mut() {
                                enc.force_keyframe();
                            }
                            for win in tracked_windows.values_mut() {
                                win.needs_full_frame = true;
                            }
                        }
                        X11Command::SetDpiScale { dpi, orientation } => {
                            debug!(dpi, %orientation, "updating display dpi scale");
                            if dpi > 0 {
                                let prev = dpi_atomic.swap(dpi, Ordering::Relaxed);
                                if prev != dpi {
                                    apply_xrdb_dpi_blocking(&display_name, &auth_path, dpi);
                                }
                            }
                        }
                        X11Command::Focus { surface_id } => {
                            if let Some(&xid) = surface_id_to_xid.get(&surface_id) {
                                let _ = set_input_focus(
                                    &conn,
                                    InputFocus::POINTER_ROOT,
                                    xid,
                                    x11rb::CURRENT_TIME,
                                );
                                let _ = conn.flush();
                            }
                        }
                        X11Command::Input { surface_id, event } => {
                            if let Some(&xid) = surface_id_to_xid.get(&surface_id) {
                                let (win_x, win_y) = tracked_windows
                                    .get(&xid)
                                    .map(|w| (w.x, w.y))
                                    .unwrap_or((0, 0));
                                match event {
                                    GuiInputEvent::MouseMove { x, y } => {
                                        let root_x = (win_x + x).max(0) as i16;
                                        let root_y = (win_y + y).max(0) as i16;
                                        let _ = xtest::fake_input(
                                            &conn,
                                            6,
                                            0,
                                            x11rb::CURRENT_TIME,
                                            root,
                                            root_x,
                                            root_y,
                                            0,
                                        );
                                        let _ = conn.flush();
                                    }
                                    GuiInputEvent::MouseDown { button, x, y } => {
                                        let root_x = (win_x + x).max(0) as i16;
                                        let root_y = (win_y + y).max(0) as i16;
                                        let _ = xtest::fake_input(
                                            &conn,
                                            6,
                                            0,
                                            x11rb::CURRENT_TIME,
                                            root,
                                            root_x,
                                            root_y,
                                            0,
                                        );
                                        let _ = xtest::fake_input(
                                            &conn,
                                            4,
                                            (button + 1) as u8,
                                            x11rb::CURRENT_TIME,
                                            root,
                                            root_x,
                                            root_y,
                                            0,
                                        );
                                        let _ = conn.flush();
                                    }
                                    GuiInputEvent::MouseUp { button, x, y } => {
                                        let root_x = (win_x + x).max(0) as i16;
                                        let root_y = (win_y + y).max(0) as i16;
                                        let _ = xtest::fake_input(
                                            &conn,
                                            5,
                                            (button + 1) as u8,
                                            x11rb::CURRENT_TIME,
                                            root,
                                            root_x,
                                            root_y,
                                            0,
                                        );
                                        let _ = conn.flush();
                                    }
                                    GuiInputEvent::KeyDown { key, code } => {
                                        let keysym = keymapper.web_key_to_keysym(&key, &code);
                                        if let Some((keycode, needs_shift)) =
                                            keymapper.resolve_or_remap_keycode(&conn, keysym)
                                        {
                                            if needs_shift {
                                                if let Some((skc, _)) =
                                                    keymapper.lookup_keycode(SHIFT_KEYSYM)
                                                {
                                                    let _ = xtest::fake_input(
                                                        &conn,
                                                        2,
                                                        skc,
                                                        x11rb::CURRENT_TIME,
                                                        root,
                                                        0,
                                                        0,
                                                        0,
                                                    );
                                                }
                                            }
                                            let _ = xtest::fake_input(
                                                &conn,
                                                2,
                                                keycode,
                                                x11rb::CURRENT_TIME,
                                                root,
                                                0,
                                                0,
                                                0,
                                            );
                                            if needs_shift {
                                                if let Some((skc, _)) =
                                                    keymapper.lookup_keycode(SHIFT_KEYSYM)
                                                {
                                                    let _ = xtest::fake_input(
                                                        &conn,
                                                        3,
                                                        skc,
                                                        x11rb::CURRENT_TIME,
                                                        root,
                                                        0,
                                                        0,
                                                        0,
                                                    );
                                                }
                                            }
                                            let _ = conn.flush();
                                        }
                                    }
                                    GuiInputEvent::KeyUp { key, code } => {
                                        let keysym = keymapper.web_key_to_keysym(&key, &code);
                                        if let Some((keycode, _)) = keymapper.lookup_keycode(keysym)
                                        {
                                            let _ = xtest::fake_input(
                                                &conn,
                                                3,
                                                keycode,
                                                x11rb::CURRENT_TIME,
                                                root,
                                                0,
                                                0,
                                                0,
                                            );
                                            let _ = conn.flush();
                                        }
                                    }
                                    GuiInputEvent::TextInput { text } => {
                                        for ch in text.chars() {
                                            let keysym = KeycodeMapper::char_to_keysym(ch);
                                            keymapper.inject_keysym_tap(&conn, root, keysym);
                                        }
                                        let _ = conn.flush();
                                    }
                                    GuiInputEvent::Touch {
                                        pointer_id,
                                        action,
                                        x,
                                        y,
                                    } => {
                                        let root_x = (win_x + x).max(0) as i16;
                                        let root_y = (win_y + y).max(0) as i16;
                                        let act = action.to_ascii_lowercase();
                                        let _ = xtest::fake_input(
                                            &conn,
                                            6,
                                            0,
                                            x11rb::CURRENT_TIME,
                                            root,
                                            root_x,
                                            root_y,
                                            0,
                                        );
                                        if pointer_id == 0 {
                                            match act.as_str() {
                                                "down" | "touchstart" | "pointerdown" => {
                                                    let _ = xtest::fake_input(
                                                        &conn,
                                                        4,
                                                        1,
                                                        x11rb::CURRENT_TIME,
                                                        root,
                                                        root_x,
                                                        root_y,
                                                        0,
                                                    );
                                                }
                                                "up" | "touchend" | "pointerup" | "cancel"
                                                | "touchcancel" => {
                                                    let _ = xtest::fake_input(
                                                        &conn,
                                                        5,
                                                        1,
                                                        x11rb::CURRENT_TIME,
                                                        root,
                                                        root_x,
                                                        root_y,
                                                        0,
                                                    );
                                                }
                                                _ => {}
                                            }
                                        }
                                        let _ = conn.flush();
                                    }
                                    GuiInputEvent::Wheel { delta_x, delta_y } => {
                                        if delta_y != 0 {
                                            let btn = if delta_y < 0 { 4 } else { 5 };
                                            let _ = xtest::fake_input(
                                                &conn,
                                                4,
                                                btn,
                                                x11rb::CURRENT_TIME,
                                                root,
                                                0,
                                                0,
                                                0,
                                            );
                                            let _ = xtest::fake_input(
                                                &conn,
                                                5,
                                                btn,
                                                x11rb::CURRENT_TIME,
                                                root,
                                                0,
                                                0,
                                                0,
                                            );
                                        }
                                        if delta_x != 0 {
                                            let btn = if delta_x < 0 { 6 } else { 7 };
                                            let _ = xtest::fake_input(
                                                &conn,
                                                4,
                                                btn,
                                                x11rb::CURRENT_TIME,
                                                root,
                                                0,
                                                0,
                                                0,
                                            );
                                            let _ = xtest::fake_input(
                                                &conn,
                                                5,
                                                btn,
                                                x11rb::CURRENT_TIME,
                                                root,
                                                0,
                                                0,
                                                0,
                                            );
                                        }
                                        let _ = conn.flush();
                                    }
                                }
                            }
                        }
                        X11Command::Snapshot {
                            surface_id,
                            max_dimension,
                            reply,
                        } => {
                            // Snapshotting must not depend on the surface being
                            // active: that is the whole point of the request.
                            let result = match surface_id_to_xid.get(&surface_id) {
                                Some(&xid) => match tracked_windows.get(&xid) {
                                    Some(win) => capture_window_snapshot(
                                        &conn,
                                        win.xid,
                                        win.width,
                                        win.height,
                                        max_dimension,
                                    ),
                                    None => Err(GuiError::SurfaceNotFound(surface_id.clone())),
                                },
                                None => Err(GuiError::SurfaceNotFound(surface_id.clone())),
                            };
                            let _ = reply.send(result);
                        }
                        X11Command::Close { surface_id } => {
                            if let Some(&xid) = surface_id_to_xid.get(&surface_id) {
                                Self::close_window(&conn, xid);
                            }
                        }
                        X11Command::Refresh {
                            surface_id,
                            force_keyframe,
                        } => {
                            let effective_codec = u8_to_codec(codec_atomic.load(Ordering::Relaxed));
                            let target_xids: Vec<u32> = tracked_windows
                                .iter()
                                .filter(|(_, w)| {
                                    if let Some(ref sid) = surface_id {
                                        &w.surface_id == sid
                                    } else {
                                        true
                                    }
                                })
                                .map(|(&xid, _)| xid)
                                .collect();

                            for xid in target_xids {
                                if let Some(win) = tracked_windows.get_mut(&xid) {
                                    let w = win.width as u16;
                                    let h = win.height as u16;
                                    Self::emit_captured_frame(
                                        &conn,
                                        win,
                                        0,
                                        0,
                                        w,
                                        h,
                                        true,
                                        force_keyframe,
                                        effective_codec,
                                        h264_available,
                                        &mut encoders,
                                        &frame_tx,
                                    );
                                }
                            }
                        }
                        X11Command::ProcessExited { pid } => {
                            let xids_to_remove: Vec<u32> = tracked_windows
                                .iter()
                                .filter(|(_, win)| win.pid == Some(pid))
                                .map(|(&xid, _)| xid)
                                .collect();

                            for xid in xids_to_remove {
                                encoders.remove(&xid);
                                if let Some(win) = tracked_windows.remove(&xid) {
                                    damage_to_xid.remove(&win.damage_id);
                                    xid_to_surface_id.remove(&xid);
                                    surface_id_to_xid.remove(&win.surface_id);

                                    let surface = RemoteSurface {
                                        surface_id: win.surface_id.clone(),
                                        app_id: win.app_id.clone(),
                                        title: win.title.clone(),
                                        x: win.x,
                                        y: win.y,
                                        width: win.width,
                                        height: win.height,
                                        state: SurfaceLifecycleState::Destroyed,
                                        is_transient: win.is_transient,
                                        parent_surface_id: win.parent_surface_id.clone(),
                                        pid: win.pid,
                                    };

                                    let _ = lifecycle_tx.send(SurfaceLifecycleNotification {
                                        surface,
                                        state: SurfaceLifecycleState::Destroyed,
                                    });
                                }
                            }
                        }
                    }
                }

                let active_codec = u8_to_codec(codec_atomic.load(Ordering::Relaxed));

                // Poll X11 events
                while let Ok(Some(event)) = conn.poll_for_event() {
                    match event {
                        x11rb::protocol::Event::CreateNotify(c) => {
                            debug!(window = c.window, parent = c.parent, "CreateNotify");
                        }
                        x11rb::protocol::Event::UnmapNotify(u) => {
                            encoders.remove(&u.window);
                            if let Some(win) = tracked_windows.remove(&u.window) {
                                damage_to_xid.remove(&win.damage_id);
                                xid_to_surface_id.remove(&u.window);
                                surface_id_to_xid.remove(&win.surface_id);

                                let surface = RemoteSurface {
                                    surface_id: win.surface_id.clone(),
                                    app_id: win.app_id.clone(),
                                    title: win.title.clone(),
                                    x: win.x,
                                    y: win.y,
                                    width: win.width,
                                    height: win.height,
                                    state: SurfaceLifecycleState::Destroyed,
                                    is_transient: win.is_transient,
                                    parent_surface_id: win.parent_surface_id.clone(),
                                    pid: win.pid,
                                };

                                let _ = lifecycle_tx.send(SurfaceLifecycleNotification {
                                    surface,
                                    state: SurfaceLifecycleState::Destroyed,
                                });
                            }
                        }
                        x11rb::protocol::Event::MapNotify(m) => {
                            debug!(
                                window = m.window,
                                root,
                                override_redirect = m.override_redirect,
                                tracked = tracked_windows.len(),
                                "MapNotify received"
                            );
                            if m.window != root && !m.override_redirect {
                                if !tracked_windows.contains_key(&m.window) {
                                    Self::register_window(
                                        &conn,
                                        m.window,
                                        &mut tracked_windows,
                                        &mut damage_to_xid,
                                        &mut xid_to_surface_id,
                                        &mut surface_id_to_xid,
                                        &lifecycle_tx,
                                        &pid_to_app_clone,
                                        &processes_clone,
                                    );
                                }
                                if let Some(win) = tracked_windows.get_mut(&m.window) {
                                    let w = win.width as u16;
                                    let h = win.height as u16;
                                    Self::emit_captured_frame(
                                        &conn,
                                        win,
                                        0,
                                        0,
                                        w,
                                        h,
                                        true,
                                        true,
                                        active_codec,
                                        h264_available,
                                        &mut encoders,
                                        &frame_tx,
                                    );
                                }
                            }
                        }
                        x11rb::protocol::Event::ConfigureNotify(c) => {
                            if let Some(win) = tracked_windows.get_mut(&c.window) {
                                if win.width != c.width as u32 || win.height != c.height as u32 {
                                    win.needs_full_frame = true;
                                }
                                win.x = c.x as i32;
                                win.y = c.y as i32;
                                win.width = c.width as u32;
                                win.height = c.height as u32;

                                let surface = RemoteSurface {
                                    surface_id: win.surface_id.clone(),
                                    app_id: win.app_id.clone(),
                                    title: win.title.clone(),
                                    x: win.x,
                                    y: win.y,
                                    width: win.width,
                                    height: win.height,
                                    state: SurfaceLifecycleState::Configured,
                                    is_transient: win.is_transient,
                                    parent_surface_id: win.parent_surface_id.clone(),
                                    pid: win.pid,
                                };

                                let _ = lifecycle_tx.send(SurfaceLifecycleNotification {
                                    surface,
                                    state: SurfaceLifecycleState::Configured,
                                });
                            }
                        }
                        x11rb::protocol::Event::FocusIn(f) => {
                            if let Some(win) = tracked_windows.get(&f.event) {
                                let surface = RemoteSurface {
                                    surface_id: win.surface_id.clone(),
                                    app_id: win.app_id.clone(),
                                    title: win.title.clone(),
                                    x: win.x,
                                    y: win.y,
                                    width: win.width,
                                    height: win.height,
                                    state: SurfaceLifecycleState::Focused,
                                    is_transient: win.is_transient,
                                    parent_surface_id: win.parent_surface_id.clone(),
                                    pid: win.pid,
                                };

                                let _ = lifecycle_tx.send(SurfaceLifecycleNotification {
                                    surface,
                                    state: SurfaceLifecycleState::Focused,
                                });
                            }
                        }
                        x11rb::protocol::Event::FocusOut(f) => {
                            if let Some(win) = tracked_windows.get(&f.event) {
                                let surface = RemoteSurface {
                                    surface_id: win.surface_id.clone(),
                                    app_id: win.app_id.clone(),
                                    title: win.title.clone(),
                                    x: win.x,
                                    y: win.y,
                                    width: win.width,
                                    height: win.height,
                                    state: SurfaceLifecycleState::Unfocused,
                                    is_transient: win.is_transient,
                                    parent_surface_id: win.parent_surface_id.clone(),
                                    pid: win.pid,
                                };

                                let _ = lifecycle_tx.send(SurfaceLifecycleNotification {
                                    surface,
                                    state: SurfaceLifecycleState::Unfocused,
                                });
                            }
                        }
                        x11rb::protocol::Event::PropertyNotify(p) => {
                            if let Some(win) = tracked_windows.get_mut(&p.window) {
                                let new_title = Self::get_window_title(&conn, p.window);
                                if new_title != win.title {
                                    win.title = new_title;
                                    let surface = RemoteSurface {
                                        surface_id: win.surface_id.clone(),
                                        app_id: win.app_id.clone(),
                                        title: win.title.clone(),
                                        x: win.x,
                                        y: win.y,
                                        width: win.width,
                                        height: win.height,
                                        state: SurfaceLifecycleState::Configured,
                                        is_transient: win.is_transient,
                                        parent_surface_id: win.parent_surface_id.clone(),
                                        pid: win.pid,
                                    };
                                    let _ = lifecycle_tx.send(SurfaceLifecycleNotification {
                                        surface,
                                        state: SurfaceLifecycleState::Configured,
                                    });
                                }
                            }
                        }
                        x11rb::protocol::Event::DestroyNotify(d) => {
                            encoders.remove(&d.window);
                            if let Some(win) = tracked_windows.remove(&d.window) {
                                damage_to_xid.remove(&win.damage_id);
                                xid_to_surface_id.remove(&d.window);
                                surface_id_to_xid.remove(&win.surface_id);

                                let surface = RemoteSurface {
                                    surface_id: win.surface_id.clone(),
                                    app_id: win.app_id.clone(),
                                    title: win.title.clone(),
                                    x: win.x,
                                    y: win.y,
                                    width: win.width,
                                    height: win.height,
                                    state: SurfaceLifecycleState::Destroyed,
                                    is_transient: win.is_transient,
                                    parent_surface_id: win.parent_surface_id.clone(),
                                    pid: win.pid,
                                };

                                let _ = lifecycle_tx.send(SurfaceLifecycleNotification {
                                    surface,
                                    state: SurfaceLifecycleState::Destroyed,
                                });
                            }
                        }
                        x11rb::protocol::Event::DamageNotify(d) => {
                            if let Some(&xid) = damage_to_xid.get(&d.damage) {
                                let _ = damage::subtract(&conn, d.damage, x11rb::NONE, x11rb::NONE);

                                if let Some(win) = tracked_windows.get_mut(&xid) {
                                    let win_w = win.width as i32;
                                    let win_h = win.height as i32;
                                    if win_w <= 0 || win_h <= 0 {
                                        continue;
                                    }

                                    let raw_x = d.area.x as i32;
                                    let raw_y = d.area.y as i32;
                                    let raw_w = d.area.width as i32;
                                    let raw_h = d.area.height as i32;

                                    let clip_x0 = raw_x.max(0);
                                    let clip_y0 = raw_y.max(0);
                                    let clip_x1 = (raw_x + raw_w).min(win_w);
                                    let clip_y1 = (raw_y + raw_h).min(win_h);

                                    if clip_x1 > clip_x0 && clip_y1 > clip_y0 {
                                        let new_x = clip_x0;
                                        let new_y = clip_y0;
                                        let new_w = (clip_x1 - clip_x0) as u32;
                                        let new_h = (clip_y1 - clip_y0) as u32;

                                        win.pending_damage = match win.pending_damage {
                                            Some((cur_x, cur_y, cur_w, cur_h)) => {
                                                let x0 = cur_x.min(new_x);
                                                let y0 = cur_y.min(new_y);
                                                let x1 = (cur_x + cur_w as i32)
                                                    .max(new_x + new_w as i32);
                                                let y1 = (cur_y + cur_h as i32)
                                                    .max(new_y + new_h as i32);
                                                Some((x0, y0, (x1 - x0) as u32, (y1 - y0) as u32))
                                            }
                                            None => Some((new_x, new_y, new_w, new_h)),
                                        };
                                    }
                                }
                            }
                        }
                        _ => {}
                    }
                }

                for win in tracked_windows.values_mut() {
                    let should_capture = win.needs_full_frame
                        || (win.has_sent_initial_frame && win.pending_damage.is_some());
                    if !should_capture || win.width == 0 || win.height == 0 {
                        continue;
                    }

                    let is_full = win.needs_full_frame;
                    let (capture_x, capture_y, capture_w, capture_h) = if is_full {
                        win.pending_damage = None;
                        (0i16, 0i16, win.width as u16, win.height as u16)
                    } else if let Some((dmg_x, dmg_y, dmg_w, dmg_h)) = win.pending_damage.take() {
                        let damage_area = (dmg_w as u64) * (dmg_h as u64);
                        let win_area = (win.width as u64) * (win.height as u64);

                        if win_area > 0 && (damage_area as f64 / win_area as f64) > 0.65 {
                            (0i16, 0i16, win.width as u16, win.height as u16)
                        } else {
                            (dmg_x as i16, dmg_y as i16, dmg_w as u16, dmg_h as u16)
                        }
                    } else {
                        continue;
                    };

                    Self::emit_captured_frame(
                        &conn,
                        win,
                        capture_x,
                        capture_y,
                        capture_w,
                        capture_h,
                        is_full,
                        is_full,
                        active_codec,
                        h264_available,
                        &mut encoders,
                        &frame_tx,
                    );
                }

                if last_reconcile.elapsed() >= RECONCILE_INTERVAL {
                    last_reconcile = Instant::now();
                    for frame in Self::untracked_mapped_windows(&conn, root, &tracked_windows) {
                        debug!(window = frame, "reconciling window missed by MapNotify");
                        Self::register_window(
                            &conn,
                            frame,
                            &mut tracked_windows,
                            &mut damage_to_xid,
                            &mut xid_to_surface_id,
                            &mut surface_id_to_xid,
                            &lifecycle_tx,
                            &pid_to_app_clone,
                            &processes_clone,
                        );
                    }
                }

                let current_surfaces: HashMap<String, RemoteSurface> = tracked_windows
                    .values()
                    .map(|w| {
                        (
                            w.surface_id.clone(),
                            RemoteSurface {
                                surface_id: w.surface_id.clone(),
                                app_id: w.app_id.clone(),
                                title: w.title.clone(),
                                x: w.x,
                                y: w.y,
                                width: w.width,
                                height: w.height,
                                state: if w.is_transient {
                                    SurfaceLifecycleState::Transient
                                } else {
                                    SurfaceLifecycleState::Created
                                },
                                is_transient: w.is_transient,
                                parent_surface_id: w.parent_surface_id.clone(),
                                pid: w.pid,
                            },
                        )
                    })
                    .collect();

                if let Ok(mut lock) = surfaces_store.try_write() {
                    *lock = current_surfaces;
                }

                std::thread::sleep(Duration::from_millis(1));
            }
        });

        info!(
            display = %display_addr,
            codec = %self.current_codec().as_str(),
            h264_available,
            "X11 Remote GUI Backend initialized and running"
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
        let existing_target = {
            if let Ok(procs) = self.processes.read() {
                procs
                    .values()
                    .find(|p| {
                        p.app_id == app_id
                            && p.state == "running"
                            && p.owner_id.as_deref() == owner_id
                    })
                    .and_then(|p| p.surface_ids.first().map(|s| (p.pid, s.clone())))
            } else {
                None
            }
        };

        if let Some((pid, surface_id)) = existing_target {
            let _ = self.focus_surface(&surface_id).await;
            info!(
                pid,
                app = %app_id,
                surface = %surface_id,
                "Reusing existing running process and focusing surface"
            );
            return Ok(pid);
        }

        let mut parts = exec.split_whitespace();
        let binary = parts.next().unwrap_or(app_id);
        let mut resolved_args: Vec<String> = parts
            .filter(|arg| !arg.starts_with('%'))
            .map(ToString::to_string)
            .collect();

        let mut has_scale = false;
        for arg in args {
            if arg.starts_with("--force-device-scale-factor") {
                has_scale = true;
            }
            resolved_args.push(arg.clone());
        }

        let dpi = self.dpi_scale.load(Ordering::Relaxed);
        let scale_factor = (f64::from(dpi) / 96.0).clamp(1.0, 3.0);

        if !has_scale && (binary.contains("chrome") || app_id.contains("chrome")) {
            resolved_args.push(format!("--force-device-scale-factor={scale_factor:.2}"));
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

        let display = self
            .display
            .get()
            .ok_or_else(|| GuiError::ConnectionError("X11 backend is not running".to_string()))?;
        let display_addr = &display.address;
        cmd.env("DISPLAY", display_addr);
        cmd.env("XAUTHORITY", display.auth.path());
        cmd.env("GDK_BACKEND", "x11");
        cmd.env("QT_QPA_PLATFORM", "xcb");
        cmd.env("MOZ_ENABLE_WAYLAND", "0");
        cmd.env_remove("WAYLAND_DISPLAY");

        if scale_factor > 1.05 {
            cmd.env("QT_SCALE_FACTOR", format!("{scale_factor:.2}"));
            cmd.env("GDK_DPI_SCALE", format!("{scale_factor:.2}"));
        }

        let mut child = cmd
            .spawn()
            .map_err(|e| GuiError::SpawnError(format!("Failed to spawn {exec}: {e}")))?;

        let pid = child.id().unwrap_or(0);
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
            surface_ids: Vec::new(),
            owner_id: owner_id.map(ToString::to_string),
        };

        if let Ok(mut procs) = self.processes.write() {
            procs.insert(pid, app_proc);
        }
        if let Ok(mut map) = self.pid_to_app.write() {
            map.insert(pid, app_id.to_string());
        }

        let cmd_tx_clone = self.cmd_tx.clone();
        let pid_to_app_clone = self.pid_to_app.clone();
        let processes_clone = self.processes.clone();
        let shutdown = self.shutdown.subscribe();
        tokio::spawn(async move {
            let status =
                super::wait_for_app(&mut child, pid, scope_unit.as_deref(), shutdown).await;
            let exit_code = status.ok().and_then(|s| s.code());
            if let Ok(mut map) = pid_to_app_clone.write() {
                map.remove(&pid);
            }
            if let Ok(mut procs) = processes_clone.write() {
                if let Some(p) = procs.get_mut(&pid) {
                    p.state = "exited".to_string();
                    p.exit_code = exit_code;
                }
            }
            let _ = cmd_tx_clone.send(X11Command::ProcessExited { pid }).await;
        });

        info!(
            pid = pid,
            app = %app_id,
            exec = %exec,
            display = %display_addr,
            dpi = dpi,
            "Spawned X11 application"
        );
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
        x: i32,
        y: i32,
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
            .send(X11Command::Configure {
                surface_id: surface_id.to_string(),
                x,
                y,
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
        let _ = self.cmd_tx.send(X11Command::SetCodec(codec)).await;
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
            .send(X11Command::SetDpiScale {
                dpi,
                orientation: orientation.to_string(),
            })
            .await;
        Ok(())
    }

    async fn focus_surface(&self, surface_id: &str) -> Result<(), GuiError> {
        self.cmd_tx
            .send(X11Command::Focus {
                surface_id: surface_id.to_string(),
            })
            .await
            .map_err(|e| GuiError::BackendError(e.to_string()))
    }

    async fn snapshot_surface(
        &self,
        surface_id: &str,
        max_dimension: u32,
    ) -> Result<SurfaceSnapshot, GuiError> {
        let (reply_tx, reply_rx) = tokio::sync::oneshot::channel();
        self.cmd_tx
            .send(X11Command::Snapshot {
                surface_id: surface_id.to_string(),
                max_dimension,
                reply: reply_tx,
            })
            .await
            .map_err(|e| GuiError::BackendError(e.to_string()))?;
        // A capture is one XGetImage; if the X11 thread cannot answer shortly the
        // caller gets an error instead of a hung switcher.
        match tokio::time::timeout(Duration::from_secs(5), reply_rx).await {
            Ok(Ok(result)) => result,
            Ok(Err(e)) => Err(GuiError::BackendError(format!(
                "snapshot worker dropped the reply: {e}"
            ))),
            Err(_) => Err(GuiError::BackendError(
                "snapshot timed out after 5s".to_string(),
            )),
        }
    }

    async fn send_input(&self, surface_id: &str, event: GuiInputEvent) -> Result<(), GuiError> {
        self.cmd_tx
            .send(X11Command::Input {
                surface_id: surface_id.to_string(),
                event,
            })
            .await
            .map_err(|e| GuiError::BackendError(e.to_string()))
    }

    async fn close_surface(&self, surface_id: &str) -> Result<bool, GuiError> {
        let matching_surfaces: Vec<String> = {
            let map = self.surfaces.read().await;
            if map.contains_key(surface_id) {
                vec![surface_id.to_string()]
            } else {
                vec![]
            }
        };

        let mut closed_any = false;
        for sid in matching_surfaces {
            let _ = self
                .cmd_tx
                .send(X11Command::Close { surface_id: sid })
                .await;
            closed_any = true;
        }

        if !closed_any && surface_id.starts_with("x11-win-") {
            let _ = self
                .cmd_tx
                .send(X11Command::Close {
                    surface_id: surface_id.to_string(),
                })
                .await;
            closed_any = true;
        }

        Ok(closed_any)
    }

    async fn list_processes(&self) -> Vec<ApplicationProcess> {
        if let Ok(map) = self.processes.read() {
            map.values().cloned().collect()
        } else {
            Vec::new()
        }
    }

    async fn list_surfaces(&self) -> Vec<RemoteSurface> {
        let map = self.surfaces.read().await;
        map.values().cloned().collect()
    }

    async fn refresh_surface(&self, surface_id: Option<&str>) -> Result<(), GuiError> {
        self.cmd_tx
            .send(X11Command::Refresh {
                surface_id: surface_id.map(ToString::to_string),
                force_keyframe: false,
            })
            .await
            .map_err(|e| GuiError::BackendError(e.to_string()))
    }

    async fn request_keyframe(&self, surface_id: Option<&str>) -> Result<(), GuiError> {
        self.cmd_tx
            .send(X11Command::Refresh {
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

impl X11Backend {
    fn get_parent_pid(pid: u32) -> Option<u32> {
        let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
        let rparen = stat.rfind(')')?;
        let rest = stat.get(rparen + 1..)?.trim_start();
        let mut fields = rest.split_whitespace();
        let _state = fields.next()?;
        let ppid_str = fields.next()?;
        ppid_str.parse::<u32>().ok()
    }

    fn find_matching_process(win_pid: u32, map: &HashMap<u32, String>) -> Option<(u32, String)> {
        if let Some(app) = map.get(&win_pid) {
            return Some((win_pid, app.clone()));
        }
        let mut cur = win_pid;
        for _ in 0..10 {
            match Self::get_parent_pid(cur) {
                Some(ppid) if ppid > 1 && ppid != cur => {
                    if let Some(app) = map.get(&ppid) {
                        return Some((ppid, app.clone()));
                    }
                    cur = ppid;
                }
                _ => break,
            }
        }
        None
    }

    fn register_window(
        conn: &impl Connection,
        win: u32,
        tracked_windows: &mut HashMap<u32, X11TrackedWindow>,
        damage_to_xid: &mut HashMap<u32, u32>,
        xid_to_surface_id: &mut HashMap<u32, String>,
        surface_id_to_xid: &mut HashMap<String, u32>,
        lifecycle_tx: &broadcast::Sender<SurfaceLifecycleNotification>,
        pid_to_app: &Arc<std::sync::RwLock<HashMap<u32, String>>>,
        processes: &Arc<std::sync::RwLock<HashMap<u32, ApplicationProcess>>>,
    ) {
        if tracked_windows.contains_key(&win) {
            return;
        }

        let mut is_transient = false;
        let mut parent_surface_id = None;
        if let Ok(prop) = get_property(
            conn,
            false,
            win,
            AtomEnum::WM_TRANSIENT_FOR,
            AtomEnum::WINDOW,
            0,
            1,
        ) {
            if let Ok(reply) = prop.reply() {
                if reply.format == 32 && reply.value.len() >= 4 {
                    let parent_xid = u32::from_ne_bytes([
                        reply.value[0],
                        reply.value[1],
                        reply.value[2],
                        reply.value[3],
                    ]);
                    is_transient = true;
                    parent_surface_id = xid_to_surface_id.get(&parent_xid).cloned();
                }
            }
        }

        let geom = match get_geometry(conn, win).map(|c| c.reply()) {
            Ok(Ok(g)) => g,
            _ => return,
        };

        if geom.width < 32 || geom.height < 32 {
            debug!(
                window = win,
                width = geom.width,
                height = geom.height,
                "MapNotify for undersized window; not registering a surface"
            );
            return;
        }

        // A window manager reparents real clients into a frame window: MapNotify
        // then names the frame, which carries none of the client's properties.
        // Reading identity from the frame loses the title, WM_CLASS and
        // _NET_WM_PID, so every managed window looked ownerless. Resolve to the
        // client window first and read everything from there.
        let (client_win, pid) = Self::resolve_client(conn, win);

        let title = Self::get_window_title(conn, client_win);
        let (matched_pid, app_id) = if let Some(p) = pid {
            let matched_opt = if let Ok(map) = pid_to_app.read() {
                Self::find_matching_process(p, &map)
            } else {
                None
            };
            if let Some((mpid, mapp)) = matched_opt {
                (Some(mpid), mapp)
            } else {
                let wm_class = Self::get_window_wm_class(conn, client_win)
                    .unwrap_or_else(|| "x11-app".to_string());
                (Some(p), wm_class)
            }
        } else {
            let wm_class = Self::get_window_wm_class(conn, client_win)
                .unwrap_or_else(|| "x11-app".to_string());
            // Some toolkits (xmessage, Tk apps) never set `_NET_WM_PID`, which
            // would leave their windows unattributed and a launch wait hanging.
            // Fall back to a running app whose id matches the window class.
            let matched_opt = pid_to_app.read().ok().and_then(|map| {
                let needle = wm_class.to_ascii_lowercase();
                map.iter()
                    .find(|(_, app)| {
                        let app_lower = app.to_ascii_lowercase();
                        app_lower == needle
                            || needle.starts_with(&app_lower)
                            || app_lower.starts_with(&needle)
                    })
                    .map(|(&pid, app)| (pid, app.clone()))
            });
            if let Some((mpid, mapp)) = matched_opt {
                (Some(mpid), mapp)
            } else {
                (None, wm_class)
            }
        };

        let dmg_id = match conn.generate_id() {
            Ok(id) => id,
            Err(_) => return,
        };

        if damage::create(conn, dmg_id, win, ReportLevel::BOUNDING_BOX)
            .map(|c| c.check())
            .is_err()
        {
            return;
        }

        if let Ok(cookie) = change_window_attributes(
            conn,
            win,
            &ChangeWindowAttributesAux::new().event_mask(
                EventMask::STRUCTURE_NOTIFY | EventMask::FOCUS_CHANGE | EventMask::PROPERTY_CHANGE,
            ),
        ) {
            let _ = cookie.check();
        }

        let surface_id = format!("x11-win-0x{win:x}-{}", uuid::Uuid::new_v4().simple());
        let state = if is_transient {
            SurfaceLifecycleState::Transient
        } else {
            SurfaceLifecycleState::Created
        };

        if let Some(mpid) = matched_pid {
            if let Ok(mut procs) = processes.write() {
                if let Some(proc) = procs.get_mut(&mpid) {
                    if !proc.surface_ids.contains(&surface_id) {
                        proc.surface_ids.push(surface_id.clone());
                    }
                }
            }
        }

        let tracked = X11TrackedWindow {
            surface_id: surface_id.clone(),
            xid: win,
            damage_id: dmg_id,
            app_id: app_id.clone(),
            pid: matched_pid,
            title: title.clone(),
            x: geom.x as i32,
            y: geom.y as i32,
            width: geom.width as u32,
            height: geom.height as u32,
            is_transient,
            parent_surface_id: parent_surface_id.clone(),
            sequence: 0,
            pending_damage: None,
            needs_full_frame: true,
            has_sent_initial_frame: false,
        };

        tracked_windows.insert(win, tracked);
        damage_to_xid.insert(dmg_id, win);
        xid_to_surface_id.insert(win, surface_id.clone());
        surface_id_to_xid.insert(surface_id.clone(), win);

        let surface = RemoteSurface {
            surface_id,
            app_id,
            title,
            x: geom.x as i32,
            y: geom.y as i32,
            width: geom.width as u32,
            height: geom.height as u32,
            state,
            is_transient,
            parent_surface_id,
            pid: matched_pid,
        };

        let _ = lifecycle_tx.send(SurfaceLifecycleNotification { surface, state });
    }

    /// Resolves a possibly-WM-created frame window back to the real client window.
    ///
    /// A window manager reparents each top-level client into a frame it owns, so
    /// `MapNotify` names the frame. Frames carry none of the client's identity
    /// properties (`WM_CLASS`, `_NET_WM_NAME`, `_NET_WM_PID`), which leaves the
    /// surface untitled and unassociated. Walk down through reparent containers
    /// to the window that actually holds those properties.
    /// Resolves a possibly-WM-created frame window back to the real client window.
    ///
    /// A window manager reparents each top-level client into a frame it owns, so
    /// `MapNotify` names the frame. Frames carry none of the client's identity
    /// properties (`WM_CLASS`, `_NET_WM_NAME`, `_NET_WM_PID`), which leaves the
    /// surface untitled and unassociated. Search the frame's subtree breadth
    /// first for the window that actually holds those properties.
    ///
    /// This runs on the X11 event loop, so it is a single bounded walk with no
    /// waiting: a blocking retry loop here starves damage events and stalls the
    /// first frame of every window.
    fn resolve_client(conn: &impl RequestConnection, win: u32) -> (u32, Option<u32>) {
        let mut best: Option<(u32, u32)> = None; // (score, xid)
        let mut queue = std::collections::VecDeque::from([win]);
        let mut visited = 0usize;
        while let Some(current) = queue.pop_front() {
            if visited >= 64 {
                break;
            }
            visited += 1;
            let pid = Self::get_window_pid(conn, current);
            let class = Self::get_window_wm_class(conn, current);
            let score = u32::from(pid.is_some()) * 2 + u32::from(class.is_some());
            if score > 0 && best.is_none_or(|(best_score, _)| score > best_score) {
                best = Some((score, current));
                if score == 3 {
                    break;
                }
            }
            if let Ok(cookie) = conn.query_tree(current) {
                if let Ok(reply) = cookie.reply() {
                    queue.extend(reply.children.iter().copied());
                }
            }
        }
        match best {
            Some((_, xid)) => (xid, Self::get_window_pid(conn, xid)),
            None => (win, Self::get_window_pid(conn, win)),
        }
    }

    /// Lists top-level windows that are mapped but not yet tracked.
    ///
    /// `MapNotify` is the normal path, but a client reparented by the window
    /// manager can be mapped inside a frame whose own map event races our
    /// selection, and some managers map before the client sets `_NET_WM_PID`.
    /// Both cases leave a live, visible window with no surface. The event loop
    /// calls this on a slow timer as a safety net so a missed event cannot
    /// hide an application forever.
    fn untracked_mapped_windows(
        conn: &impl Connection,
        root: u32,
        tracked_windows: &HashMap<u32, X11TrackedWindow>,
    ) -> Vec<u32> {
        let Ok(cookie) = conn.query_tree(root) else {
            return Vec::new();
        };
        let Ok(reply) = cookie.reply() else {
            return Vec::new();
        };
        let mut pending = Vec::new();
        for &frame in &reply.children {
            if tracked_windows.contains_key(&frame) {
                continue;
            }
            let is_mapped = get_window_attributes(conn, frame)
                .ok()
                .and_then(|c| c.reply().ok())
                .is_some_and(|a| a.map_state == MapState::VIEWABLE);
            if !is_mapped {
                continue;
            }
            // The WM frame is small while the client is still resizing into it;
            // resolve first so the size check runs against the real client.
            let (client, _) = Self::resolve_client(conn, frame);
            if tracked_windows.contains_key(&client) {
                continue;
            }
            if let Ok(Ok(geometry)) = get_geometry(conn, client).map(|c| c.reply()) {
                if geometry.width >= 32 && geometry.height >= 32 {
                    pending.push(frame);
                }
            }
        }
        pending
    }

    fn get_window_pid(conn: &impl RequestConnection, win: u32) -> Option<u32> {
        let net_wm_pid_atom = conn
            .intern_atom(false, b"_NET_WM_PID")
            .ok()?
            .reply()
            .ok()?
            .atom;
        let prop = get_property(conn, false, win, net_wm_pid_atom, AtomEnum::CARDINAL, 0, 1)
            .ok()?
            .reply()
            .ok()?;

        if prop.format == 32 && prop.value.len() >= 4 {
            let pid =
                u32::from_ne_bytes([prop.value[0], prop.value[1], prop.value[2], prop.value[3]]);
            if pid > 0 {
                return Some(pid);
            }
        }
        None
    }

    fn get_window_wm_class(conn: &impl RequestConnection, win: u32) -> Option<String> {
        let prop = get_property(
            conn,
            false,
            win,
            AtomEnum::WM_CLASS,
            AtomEnum::STRING,
            0,
            128,
        )
        .ok()?
        .reply()
        .ok()?;

        if !prop.value.is_empty() {
            let parts: Vec<&[u8]> = prop
                .value
                .split(|&b| b == 0)
                .filter(|p| !p.is_empty())
                .collect();
            if let Some(first) = parts.first() {
                return Some(String::from_utf8_lossy(first).to_string());
            }
        }
        None
    }

    fn get_window_title(conn: &impl RequestConnection, win: u32) -> String {
        let net_wm_name_atom = conn
            .intern_atom(false, b"_NET_WM_NAME")
            .ok()
            .and_then(|c| c.reply().ok())
            .map(|r| r.atom);
        let utf8_string_atom = conn
            .intern_atom(false, b"UTF8_STRING")
            .ok()
            .and_then(|c| c.reply().ok())
            .map(|r| r.atom);

        if let (Some(net_name), Some(utf8)) = (net_wm_name_atom, utf8_string_atom) {
            if let Ok(prop) = get_property(conn, false, win, net_name, utf8, 0, 256) {
                if let Ok(reply) = prop.reply() {
                    if !reply.value.is_empty() {
                        return String::from_utf8_lossy(&reply.value).to_string();
                    }
                }
            }
        }

        if let Ok(prop) = get_property(
            conn,
            false,
            win,
            AtomEnum::WM_NAME,
            AtomEnum::STRING,
            0,
            256,
        ) {
            if let Ok(reply) = prop.reply() {
                if !reply.value.is_empty() {
                    return String::from_utf8_lossy(&reply.value).to_string();
                }
            }
        }
        format!("Window-0x{win:x}")
    }

    fn close_window(conn: &impl Connection, win: u32) {
        let wm_protocols_atom = conn
            .intern_atom(false, b"WM_PROTOCOLS")
            .ok()
            .and_then(|c| c.reply().ok())
            .map(|r| r.atom);
        let wm_delete_window_atom = conn
            .intern_atom(false, b"WM_DELETE_WINDOW")
            .ok()
            .and_then(|c| c.reply().ok())
            .map(|r| r.atom);

        let mut supports_delete = false;
        if let (Some(protocols), Some(delete_atom)) = (wm_protocols_atom, wm_delete_window_atom) {
            if let Ok(prop) = get_property(conn, false, win, protocols, AtomEnum::ATOM, 0, 32) {
                if let Ok(reply) = prop.reply() {
                    let atoms: Vec<u32> =
                        reply.value32().map(|it| it.collect()).unwrap_or_default();
                    if atoms.contains(&delete_atom) {
                        supports_delete = true;
                        let event = ClientMessageEvent {
                            response_type: CLIENT_MESSAGE_EVENT,
                            format: 32,
                            sequence: 0,
                            window: win,
                            type_: protocols,
                            data: ClientMessageData::from([
                                delete_atom,
                                x11rb::CURRENT_TIME,
                                0,
                                0,
                                0,
                            ]),
                        };
                        let _ = conn.send_event(false, win, EventMask::NO_EVENT, event);
                    }
                }
            }
        }

        if !supports_delete {
            let _ = destroy_window(conn, win);
        }
        let _ = conn.flush();
    }
}

impl Drop for X11Backend {
    fn drop(&mut self) {
        self.running.store(false, Ordering::Relaxed);
        // kill_on_drop covers the WM, but an explicit start_kill makes shutdown
        // deterministic instead of waiting for the runtime to reap the child.
        if let Ok(mut wm) = self.wm_child.try_write() {
            if let Some(child) = wm.as_mut() {
                let _ = child.start_kill();
            }
        }
    }
}

#[cfg(test)]
mod snapshot_tests {
    use super::downscale_rgba_box;

    /// Builds a `w × h` RGBA image whose red channel is `x * step`.
    fn ramp(width: u32, height: u32, step: u8) -> Vec<u8> {
        let mut data = vec![255u8; (width as usize) * (height as usize) * 4];
        for y in 0..height {
            for x in 0..width {
                let idx = ((y as usize) * (width as usize) + (x as usize)) * 4;
                data[idx] = x as u8 * step;
            }
        }
        data
    }

    #[test]
    fn downscale_averages_each_block() {
        // 32 wide, cap 16 → 16 columns, each the mean of its 2x2 block.
        let data = ramp(32, 32, 8);
        let (out, width, height) = downscale_rgba_box(&data, 32, 32, 16);
        assert_eq!((width, height), (16, 16));
        assert_eq!(out.len(), 16 * 16 * 4);
        // Columns 0/1 average to (0+8)/2 = 4, columns 2/3 to (16+24)/2 = 20.
        assert_eq!(out[0], 4);
        assert_eq!(out[4], 20);
        // Alpha stays fully opaque through the average.
        assert_eq!(out[3], 255);
    }

    #[test]
    fn images_under_the_cap_keep_their_size() {
        let data = ramp(3, 2, 20);
        let (out, width, height) = downscale_rgba_box(&data, 3, 2, 200);
        assert_eq!((width, height), (3, 2));
        assert_eq!(out, data);
    }

    #[test]
    fn tall_images_are_capped_by_the_long_edge() {
        let data = ramp(10, 400, 1);
        let (_, width, height) = downscale_rgba_box(&data, 10, 400, 100);
        assert!(height <= 100, "height {height} exceeded the cap");
        assert!(width >= 2, "width collapsed to {width}");
        assert_eq!(height, 100);
    }
}
