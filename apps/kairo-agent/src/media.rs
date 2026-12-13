use std::collections::VecDeque;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use std::process::Stdio;
use thiserror::Error;
use tokio::io::AsyncReadExt;
use tokio::process::Command as TokioCommand;
use tokio::sync::{Mutex, RwLock, broadcast};
use tracing::{debug, warn};

use kairo_protocol::v1::{
    ListMediaPlayersResponse, MediaControlAction, MediaControlRequest, MediaControlResponse,
    MediaPlayerInfo, MediaStateChangeEvent, MediaTrack, PlaybackState,
};

const AUDIO_READ_CHUNK_BYTES: usize = 4096;
const MAX_AUDIO_CHUNK_LOG_CHARS: usize = 400;

#[derive(Debug, Error)]
pub enum MediaError {
    #[error("command execution failed: {0}")]
    Execution(String),

    #[error("player not found: {0}")]
    PlayerNotFound(String),

    #[error("io error: {0}")]
    Io(#[from] std::io::Error),

    #[error("host audio capture unavailable: {0}")]
    AudioCaptureUnavailable(String),

    #[error("invalid audio capture configuration: {0}")]
    InvalidAudioConfig(String),
}

/// Host audio capture backend that was actually found on `PATH`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AudioCaptureBackend {
    PipeWire,
    PulseAudio,
}

impl AudioCaptureBackend {
    #[must_use]
    pub fn program_name(self) -> &'static str {
        match self {
            Self::PipeWire => "pw-record",
            Self::PulseAudio => "parec",
        }
    }

    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::PipeWire => "PipeWire",
            Self::PulseAudio => "PulseAudio",
        }
    }
}

/// Result of checking whether this host can actually record audio.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudioCaptureCapability {
    pub backend: Option<AudioCaptureBackend>,
    pub program: Option<PathBuf>,
    /// Whether a matching runtime socket was visible. Informational, not a hard gate.
    pub socket_present: bool,
    /// Why capture is unavailable, when it is.
    pub reason: Option<String>,
    /// Non-fatal caveat, e.g. a recorder exists but no runtime socket was found.
    pub warning: Option<String>,
}

impl AudioCaptureCapability {
    #[must_use]
    pub fn available(&self) -> bool {
        self.backend.is_some() && self.program.is_some()
    }

    #[must_use]
    pub fn unavailable_message(&self) -> String {
        self.reason.clone().unwrap_or_else(|| {
            "no host audio capture backend (pw-record or parec) is available".to_string()
        })
    }
}

/// Detect a real host audio recorder, preferring PipeWire over PulseAudio.
#[must_use]
pub fn detect_audio_capture() -> AudioCaptureCapability {
    let path_env = std::env::var_os("PATH");
    detect_audio_capture_with_path(path_env.as_deref())
}

/// Capability detection with an explicit `PATH`, for tests and embedded use.
#[must_use]
pub fn detect_audio_capture_with_path(path_env: Option<&OsStr>) -> AudioCaptureCapability {
    for backend in [
        AudioCaptureBackend::PipeWire,
        AudioCaptureBackend::PulseAudio,
    ] {
        if let Some(program) = find_executable(backend.program_name(), path_env) {
            let socket_present = runtime_socket_present(backend);
            let warning = if socket_present {
                None
            } else {
                Some(format!(
                    "{} recorder found at {}, but no {} runtime socket was detected",
                    backend.label(),
                    program.display(),
                    backend.label()
                ))
            };
            return AudioCaptureCapability {
                backend: Some(backend),
                program: Some(program),
                socket_present,
                reason: None,
                warning,
            };
        }
    }

    AudioCaptureCapability {
        backend: None,
        program: None,
        socket_present: false,
        reason: Some(
            "host audio capture unavailable: neither `pw-record` (PipeWire) nor `parec` (PulseAudio) was found on PATH"
                .to_string(),
        ),
        warning: None,
    }
}

fn find_executable(program: &str, path_env: Option<&OsStr>) -> Option<PathBuf> {
    if program.contains(std::path::MAIN_SEPARATOR) {
        let candidate = PathBuf::from(program);
        return is_executable(&candidate).then_some(candidate);
    }

    let path_env = path_env?;
    std::env::split_paths(path_env)
        .map(|directory| directory.join(program))
        .find(|candidate| is_executable(candidate))
}

#[cfg(unix)]
fn is_executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;

    std::fs::metadata(path)
        .map(|metadata| metadata.is_file() && metadata.permissions().mode() & 0o111 != 0)
        .unwrap_or(false)
}

#[cfg(not(unix))]
fn is_executable(path: &Path) -> bool {
    path.is_file()
}

fn runtime_socket_present(backend: AudioCaptureBackend) -> bool {
    let runtime_dir = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from);
    match backend {
        AudioCaptureBackend::PipeWire => {
            std::env::var_os("PIPEWIRE_REMOTE").is_some()
                || runtime_dir
                    .map(|dir| dir.join("pipewire-0").exists())
                    .unwrap_or(false)
        }
        AudioCaptureBackend::PulseAudio => {
            std::env::var_os("PULSE_SERVER").is_some()
                || runtime_dir
                    .map(|dir| dir.join("pulse").join("native").exists())
                    .unwrap_or(false)
        }
    }
}

/// One captured block of interleaved 16-bit PCM.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudioFrame {
    pub sequence: u64,
    pub timestamp_us: u64,
    pub sample_rate_hz: u32,
    pub channels: u16,
    pub samples: Vec<i16>,
}

impl AudioFrame {
    #[must_use]
    pub fn byte_len(&self) -> usize {
        self.samples.len().saturating_mul(2)
    }

    #[must_use]
    pub fn duration_us(&self) -> u64 {
        let rate = u64::from(self.sample_rate_hz);
        let channels = u64::from(self.channels);
        if rate == 0 || channels == 0 {
            return 0;
        }
        (self.samples.len() as u64)
            .saturating_mul(1_000_000)
            .saturating_div(rate.saturating_mul(channels))
    }
}

/// Fixed-capacity FIFO of audio frames.
///
/// Pushing into a full buffer drops the oldest frame and records the loss, so
/// memory stays bounded under a slow consumer.
#[derive(Debug, Clone)]
pub struct AudioFrameRingBuffer {
    capacity_frames: usize,
    frames: VecDeque<AudioFrame>,
    dropped_frames: u64,
    next_sequence: u64,
}

impl AudioFrameRingBuffer {
    pub fn new(capacity_frames: usize) -> Result<Self, MediaError> {
        if capacity_frames == 0 {
            return Err(MediaError::InvalidAudioConfig(
                "ring buffer capacity must be at least one frame".to_string(),
            ));
        }
        Ok(Self {
            capacity_frames,
            frames: VecDeque::with_capacity(capacity_frames.min(1024)),
            dropped_frames: 0,
            next_sequence: 0,
        })
    }

    /// Push a frame, evicting the oldest frame if the buffer is full.
    ///
    /// Returns `true` when the buffer was not full (no frame was dropped).
    pub fn push_frame(&mut self, frame: AudioFrame) -> bool {
        let kept = self.frames.len() < self.capacity_frames;
        if !kept {
            self.frames.pop_front();
            self.dropped_frames = self.dropped_frames.saturating_add(1);
        }
        self.next_sequence = self.next_sequence.max(frame.sequence.saturating_add(1));
        self.frames.push_back(frame);
        kept
    }

    /// Push sample data, assigning the next sequence number and a wall-clock timestamp.
    pub fn push_samples(&mut self, samples: Vec<i16>, sample_rate_hz: u32, channels: u16) {
        let sequence = self.next_sequence;
        let frame = AudioFrame {
            sequence,
            timestamp_us: now_micros(),
            sample_rate_hz,
            channels,
            samples,
        };
        self.push_frame(frame);
    }

    pub fn pop(&mut self) -> Option<AudioFrame> {
        self.frames.pop_front()
    }

    pub fn drain(&mut self) -> Vec<AudioFrame> {
        self.frames.drain(..).collect()
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.frames.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.frames.is_empty()
    }

    #[must_use]
    pub fn capacity(&self) -> usize {
        self.capacity_frames
    }

    #[must_use]
    pub fn dropped_frames(&self) -> u64 {
        self.dropped_frames
    }
}

/// Incremental little-endian `i16` framer that feeds a bounded ring buffer.
#[derive(Debug, Clone)]
pub struct PcmFramer {
    sample_rate_hz: u32,
    channels: u16,
    frame_samples: usize,
    pending: Vec<u8>,
    frames_emitted: u64,
}

impl PcmFramer {
    pub fn new(
        sample_rate_hz: u32,
        channels: u16,
        frame_samples: usize,
    ) -> Result<Self, MediaError> {
        if sample_rate_hz == 0 || channels == 0 || frame_samples == 0 {
            return Err(MediaError::InvalidAudioConfig(
                "sample rate, channel count and frame size must all be non-zero".to_string(),
            ));
        }
        let per_second = usize::try_from(sample_rate_hz)
            .unwrap_or(usize::MAX)
            .saturating_mul(usize::from(channels));
        if frame_samples > per_second.saturating_mul(60) {
            return Err(MediaError::InvalidAudioConfig(
                "frame size exceeds sixty seconds of audio".to_string(),
            ));
        }
        Ok(Self {
            sample_rate_hz,
            channels,
            frame_samples,
            pending: Vec::new(),
            frames_emitted: 0,
        })
    }

    /// Feed PCM bytes; returns how many complete frames were emitted.
    pub fn push_bytes(&mut self, buffer: &mut AudioFrameRingBuffer, bytes: &[u8]) -> usize {
        self.pending.extend_from_slice(bytes);
        let frame_bytes = self.frame_bytes();
        let mut emitted = 0usize;

        while self.pending.len() >= frame_bytes {
            let remainder = self.pending.split_off(frame_bytes);
            let chunk = std::mem::replace(&mut self.pending, remainder);
            let samples: Vec<i16> = chunk
                .as_chunks::<2>()
                .0
                .iter()
                .map(|pair| i16::from_le_bytes(*pair))
                .collect();
            buffer.push_samples(samples, self.sample_rate_hz, self.channels);
            emitted = emitted.saturating_add(1);
        }

        self.frames_emitted = self.frames_emitted.saturating_add(emitted as u64);
        emitted
    }

    #[must_use]
    pub fn frame_bytes(&self) -> usize {
        self.frame_samples.saturating_mul(2).max(2)
    }

    #[must_use]
    pub fn frames_emitted(&self) -> u64 {
        self.frames_emitted
    }

    #[must_use]
    pub fn pending_bytes(&self) -> usize {
        self.pending.len()
    }
}

/// Parameters for a real host audio capture stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AudioCaptureConfig {
    pub sample_rate_hz: u32,
    pub channels: u16,
    /// Total interleaved `i16` samples per emitted frame.
    pub frame_samples: usize,
    /// Bound on buffered frames before the oldest frames are dropped.
    pub buffer_frames: usize,
}

impl Default for AudioCaptureConfig {
    fn default() -> Self {
        Self {
            sample_rate_hz: 48_000,
            channels: 2,
            frame_samples: 960,
            buffer_frames: 32,
        }
    }
}

impl AudioCaptureConfig {
    pub fn validate(&self) -> Result<(), MediaError> {
        if !(8_000..=192_000).contains(&self.sample_rate_hz) {
            return Err(MediaError::InvalidAudioConfig(format!(
                "sample rate {} Hz is outside 8000..=192000 Hz",
                self.sample_rate_hz
            )));
        }
        if !(1..=8).contains(&self.channels) {
            return Err(MediaError::InvalidAudioConfig(format!(
                "channel count {} is outside 1..=8",
                self.channels
            )));
        }
        let samples_per_second = usize::try_from(self.sample_rate_hz)
            .unwrap_or(usize::MAX)
            .saturating_mul(usize::from(self.channels));
        if self.frame_samples == 0 || self.frame_samples > samples_per_second {
            return Err(MediaError::InvalidAudioConfig(format!(
                "frame size {} is outside 1..={samples_per_second} samples",
                self.frame_samples
            )));
        }
        if !(1..=4096).contains(&self.buffer_frames) {
            return Err(MediaError::InvalidAudioConfig(format!(
                "buffer size {} frames is outside 1..=4096",
                self.buffer_frames
            )));
        }
        Ok(())
    }

    #[must_use]
    pub fn frame_bytes(&self) -> usize {
        self.frame_samples.saturating_mul(2)
    }

    /// Build the recorder argv for a backend. Pure, so it is testable.
    #[must_use]
    pub fn capture_args(&self, backend: AudioCaptureBackend) -> Vec<String> {
        let rate = self.sample_rate_hz.to_string();
        let channels = self.channels.to_string();
        match backend {
            AudioCaptureBackend::PipeWire => vec![
                "--rate".to_string(),
                rate,
                "--channels".to_string(),
                channels,
                "--format".to_string(),
                "s16".to_string(),
                "-".to_string(),
            ],
            AudioCaptureBackend::PulseAudio => vec![
                "--format=s16le".to_string(),
                format!("--rate={rate}"),
                format!("--channels={channels}"),
                "--raw".to_string(),
            ],
        }
    }
}

/// Summary returned when a capture stream is stopped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AudioCaptureStop {
    pub frames_emitted: u64,
    pub buffered_frames: usize,
    pub dropped_frames: u64,
}

/// A running host audio capture process plus its bounded frame buffer.
pub struct AudioCaptureHandle {
    backend: AudioCaptureBackend,
    program: PathBuf,
    buffer: Arc<Mutex<AudioFrameRingBuffer>>,
    child: Option<tokio::process::Child>,
    reader: Option<tokio::task::JoinHandle<u64>>,
}

impl AudioCaptureHandle {
    #[must_use]
    pub fn backend(&self) -> AudioCaptureBackend {
        self.backend
    }

    #[must_use]
    pub fn program(&self) -> &Path {
        &self.program
    }

    /// Shared, bounded frame buffer. Lock it to drain frames.
    #[must_use]
    pub fn buffer(&self) -> Arc<Mutex<AudioFrameRingBuffer>> {
        Arc::clone(&self.buffer)
    }

    /// Drain all frames currently buffered.
    pub async fn drain(&self) -> Vec<AudioFrame> {
        self.buffer.lock().await.drain()
    }

    /// Stop the recorder and report what was captured.
    pub async fn stop(mut self) -> AudioCaptureStop {
        if let Some(mut child) = self.child.take() {
            if let Err(error) = child.kill().await {
                debug!(error = %error, "failed to kill audio capture process");
            }
            let _ = child.wait().await;
        }

        let frames_emitted = match self.reader.take() {
            Some(mut reader) => {
                // Killing the process closes stdout, so the reader should finish
                // promptly; bound the wait so `stop` can never hang.
                match tokio::time::timeout(std::time::Duration::from_secs(1), &mut reader).await {
                    Ok(Ok(frames)) => frames,
                    _ => {
                        reader.abort();
                        0
                    }
                }
            }
            None => 0,
        };

        let buffer = self.buffer.lock().await;
        AudioCaptureStop {
            frames_emitted,
            buffered_frames: buffer.len(),
            dropped_frames: buffer.dropped_frames(),
        }
    }
}

#[derive(Clone)]
pub struct MediaManager {
    cached_player: Arc<RwLock<Option<MediaPlayerInfo>>>,
    events_tx: broadcast::Sender<MediaStateChangeEvent>,
}

impl Default for MediaManager {
    fn default() -> Self {
        Self::new()
    }
}

impl MediaManager {
    #[must_use]
    pub fn new() -> Self {
        let (events_tx, _) = broadcast::channel(32);
        Self {
            cached_player: Arc::new(RwLock::new(None)),
            events_tx,
        }
    }

    pub fn subscribe(&self) -> broadcast::Receiver<MediaStateChangeEvent> {
        self.events_tx.subscribe()
    }

    /// Check for a real host audio recorder (`pw-record` / `parec`).
    #[must_use]
    pub fn audio_capture_capability(&self) -> AudioCaptureCapability {
        detect_audio_capture()
    }

    /// Start capturing from the host using whichever recorder is installed.
    ///
    /// Returns [`MediaError::AudioCaptureUnavailable`] with an explicit message
    /// when neither `pw-record` nor `parec` exists instead of pretending to record.
    pub async fn start_audio_capture(
        &self,
        config: AudioCaptureConfig,
    ) -> Result<AudioCaptureHandle, MediaError> {
        let capability = detect_audio_capture();
        self.start_audio_capture_with(capability, config).await
    }

    /// Start capture with a caller-supplied capability (used by tests).
    pub async fn start_audio_capture_with(
        &self,
        capability: AudioCaptureCapability,
        config: AudioCaptureConfig,
    ) -> Result<AudioCaptureHandle, MediaError> {
        config.validate()?;

        let Some(program) = capability.program.clone() else {
            return Err(MediaError::AudioCaptureUnavailable(
                capability.unavailable_message(),
            ));
        };
        let Some(backend) = capability.backend else {
            return Err(MediaError::AudioCaptureUnavailable(
                capability.unavailable_message(),
            ));
        };

        let args = config.capture_args(backend);
        let mut command = TokioCommand::new(&program);
        command
            .args(&args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);

        let mut child = command.spawn().map_err(|error| {
            MediaError::AudioCaptureUnavailable(format!(
                "failed to launch {} ({}): {error}",
                backend.label(),
                program.display()
            ))
        })?;

        let Some(stdout) = child.stdout.take() else {
            return Err(MediaError::AudioCaptureUnavailable(format!(
                "{} did not expose stdout for raw PCM",
                program.display()
            )));
        };

        let buffer = Arc::new(Mutex::new(AudioFrameRingBuffer::new(config.buffer_frames)?));
        let mut framer =
            PcmFramer::new(config.sample_rate_hz, config.channels, config.frame_samples)?;
        let reader_buffer = Arc::clone(&buffer);

        let reader = tokio::spawn(async move {
            let mut stdout = stdout;
            let mut chunk = [0u8; AUDIO_READ_CHUNK_BYTES];
            let mut total_frames = 0u64;
            loop {
                match stdout.read(&mut chunk).await {
                    Ok(0) => break,
                    Ok(read) => {
                        let mut guard = reader_buffer.lock().await;
                        let emitted = framer.push_bytes(&mut guard, &chunk[..read]);
                        total_frames = total_frames.saturating_add(emitted as u64);
                    }
                    Err(error) => {
                        debug!(error = %error, "host audio capture read failed");
                        break;
                    }
                }
            }
            total_frames
        });

        if let Some(mut stderr) = child.stderr.take() {
            tokio::spawn(async move {
                let mut chunk = [0u8; AUDIO_READ_CHUNK_BYTES];
                let mut collected = Vec::new();
                while let Ok(read) = stderr.read(&mut chunk).await {
                    if read == 0 {
                        break;
                    }
                    if collected.len() < MAX_AUDIO_CHUNK_LOG_CHARS {
                        collected.extend_from_slice(&chunk[..read]);
                    }
                }
                if !collected.is_empty() {
                    warn!(
                        stderr = %String::from_utf8_lossy(&collected).trim(),
                        "host audio capture reported output on stderr"
                    );
                }
            });
        }

        Ok(AudioCaptureHandle {
            backend,
            program,
            buffer,
            child: Some(child),
            reader: Some(reader),
        })
    }

    pub async fn get_players(&self) -> ListMediaPlayersResponse {
        let players = self.discover_players();
        let active_id = players
            .first()
            .map(|p| p.player_id.clone())
            .unwrap_or_default();

        {
            let mut lock = self.cached_player.write().await;
            *lock = players.first().cloned();
        }

        ListMediaPlayersResponse {
            players,
            active_player_id: active_id,
        }
    }

    pub async fn control(
        &self,
        req: MediaControlRequest,
    ) -> Result<MediaControlResponse, MediaError> {
        let player_arg = if req.player_id.trim().is_empty() {
            None
        } else {
            Some(req.player_id.as_str())
        };

        let action =
            MediaControlAction::try_from(req.action).unwrap_or(MediaControlAction::Unspecified);

        let success = match action {
            MediaControlAction::Play => self.run_player_cmd(player_arg, &["play"]),
            MediaControlAction::Pause => self.run_player_cmd(player_arg, &["pause"]),
            MediaControlAction::PlayPause => self.run_player_cmd(player_arg, &["play-pause"]),
            MediaControlAction::Next => self.run_player_cmd(player_arg, &["next"]),
            MediaControlAction::Previous => self.run_player_cmd(player_arg, &["previous"]),
            MediaControlAction::Stop => self.run_player_cmd(player_arg, &["stop"]),
            MediaControlAction::Seek => {
                let seconds = req.seek_offset_us as f64 / 1_000_000.0;
                let arg = if seconds >= 0.0 {
                    format!("+{seconds:.2}")
                } else {
                    format!("{seconds:.2}")
                };
                self.run_player_cmd(player_arg, &["position", &arg])
            }
            MediaControlAction::SetVolume => {
                let vol = req.volume.clamp(0.0, 1.0);
                let arg = format!("{vol:.2}");
                self.run_player_cmd(player_arg, &["volume", &arg])
            }
            MediaControlAction::Unspecified => false,
        };

        let players = self.discover_players();
        let current = players
            .iter()
            .find(|p| player_arg.map(|id| p.player_id == id).unwrap_or(true))
            .cloned()
            .or_else(|| players.first().cloned());

        if let Some(ref p) = current {
            let mut lock = self.cached_player.write().await;
            *lock = Some(p.clone());
            let _ = self.events_tx.send(MediaStateChangeEvent {
                player: Some(p.clone()),
                is_active: true,
            });
        }

        Ok(MediaControlResponse {
            success,
            message: if success {
                String::new()
            } else {
                "Media command execution failed or playerctl not found".to_string()
            },
            player: current,
        })
    }

    fn run_player_cmd(&self, player_id: Option<&str>, args: &[&str]) -> bool {
        let mut cmd = Command::new("playerctl");
        if let Some(id) = player_id {
            cmd.arg("-p").arg(id);
        }
        for arg in args {
            cmd.arg(arg);
        }

        match cmd.output() {
            Ok(output) => output.status.success(),
            Err(e) => {
                debug!(error = %e, "playerctl command execution failed");
                false
            }
        }
    }

    fn discover_players(&self) -> Vec<MediaPlayerInfo> {
        let mut cmd = Command::new("playerctl");
        cmd.arg("-a")
            .arg("metadata")
            .arg("--format")
            .arg("{{playerName}}~;~{{status}}~;~{{title}}~;~{{artist}}~;~{{album}}~;~{{mpris:artUrl}}~;~{{position}}~;~{{mpris:length}}");

        let output = match cmd.output() {
            Ok(out) => out,
            Err(e) => {
                debug!(error = %e, "playerctl not available on host");
                return Vec::new();
            }
        };

        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            debug!(stderr = %stderr, "playerctl metadata returned non-zero code");
            return Vec::new();
        }

        let stdout = String::from_utf8_lossy(&output.stdout);
        let mut players = Vec::new();

        for line in stdout.lines() {
            let line = line.trim();
            if line.is_empty() {
                continue;
            }

            let parts: Vec<&str> = line.split("~;~").collect();
            if parts.len() < 8 {
                continue;
            }

            let name = parts[0].trim().to_string();
            let status_str = parts[1].trim().to_lowercase();
            let title = parts[2].trim().to_string();
            let artist = parts[3].trim().to_string();
            let album = parts[4].trim().to_string();
            let art_url = parts[5].trim().to_string();
            let position_us = parts[6].trim().parse::<i64>().unwrap_or(0);
            let duration_us = parts[7].trim().parse::<i64>().unwrap_or(0);

            let playback_state = match status_str.as_str() {
                "playing" => PlaybackState::Playing,
                "paused" => PlaybackState::Paused,
                "stopped" => PlaybackState::Stopped,
                _ => PlaybackState::Unknown,
            };

            players.push(MediaPlayerInfo {
                player_id: name.clone(),
                name,
                playback_state: playback_state as i32,
                track: Some(MediaTrack {
                    title,
                    artist,
                    album,
                    art_url,
                    position_us,
                    duration_us,
                }),
                volume: 1.0,
                can_control: true,
                can_go_next: true,
                can_go_previous: true,
                can_play: true,
                can_pause: true,
                can_seek: duration_us > 0,
            });
        }

        players
    }
}

fn now_micros() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| u64::try_from(duration.as_micros()).unwrap_or(u64::MAX))
        .unwrap_or(0)
}
