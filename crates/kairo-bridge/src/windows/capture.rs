//! Single-frame Windows Graphics Capture, DXGI Desktop Duplication and GDI.

use super::{WindowsDesktop, failure_message};
use crate::{BridgeError, DisplayCaptureOps, DisplayFrame};
use std::{fs::File, io::Read, path::Path, time::Duration};

const MAX_FRAME_BYTES: usize = 128 * 1024 * 1024;
const GPU_SOURCES: [&str; 2] = [
    "gfxcapture=monitor_idx=0,hwdownload,format=bgra",
    "ddagrab=output_idx=0,hwdownload,format=bgra",
];

const GDI_CAPTURE: &str = r#"
Add-Type -AssemblyName System.Drawing
$bounds = [Windows.Forms.Screen]::PrimaryScreen.Bounds
if ($bounds.Width -le 0 -or $bounds.Height -le 0) { exit 42 }
$bitmap = [Drawing.Bitmap]::new($bounds.Width, $bounds.Height, [Drawing.Imaging.PixelFormat]::Format24bppRgb)
try {
    $graphics = [Drawing.Graphics]::FromImage($bitmap)
    try {
        $graphics.CopyFromScreen($bounds.Location, [Drawing.Point]::Empty, $bounds.Size)
    } finally { $graphics.Dispose() }
    $bitmap.Save($env:KAIRO_FRAME_PATH, [Drawing.Imaging.ImageFormat]::Bmp)
} finally { $bitmap.Dispose() }
"#;

/// Decode the uncompressed 24-bit BITMAPINFOHEADER emitted by both tools.
/// The size limit applies before pixel allocation, including on 32-bit hosts.
pub fn parse_capture_frame(bmp: &[u8]) -> Result<DisplayFrame, BridgeError> {
    let invalid = || BridgeError::ExecutionFailed("invalid or oversized 24-bit desktop BMP".into());
    let header: &[u8; 54] = bmp
        .get(..54)
        .and_then(|h| h.try_into().ok())
        .ok_or_else(invalid)?;
    let word = |i| u32::from_le_bytes([header[i], header[i + 1], header[i + 2], header[i + 3]]);
    if bmp.len() > MAX_FRAME_BYTES
        || &header[..2] != b"BM"
        || word(2) as usize != bmp.len()
        || word(10) != 54
        || word(14) != 40
        || header[26..30] != [1, 0, 24, 0]
        || word(30) != 0
    {
        return Err(invalid());
    }
    let width = word(18);
    let signed_height = word(22) as i32;
    let height = signed_height.unsigned_abs();
    if width == 0 || width > i32::MAX as u32 || height == 0 {
        return Err(invalid());
    }
    let row_bytes = (width as usize).checked_mul(3).ok_or_else(invalid)?;
    let stride = row_bytes.checked_add(3).ok_or_else(invalid)? & !3;
    let data = &bmp[54..];
    if stride.checked_mul(height as usize) != Some(data.len())
        || (word(34) != 0 && word(34) as usize != data.len())
    {
        return Err(invalid());
    }
    let mut rgb = Vec::with_capacity(row_bytes * height as usize);
    for y in 0..height as usize {
        let row = if signed_height > 0 {
            height as usize - 1 - y
        } else {
            y
        };
        for &[b, g, r] in data[row * stride..row * stride + row_bytes]
            .as_chunks::<3>()
            .0
        {
            rgb.extend_from_slice(&[r, g, b]);
        }
    }
    Ok(DisplayFrame { width, height, rgb })
}

fn read_frame(path: &Path) -> Result<DisplayFrame, BridgeError> {
    let mut bmp = Vec::new();
    File::open(path)?
        .take(MAX_FRAME_BYTES as u64 + 1)
        .read_to_end(&mut bmp)?;
    parse_capture_frame(&bmp)
}

fn path_arg(path: &Path) -> Result<&str, BridgeError> {
    path.to_str()
        .ok_or_else(|| BridgeError::ExecutionFailed("temporary frame path is not Unicode".into()))
}

impl DisplayCaptureOps for WindowsDesktop {
    fn capture_frame(&self) -> Result<DisplayFrame, BridgeError> {
        self.check_session()?;
        // The command runner collects stdout after child exit. Use a unique,
        // scoped file so frames larger than the OS pipe capacity can complete.
        let directory = tempfile::tempdir()?;
        for (index, source) in GPU_SOURCES.iter().enumerate() {
            let path = directory.path().join(format!("gpu-{index}.bmp"));
            let output_path = path_arg(&path)?;
            let result = self.runner()?.run(
                "ffmpeg.exe",
                &[
                    "-nostdin",
                    "-hide_banner",
                    "-loglevel",
                    "error",
                    "-y",
                    "-filter_complex",
                    source,
                    "-frames:v",
                    "1",
                    "-pix_fmt",
                    "bgr24",
                    "-c:v",
                    "bmp",
                    "-f",
                    "image2",
                    "-update",
                    "1",
                    output_path,
                ],
                Duration::from_secs(5),
                &[],
            );
            match result {
                Ok(out) if out.status.success() && path.try_exists()? => return read_frame(&path),
                Ok(out) if out.status.success() => {
                    tracing::debug!(source, "no frame before end of capture")
                }
                Err(BridgeError::BackendNotFound(_)) => break,
                Err(e) => tracing::debug!(source, error = %e, "GPU capture failed"),
                Ok(out) => {
                    tracing::debug!(source, error = %failure_message("ffmpeg", &out), "GPU capture failed")
                }
            }
        }
        let path = directory.path().join("gdi.bmp");
        self.run(GDI_CAPTURE, &[("KAIRO_FRAME_PATH", path_arg(&path)?)])?;
        read_frame(&path)
    }
}
