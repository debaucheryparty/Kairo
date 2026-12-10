use std::io::{Read, Write};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::sync::{Mutex, OnceLock};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use tracing::{debug, warn};

use super::GuiError;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EncodedAccessUnit {
    pub data: Vec<u8>,
    pub is_keyframe: bool,
    pub width: u32,
    pub height: u32,
}

#[must_use]
pub fn align_even(dim: u32) -> u32 {
    let clamped = dim.max(2);
    if clamped.is_multiple_of(2) {
        clamped
    } else {
        clamped + 1
    }
}

/// Scans an Annex-B byte stream and returns the H.264 NAL unit type (`header & 0x1F`)
/// for each start-code delimited NAL unit.
#[must_use]
pub fn parse_annex_b_nal_types(data: &[u8]) -> Vec<u8> {
    let mut nal_types = Vec::new();
    let mut i = 0;
    while i + 3 < data.len() {
        let start_code_len = if data[i] == 0 && data[i + 1] == 0 && data[i + 2] == 1 {
            Some(3)
        } else if i + 4 < data.len()
            && data[i] == 0
            && data[i + 1] == 0
            && data[i + 2] == 0
            && data[i + 3] == 1
        {
            Some(4)
        } else {
            None
        };

        if let Some(sc_len) = start_code_len {
            let hdr_idx = i + sc_len;
            if hdr_idx < data.len() {
                nal_types.push(data[hdr_idx] & 0x1F);
            }
            i = hdr_idx + 1;
        } else {
            i += 1;
        }
    }
    nal_types
}

/// Returns true if the Annex-B payload contains an IDR slice NAL unit (`type == 5`).
#[must_use]
pub fn contains_idr_keyframe(data: &[u8]) -> bool {
    parse_annex_b_nal_types(data).into_iter().any(|t| t == 5)
}

#[must_use]
pub fn is_ffmpeg_x264_available() -> bool {
    static AVAILABLE: OnceLock<bool> = OnceLock::new();
    *AVAILABLE.get_or_init(|| {
        let Ok(out) = Command::new("ffmpeg")
            .args(["-hide_banner", "-encoders"])
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .output()
        else {
            return false;
        };
        if !out.status.success() {
            return false;
        }
        let text = String::from_utf8_lossy(&out.stdout);
        text.contains("libx264")
    })
}

/// Pads a tightly packed 4-bpp BGRA buffer to `enc_w x enc_h` by replicating the last
/// column/row (or zeroing) if the source window dimensions are odd or < 2px.
#[must_use]
pub fn pad_bgra_to_even(bgra: &[u8], src_w: u32, src_h: u32, enc_w: u32, enc_h: u32) -> Vec<u8> {
    if src_w == enc_w && src_h == enc_h && bgra.len() == (src_w as usize) * (src_h as usize) * 4 {
        return bgra.to_vec();
    }

    let mut out = vec![0u8; (enc_w as usize) * (enc_h as usize) * 4];
    let copy_w = src_w.min(enc_w) as usize;
    let copy_h = src_h.min(enc_h) as usize;
    let src_stride = (src_w as usize) * 4;
    let dst_stride = (enc_w as usize) * 4;

    for row in 0..copy_h {
        let src_start = row * src_stride;
        let src_end = src_start + copy_w * 4;
        if src_end <= bgra.len() {
            let dst_start = row * dst_stride;
            out[dst_start..dst_start + copy_w * 4].copy_from_slice(&bgra[src_start..src_end]);
            if (enc_w as usize) > copy_w && copy_w > 0 {
                let last_px = &bgra[src_end - 4..src_end];
                for x in copy_w..(enc_w as usize) {
                    let px_start = dst_start + x * 4;
                    out[px_start..px_start + 4].copy_from_slice(last_px);
                }
            }
        }
    }

    if (enc_h as usize) > copy_h && copy_h > 0 {
        let last_row_start = (copy_h - 1) * dst_stride;
        let last_row = out[last_row_start..last_row_start + dst_stride].to_vec();
        for row in copy_h..(enc_h as usize) {
            let dst_start = row * dst_stride;
            out[dst_start..dst_start + dst_stride].copy_from_slice(&last_row);
        }
    }

    out
}

/// Finds the byte offset of the second Annex-B start code that begins an Access Unit
/// (`AUD == 9`), starting search after offset 0.
fn find_next_aud_offset(buf: &[u8]) -> Option<usize> {
    let mut i = 4;
    while i + 4 < buf.len() {
        let (sc_len, is_sc) = if buf[i] == 0 && buf[i + 1] == 0 && buf[i + 2] == 1 {
            (3, true)
        } else if buf[i] == 0 && buf[i + 1] == 0 && buf[i + 2] == 0 && buf[i + 3] == 1 {
            (4, true)
        } else {
            (0, false)
        };
        if is_sc {
            let hdr_idx = i + sc_len;
            if hdr_idx < buf.len() && (buf[hdr_idx] & 0x1F) == 9 {
                return Some(i);
            }
            i = hdr_idx + 1;
        } else {
            i += 1;
        }
    }
    None
}

fn buffer_has_slice_nal(buf: &[u8]) -> bool {
    parse_annex_b_nal_types(buf)
        .into_iter()
        .any(|t| t == 1 || t == 5)
}

pub struct H264StreamEncoder {
    input_width: u32,
    input_height: u32,
    enc_width: u32,
    enc_height: u32,
    fps: u32,
    force_idr: bool,
    child: Option<Child>,
    stdin: Option<ChildStdin>,
    chunk_rx: Option<Receiver<Vec<u8>>>,
    reader_thread: Option<JoinHandle<()>>,
    pending_annex_b: Vec<u8>,
    vaapi_preferred: bool,
}

impl H264StreamEncoder {
    pub fn new(width: u32, height: u32, fps: u32) -> Result<Self, GuiError> {
        let fps = fps.clamp(5, 60);
        let vaapi_preferred = std::env::var("KAIRO_VIDEO_ENCODER")
            .ok()
            .is_some_and(|v| v.eq_ignore_ascii_case("vaapi"));

        let mut encoder = Self {
            input_width: width.max(1),
            input_height: height.max(1),
            enc_width: align_even(width),
            enc_height: align_even(height),
            fps,
            force_idr: true,
            child: None,
            stdin: None,
            chunk_rx: None,
            reader_thread: None,
            pending_annex_b: Vec::with_capacity(64 * 1024),
            vaapi_preferred,
        };
        encoder.spawn_ffmpeg()?;
        Ok(encoder)
    }

    #[must_use]
    pub fn encoded_dimensions(&self) -> (u32, u32) {
        (self.enc_width, self.enc_height)
    }

    pub fn force_keyframe(&mut self) {
        self.force_idr = true;
    }

    fn shutdown_child(&mut self) {
        drop(self.stdin.take());
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
        if let Some(handle) = self.reader_thread.take() {
            let _ = handle.join();
        }
        self.chunk_rx = None;
        self.pending_annex_b.clear();
    }

    fn spawn_ffmpeg(&mut self) -> Result<(), GuiError> {
        self.shutdown_child();

        let size_arg = format!("{}x{}", self.enc_width, self.enc_height);
        let fps_arg = self.fps.to_string();
        let gop_arg = (self.fps * 2).to_string();

        // Try VAAPI only when explicitly requested and DRM render node exists,
        // otherwise use deterministic zero-latency libx264 baseline profile.
        let use_vaapi =
            self.vaapi_preferred && std::path::Path::new("/dev/dri/renderD128").exists();

        let mut cmd = Command::new("ffmpeg");
        cmd.args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-f",
            "rawvideo",
            "-pix_fmt",
            "bgra",
            "-s",
            &size_arg,
            "-r",
            &fps_arg,
            "-i",
            "pipe:0",
            "-an",
        ]);

        if use_vaapi {
            cmd.args([
                "-vaapi_device",
                "/dev/dri/renderD128",
                "-vf",
                "format=nv12,hwupload",
                "-c:v",
                "h264_vaapi",
                "-g",
                &gop_arg,
                "-bf",
                "0",
            ]);
        } else {
            cmd.args([
                "-c:v",
                "libx264",
                "-preset",
                "ultrafast",
                "-tune",
                "zerolatency",
                "-profile:v",
                "baseline",
                "-level",
                "3.1",
                "-pix_fmt",
                "yuv420p",
                "-g",
                &gop_arg,
                "-keyint_min",
                "1",
                "-sc_threshold",
                "0",
                "-bf",
                "0",
                "-x264-params",
                "repeat-headers=1:aud=1:slices=1",
            ]);
        }

        cmd.args(["-flush_packets", "1", "-f", "h264", "pipe:1"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());

        let mut child = cmd.spawn().map_err(|e| {
            GuiError::SpawnError(format!("failed to spawn ffmpeg h264 encoder: {e}"))
        })?;

        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| GuiError::BackendError("ffmpeg stdin pipe missing".to_string()))?;
        let mut stdout = child
            .stdout
            .take()
            .ok_or_else(|| GuiError::BackendError("ffmpeg stdout pipe missing".to_string()))?;
        let stderr = child.stderr.take();

        let (tx, rx) = mpsc::channel::<Vec<u8>>();
        let reader_thread = std::thread::spawn(move || {
            let mut buf = [0u8; 65536];
            loop {
                match stdout.read(&mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        if tx.send(buf[..n].to_vec()).is_err() {
                            break;
                        }
                    }
                }
            }
            if let Some(mut err_pipe) = stderr {
                let mut err_msg = String::new();
                if err_pipe.read_to_string(&mut err_msg).is_ok() && !err_msg.trim().is_empty() {
                    debug!(ffmpeg_stderr = %err_msg.trim(), "ffmpeg encoder exited with stderr");
                }
            }
        });

        self.child = Some(child);
        self.stdin = Some(stdin);
        self.chunk_rx = Some(rx);
        self.reader_thread = Some(reader_thread);
        self.force_idr = false;
        Ok(())
    }

    pub fn encode_bgra(
        &mut self,
        bgra: &[u8],
        width: u32,
        height: u32,
    ) -> Result<Option<EncodedAccessUnit>, GuiError> {
        let w = width.max(1);
        let h = height.max(1);
        let needed_bytes = (w as usize) * (h as usize) * 4;
        if bgra.len() < needed_bytes {
            return Err(GuiError::BackendError(format!(
                "short BGRA buffer: got {} bytes, need {} bytes for {}x{}",
                bgra.len(),
                needed_bytes,
                w,
                h
            )));
        }

        if self.force_idr || w != self.input_width || h != self.input_height || self.child.is_none()
        {
            self.input_width = w;
            self.input_height = h;
            self.enc_width = align_even(w);
            self.enc_height = align_even(h);
            if let Err(e) = self.spawn_ffmpeg() {
                if self.vaapi_preferred {
                    warn!(error = %e, "VAAPI encoder failed, falling back to libx264");
                    self.vaapi_preferred = false;
                    self.spawn_ffmpeg()?;
                } else {
                    return Err(e);
                }
            }
        }

        let payload =
            pad_bgra_to_even(&bgra[..needed_bytes], w, h, self.enc_width, self.enc_height);
        let stdin = self
            .stdin
            .as_mut()
            .ok_or_else(|| GuiError::BackendError("encoder stdin closed".to_string()))?;

        if let Err(e) = stdin.write_all(&payload).and_then(|()| stdin.flush()) {
            warn!(error = %e, "ffmpeg write_all failed, respawning encoder");
            self.force_idr = true;
            return Err(GuiError::BackendError(format!(
                "ffmpeg stdin write error: {e}"
            )));
        }

        let rx = self
            .chunk_rx
            .as_ref()
            .ok_or_else(|| GuiError::BackendError("encoder stdout channel missing".to_string()))?;

        let deadline = Instant::now() + Duration::from_millis(750);
        while Instant::now() < deadline {
            if let Some(split_at) = find_next_aud_offset(&self.pending_annex_b) {
                let au_bytes = self.pending_annex_b.drain(..split_at).collect::<Vec<u8>>();
                let is_keyframe = contains_idr_keyframe(&au_bytes);
                return Ok(Some(EncodedAccessUnit {
                    data: au_bytes,
                    is_keyframe,
                    width: self.enc_width,
                    height: self.enc_height,
                }));
            }

            let wait = if buffer_has_slice_nal(&self.pending_annex_b) {
                Duration::from_millis(3)
            } else {
                deadline.saturating_duration_since(Instant::now())
            };

            match rx.recv_timeout(wait) {
                Ok(chunk) => self.pending_annex_b.extend_from_slice(&chunk),
                Err(RecvTimeoutError::Timeout) => {
                    if buffer_has_slice_nal(&self.pending_annex_b) {
                        let au_bytes = std::mem::take(&mut self.pending_annex_b);
                        let is_keyframe = contains_idr_keyframe(&au_bytes);
                        return Ok(Some(EncodedAccessUnit {
                            data: au_bytes,
                            is_keyframe,
                            width: self.enc_width,
                            height: self.enc_height,
                        }));
                    }
                }
                Err(RecvTimeoutError::Disconnected) => {
                    if !self.pending_annex_b.is_empty() {
                        let au_bytes = std::mem::take(&mut self.pending_annex_b);
                        let is_keyframe = contains_idr_keyframe(&au_bytes);
                        return Ok(Some(EncodedAccessUnit {
                            data: au_bytes,
                            is_keyframe,
                            width: self.enc_width,
                            height: self.enc_height,
                        }));
                    }
                    self.force_idr = true;
                    return Err(GuiError::BackendError(
                        "ffmpeg stdout pipe disconnected".to_string(),
                    ));
                }
            }
        }

        if buffer_has_slice_nal(&self.pending_annex_b) {
            let au_bytes = std::mem::take(&mut self.pending_annex_b);
            let is_keyframe = contains_idr_keyframe(&au_bytes);
            return Ok(Some(EncodedAccessUnit {
                data: au_bytes,
                is_keyframe,
                width: self.enc_width,
                height: self.enc_height,
            }));
        }

        Ok(None)
    }
}

impl Drop for H264StreamEncoder {
    fn drop(&mut self) {
        self.shutdown_child();
    }
}

/// Shared GOP-aware H.264 / raw-frame send queue per surface.
/// Prevents corrupting P-frame reference chains when backpressure occurs.
#[derive(Debug)]
pub struct QueuedFrame {
    pub sequence: u64,
    pub codec: String,
    pub is_keyframe: bool,
    pub is_full_frame: bool,
    pub payload: Vec<u8>,
}

#[derive(Debug, Default)]
pub struct SurfaceFrameQueue {
    per_surface: std::collections::HashMap<String, std::collections::VecDeque<QueuedFrame>>,
    order: std::collections::VecDeque<String>,
    needs_recovery: std::collections::HashSet<String>,
    max_gop_backlog: usize,
}

impl SurfaceFrameQueue {
    #[must_use]
    pub fn new(max_gop_backlog: usize) -> Self {
        Self {
            per_surface: std::collections::HashMap::new(),
            order: std::collections::VecDeque::new(),
            needs_recovery: std::collections::HashSet::new(),
            max_gop_backlog: max_gop_backlog.max(2),
        }
    }

    /// Enqueues a frame for `surface_id`.
    /// Returns `true` if backlog overflow occurred and an IDR keyframe recovery should be requested.
    pub fn push(&mut self, surface_id: String, frame: QueuedFrame) -> bool {
        let queue = self.per_surface.entry(surface_id.clone()).or_default();

        if !self.order.iter().any(|id| id == &surface_id) {
            self.order.push_back(surface_id.clone());
        }

        if frame.codec != "h264" && frame.is_full_frame {
            queue.clear();
            self.needs_recovery.remove(&surface_id);
            queue.push_back(frame);
            return false;
        }

        if frame.is_keyframe {
            // A fresh IDR cleanly supersedes all earlier queued frames for this surface.
            queue.clear();
            self.needs_recovery.remove(&surface_id);
            queue.push_back(frame);
            return false;
        }

        // If waiting for IDR recovery after a backlog drop, drop stale delta frames
        // until the fresh IDR arrives.
        if self.needs_recovery.contains(&surface_id) {
            return false;
        }

        if queue.len() >= self.max_gop_backlog {
            queue.clear();
            self.needs_recovery.insert(surface_id);
            return true;
        }

        queue.push_back(frame);
        false
    }

    pub fn pop_next(&mut self) -> Option<(String, QueuedFrame)> {
        let len = self.order.len();
        for _ in 0..len {
            let sid = self.order.pop_front()?;
            if let Some(q) = self.per_surface.get_mut(&sid) {
                if let Some(frame) = q.pop_front() {
                    if !q.is_empty() {
                        self.order.push_back(sid.clone());
                    }
                    return Some((sid, frame));
                }
            }
        }
        None
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.per_surface
            .values()
            .all(std::collections::VecDeque::is_empty)
    }

    #[must_use]
    pub fn len_for_surface(&self, surface_id: &str) -> usize {
        self.per_surface
            .get(surface_id)
            .map_or(0, std::collections::VecDeque::len)
    }
}

/// Keeps global encoder test synchronization deterministic if multiple tests run together.
#[allow(dead_code)]
static ENCODER_MUTEX: OnceLock<Mutex<()>> = OnceLock::new();

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn annex_b_parser_detects_sps_pps_and_idr() {
        let sample = [
            0x00, 0x00, 0x00, 0x01, 0x09, 0x10, // AUD (9)
            0x00, 0x00, 0x00, 0x01, 0x67, 0x42, 0xE0, 0x1E, // SPS (7)
            0x00, 0x00, 0x00, 0x01, 0x68, 0xCE, 0x3C, 0x80, // PPS (8)
            0x00, 0x00, 0x00, 0x01, 0x65, 0x88, 0x84, // IDR (5)
        ];
        let nals = parse_annex_b_nal_types(&sample);
        assert_eq!(nals, vec![9, 7, 8, 5]);
        assert!(contains_idr_keyframe(&sample));

        let p_frame = [0x00, 0x00, 0x01, 0x41, 0x9A, 0x02];
        assert_eq!(parse_annex_b_nal_types(&p_frame), vec![1]);
        assert!(!contains_idr_keyframe(&p_frame));
    }

    #[test]
    fn pad_bgra_aligns_odd_dimensions() {
        let src = vec![0xAAu8; 3 * 3 * 4];
        let padded = pad_bgra_to_even(&src, 3, 3, 4, 4);
        assert_eq!(padded.len(), 4 * 4 * 4);
        assert!(padded.iter().all(|&b| b == 0xAA));
    }

    #[test]
    fn gop_queue_truncates_only_on_keyframe_and_triggers_recovery() {
        let mut q = SurfaceFrameQueue::new(3);
        let mk = |seq: u64, key: bool| QueuedFrame {
            sequence: seq,
            codec: "h264".to_string(),
            is_keyframe: key,
            is_full_frame: true,
            payload: vec![seq as u8],
        };

        assert!(!q.push("s1".into(), mk(1, true)));
        assert!(!q.push("s1".into(), mk(2, false)));
        assert!(!q.push("s1".into(), mk(3, false)));
        assert_eq!(q.len_for_surface("s1"), 3);

        // Backlog overflow clears P-frames and demands IDR recovery
        assert!(q.push("s1".into(), mk(4, false)));
        assert_eq!(q.len_for_surface("s1"), 0);

        // Subsequent P-frames are ignored while waiting for IDR
        assert!(!q.push("s1".into(), mk(5, false)));
        assert_eq!(q.len_for_surface("s1"), 0);

        // Fresh IDR clears recovery gate and starts clean GOP
        assert!(!q.push("s1".into(), mk(6, true)));
        assert!(!q.push("s1".into(), mk(7, false)));
        assert_eq!(q.len_for_surface("s1"), 2);

        let (sid, f1) = q.pop_next().unwrap();
        assert_eq!(sid, "s1");
        assert_eq!(f1.sequence, 6);
        assert!(f1.is_keyframe);

        let (_, f2) = q.pop_next().unwrap();
        assert_eq!(f2.sequence, 7);
        assert!(!f2.is_keyframe);
    }

    #[test]
    fn real_ffmpeg_encodes_annex_b_idr_pframe_and_forced_idr() {
        if !is_ffmpeg_x264_available() {
            eprintln!("Skipping H.264 encoder test: ffmpeg libx264 unavailable");
            return;
        }

        let mut enc = H264StreamEncoder::new(161, 91, 30).unwrap();
        assert_eq!(enc.encoded_dimensions(), (162, 92));

        let mut frame1 = vec![0u8; 161 * 91 * 4];
        for px in frame1.as_chunks_mut::<4>().0 {
            px[0] = 0x20;
            px[1] = 0x80;
            px[2] = 0xE0;
            px[3] = 0xFF;
        }

        let au1 = enc.encode_bgra(&frame1, 161, 91).unwrap().unwrap();
        let nals1 = parse_annex_b_nal_types(&au1.data);
        assert!(
            au1.is_keyframe,
            "first frame must be IDR, got NALs {nals1:?}"
        );
        assert!(nals1.contains(&7), "expected SPS NAL 7 in {nals1:?}");
        assert!(nals1.contains(&8), "expected PPS NAL 8 in {nals1:?}");
        assert!(nals1.contains(&5), "expected IDR NAL 5 in {nals1:?}");

        // Second frame with slight change -> non-IDR P-frame
        let mut frame2 = frame1.clone();
        for px in frame2[..161 * 20 * 4].as_chunks_mut::<4>().0 {
            px[0] = 0xFF;
            px[1] = 0x10;
            px[2] = 0x10;
        }
        let au2 = enc.encode_bgra(&frame2, 161, 91).unwrap().unwrap();
        let nals2 = parse_annex_b_nal_types(&au2.data);
        assert!(
            !au2.is_keyframe,
            "second frame should be non-IDR P-frame: {nals2:?}"
        );
        assert!(nals2.contains(&1), "expected P-slice NAL 1 in {nals2:?}");

        // Request forced IDR recovery
        enc.force_keyframe();
        let au3 = enc.encode_bgra(&frame2, 161, 91).unwrap().unwrap();
        let nals3 = parse_annex_b_nal_types(&au3.data);
        assert!(au3.is_keyframe, "forced keyframe must emit IDR: {nals3:?}");
        assert!(nals3.contains(&7) && nals3.contains(&8) && nals3.contains(&5));
    }
}
