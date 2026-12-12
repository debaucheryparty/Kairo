use std::path::{Path, PathBuf};

use kairo_protocol::v1::{
    GetGpuInfoResponse, GpuDevice, GpuStreamStats, StartGpuStreamRequest, StartGpuStreamResponse,
};
use thiserror::Error;
use tracing::debug;

#[derive(Debug, Error)]
pub enum GpuError {
    #[error("gpu device not found: {0}")]
    DeviceNotFound(String),

    #[error("stream session not found: {0}")]
    StreamNotFound(String),

    #[error("encoder not supported: {0}")]
    EncoderNotSupported(String),

    #[error("gpu streaming is unsupported: {0}")]
    Unsupported(String),

    #[error("failed to query gpu subsystem: {0}")]
    QueryFailed(String),
}

/// GPU inventory and (unimplemented) streaming facade.
///
/// Hardware inventory is real: it comes from `nvidia-smi`, DRM render nodes,
/// NVENC user-space libraries and `vainfo`. Streaming is intentionally not
/// implemented, so stream calls report honest `Unsupported` errors instead of
/// fabricating fps/RTT/loss numbers.
pub struct GpuManager;

impl Default for GpuManager {
    fn default() -> Self {
        Self::new()
    }
}

impl GpuManager {
    #[must_use]
    pub fn new() -> Self {
        Self
    }

    /// Whether this agent can start a real GPU encode stream. Always `false`
    /// until an encoder pipeline exists.
    #[must_use]
    pub const fn streaming_supported(&self) -> bool {
        false
    }

    pub async fn get_gpu_info(&self) -> GetGpuInfoResponse {
        let devices = Self::detect_devices().await;
        let gpu_available = !devices.is_empty();
        let default_encoder = if let Some(first) = devices.first() {
            first
                .supported_encoders
                .first()
                .cloned()
                .unwrap_or_else(|| "software_h264".to_string())
        } else {
            "software_h264".to_string()
        };

        GetGpuInfoResponse {
            gpu_available,
            devices,
            default_encoder,
        }
    }

    /// GPU encoding is not implemented. Refuse to invent a stream endpoint
    /// instead of returning synthetic stats later.
    pub async fn start_stream(
        &self,
        _req: StartGpuStreamRequest,
    ) -> Result<StartGpuStreamResponse, GpuError> {
        Err(GpuError::Unsupported(
            "GPU stream encoding is not implemented on this agent; refusing to report a synthetic stream"
                .to_string(),
        ))
    }

    /// No stream can exist, so every stop request is a no-op.
    pub async fn stop_stream(&self, _stream_id: &str) -> bool {
        false
    }

    /// Backward-compatible stats lookup for the session layer: absent because
    /// streams never start. Prefer [`GpuManager::stream_stats`] for an explicit
    /// error.
    pub async fn get_stream_stats(&self, _stream_id: &str) -> Option<GpuStreamStats> {
        None
    }

    /// Explicit, honest stats query.
    pub async fn stream_stats(&self, stream_id: &str) -> Result<GpuStreamStats, GpuError> {
        Err(GpuError::Unsupported(format!(
            "stream statistics are unavailable for `{stream_id}`: no GPU encoder pipeline is implemented"
        )))
    }

    async fn detect_devices() -> Vec<GpuDevice> {
        let mut devices = match Self::detect_nvidia().await {
            Ok(devices) => devices,
            Err(error) => {
                debug!(error = %error, "nvidia-smi unavailable");
                Vec::new()
            }
        };

        if devices.is_empty() {
            devices = match Self::detect_drm().await {
                Ok(devices) => devices,
                Err(error) => {
                    debug!(error = %error, "DRM device discovery failed");
                    Vec::new()
                }
            };
        }

        devices
    }

    async fn detect_nvidia() -> Result<Vec<GpuDevice>, GpuError> {
        let output = tokio::process::Command::new("nvidia-smi")
            .args([
                "--query-gpu=gpu_name,driver_version,memory.total,memory.used,temperature.gpu,utilization.gpu",
                "--format=csv,noheader,nounits",
            ])
            .output()
            .await
            .map_err(|error| GpuError::QueryFailed(error.to_string()))?;

        if !output.status.success() {
            return Err(GpuError::QueryFailed(
                "nvidia-smi exited with a non-zero status".to_string(),
            ));
        }

        let stdout = String::from_utf8_lossy(&output.stdout);
        Ok(Self::parse_nvidia_smi_output(&stdout))
    }

    /// Parse `nvidia-smi --format=csv,noheader,nounits` output.
    ///
    /// NVENC encoders are only advertised when the NVENC user-space library is
    /// actually present; device presence alone is not an encoder claim.
    #[must_use]
    pub fn parse_nvidia_smi_output(stdout: &str) -> Vec<GpuDevice> {
        let nvenc_available = nvenc_library_present();
        let mut devices = Vec::new();

        for (idx, line) in stdout.lines().enumerate() {
            if line.trim().is_empty() {
                continue;
            }
            let parts: Vec<&str> = line.split(',').map(str::trim).collect();
            if parts.len() < 6 {
                continue;
            }

            let name = parts[0].to_string();
            if name.is_empty() {
                continue;
            }

            let supported_encoders = if nvenc_available {
                vec![
                    "nvenc_h264".to_string(),
                    "nvenc_hevc".to_string(),
                    "nvenc_av1".to_string(),
                ]
            } else {
                Vec::new()
            };

            devices.push(GpuDevice {
                gpu_id: format!("nvidia-{idx}"),
                name,
                vendor: "NVIDIA".to_string(),
                driver_version: parts[1].to_string(),
                memory_total_bytes: parse_metric(parts[2]).saturating_mul(1024 * 1024),
                memory_used_bytes: parse_metric(parts[3]).saturating_mul(1024 * 1024),
                temperature_celsius: u32::try_from(parse_metric(parts[4])).unwrap_or(u32::MAX),
                utilization_percent: u32::try_from(parse_metric(parts[5]))
                    .unwrap_or(u32::MAX)
                    .min(100),
                supported_encoders,
            });
        }

        devices
    }

    async fn detect_drm() -> Result<Vec<GpuDevice>, GpuError> {
        let dri_path = Path::new("/dev/dri");
        if !dri_path.exists() {
            return Ok(Vec::new());
        }

        let vaapi_encoders = Self::detect_vaapi_encoders().await;
        let mut read_dir = tokio::fs::read_dir(dri_path)
            .await
            .map_err(|error| GpuError::QueryFailed(error.to_string()))?;

        let mut devices = Vec::new();
        let mut idx = 0u32;
        while let Ok(Some(entry)) = read_dir.next_entry().await {
            let file_name = entry.file_name();
            let name_str = file_name.to_string_lossy().to_string();
            if !name_str.starts_with("renderD") {
                continue;
            }

            let vendor_id = read_sysfs(&name_str, "vendor").await;
            let driver = read_driver(&name_str)
                .await
                .unwrap_or_else(|| "kernel-drm".to_string());

            devices.push(GpuDevice {
                gpu_id: format!("drm-{idx}"),
                name: format!("DRM Device {name_str}"),
                vendor: vendor_name(vendor_id.as_deref()),
                driver_version: driver,
                memory_total_bytes: 0,
                memory_used_bytes: 0,
                temperature_celsius: 0,
                utilization_percent: 0,
                supported_encoders: vaapi_encoders.clone(),
            });
            idx = idx.saturating_add(1);
        }

        Ok(devices)
    }

    async fn detect_vaapi_encoders() -> Vec<String> {
        match tokio::process::Command::new("vainfo").output().await {
            Ok(output) if output.status.success() => {
                Self::parse_vainfo_encoders(&String::from_utf8_lossy(&output.stdout))
            }
            Ok(_) => Vec::new(),
            Err(error) => {
                debug!(error = %error, "vainfo not available");
                Vec::new()
            }
        }
    }

    /// Parse `vainfo` output into encoder names, keeping only profiles that
    /// advertise a real encode entrypoint.
    #[must_use]
    pub fn parse_vainfo_encoders(stdout: &str) -> Vec<String> {
        let mut encoders: Vec<String> = Vec::new();

        for line in stdout.lines() {
            let lower = line.to_lowercase();
            if !lower.contains("vaentrypointenc") {
                continue;
            }
            let profile = lower.split_whitespace().next().unwrap_or_default();

            let encoder = if profile.contains("h264") || profile.contains("avc") {
                "vaapi_h264"
            } else if profile.contains("hevc") || profile.contains("h265") {
                "vaapi_hevc"
            } else if profile.contains("av1") {
                "vaapi_av1"
            } else if profile.contains("vp9") {
                "vaapi_vp9"
            } else {
                continue;
            };

            if !encoders.iter().any(|existing| existing == encoder) {
                encoders.push(encoder.to_string());
            }
        }

        encoders
    }
}

fn parse_metric(value: &str) -> u64 {
    let trimmed = value.trim().trim_matches(['[', ']']);
    trimmed.parse().unwrap_or(0)
}

fn nvenc_library_present() -> bool {
    [
        "/usr/lib/x86_64-linux-gnu/libnvidia-encode.so.1",
        "/usr/lib/aarch64-linux-gnu/libnvidia-encode.so.1",
        "/usr/lib64/libnvidia-encode.so.1",
        "/usr/lib/libnvidia-encode.so.1",
    ]
    .iter()
    .any(|path| Path::new(path).exists())
}

async fn read_sysfs(node: &str, attribute: &str) -> Option<String> {
    let path = PathBuf::from("/sys/class/drm")
        .join(node)
        .join("device")
        .join(attribute);
    tokio::fs::read_to_string(path)
        .await
        .ok()
        .map(|value| value.trim().to_string())
}

async fn read_driver(node: &str) -> Option<String> {
    let path = PathBuf::from("/sys/class/drm")
        .join(node)
        .join("device")
        .join("uevent");
    let uevent = tokio::fs::read_to_string(path).await.ok()?;
    uevent.lines().find_map(|line| {
        line.strip_prefix("DRIVER=")
            .map(|driver| driver.trim().to_string())
    })
}

fn vendor_name(vendor_id: Option<&str>) -> String {
    let Some(id) = vendor_id.map(|value| value.trim().to_ascii_lowercase()) else {
        return "Generic DRM/KMS".to_string();
    };
    match id.as_str() {
        "0x10de" => "NVIDIA".to_string(),
        "0x1002" => "AMD".to_string(),
        "0x8086" => "Intel".to_string(),
        "" => "Generic DRM/KMS".to_string(),
        other => other.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn test_gpu_info_fallback() {
        let manager = GpuManager::new();
        let info = manager.get_gpu_info().await;
        if !info.gpu_available {
            assert!(info.devices.is_empty());
            assert_eq!(info.default_encoder, "software_h264");
        }
    }

    #[tokio::test]
    async fn test_streams_are_honestly_unsupported() {
        let manager = GpuManager::new();
        assert!(!manager.streaming_supported());

        let req = StartGpuStreamRequest {
            gpu_id: "test-gpu-0".to_string(),
            width: 1920,
            height: 1080,
            target_fps: 60,
            codec: "h264_nvenc".to_string(),
            bitrate_kbps: 6000,
        };

        let start = manager.start_stream(req).await;
        assert!(matches!(start, Err(GpuError::Unsupported(_))));
        assert!(!manager.stop_stream("anything").await);
        assert!(manager.get_stream_stats("anything").await.is_none());
        assert!(matches!(
            manager.stream_stats("anything").await,
            Err(GpuError::Unsupported(_))
        ));
    }

    #[test]
    fn test_parse_nvidia_smi_output() {
        let fixture = "NVIDIA GeForce RTX 4090, 550.54, 24564, 1024, 45, 12\nNVIDIA RTX A2000, 550.54, 6144, [N/A], [N/A], 0\n";
        let devices = GpuManager::parse_nvidia_smi_output(fixture);
        assert_eq!(devices.len(), 2);
        assert_eq!(devices[0].gpu_id, "nvidia-0");
        assert_eq!(devices[0].name, "NVIDIA GeForce RTX 4090");
        assert_eq!(devices[0].memory_total_bytes, 24564 * 1024 * 1024);
        assert_eq!(devices[0].temperature_celsius, 45);
        assert_eq!(devices[0].utilization_percent, 12);
        assert_eq!(devices[1].memory_used_bytes, 0);
    }

    #[test]
    fn test_parse_vainfo_encoders_requires_encode_entrypoint() {
        let fixture = "\
VAProfileH264High               : VAEntrypointVLD, VAEntrypointEncSlice
VAProfileH264Main               : VAEntrypointEncSlice
VAProfileHEVCMain               : VAEntrypointVLD
VAProfileHEVCMain10             : VAEntrypointEncSlice
VAProfileAV1Profile0            : VAEntrypointEncSlice
VAProfileVP8Version0_3          : VAEntrypointVLD
";
        let encoders = GpuManager::parse_vainfo_encoders(fixture);
        assert_eq!(
            encoders,
            vec![
                "vaapi_h264".to_string(),
                "vaapi_hevc".to_string(),
                "vaapi_av1".to_string()
            ]
        );
    }
}
