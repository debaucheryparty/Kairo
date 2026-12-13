//! Integrity-checked persistent state documents.
//!
//! Format: a JSON envelope `{kind, generation, data, checksum}` where the
//! checksum covers kind, generation and the canonical JSON of data. Writes
//! replace the file atomically via a sibling temp file. A single process is
//! assumed to own a given state file; concurrent writers from several
//! processes need external coordination.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize, de::DeserializeOwned};
use sha2::{Digest, Sha256};

use crate::error::CoreError;

#[derive(Debug, Clone)]
pub struct StateDocument<T> {
    pub generation: u64,
    pub data: T,
}

#[derive(Serialize, Deserialize)]
struct Envelope {
    kind: String,
    generation: u64,
    data: serde_json::Value,
    checksum: String,
}

/// Returns lowercase hex-encoded SHA-256 digest of `bytes`.
#[must_use]
pub fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    format!("{:x}", hasher.finalize())
}

fn checksum(kind: &str, generation: u64, data: &serde_json::Value) -> Result<String, CoreError> {
    let mut hasher = Sha256::new();
    hasher.update(kind.as_bytes());
    hasher.update(generation.to_le_bytes());
    hasher.update(serde_json::to_vec(data)?);
    Ok(format!("{:x}", hasher.finalize()))
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

fn quarantine(path: &Path) {
    let base = path.to_string_lossy().to_string();
    for attempt in 0..100 {
        let target = PathBuf::from(format!("{base}.corrupt-{}-{attempt}", now_ms()));
        if fs::rename(path, &target).is_ok() {
            tracing::warn!(
                file = %path.display(),
                quarantined = %target.display(),
                "state file failed integrity check and was quarantined"
            );
            return;
        }
    }
    tracing::warn!(file = %path.display(), "could not quarantine corrupt state file");
}

pub fn load_state<T: DeserializeOwned>(
    path: &Path,
    kind: &str,
) -> Result<Option<StateDocument<T>>, CoreError> {
    load_state_inner(path, kind, true)
}

/// Read a security-sensitive document without quarantining invalid state.
pub fn load_state_strict<T: DeserializeOwned>(
    path: &Path,
    kind: &str,
) -> Result<Option<StateDocument<T>>, CoreError> {
    load_state_inner(path, kind, false)
}

fn load_state_inner<T: DeserializeOwned>(
    path: &Path,
    kind: &str,
    quarantine_corrupt: bool,
) -> Result<Option<StateDocument<T>>, CoreError> {
    let bytes = match fs::read(path) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(CoreError::Io(e)),
    };

    let envelope: Envelope = match serde_json::from_slice(&bytes) {
        Ok(e) => e,
        Err(_) if quarantine_corrupt => {
            quarantine(path);
            return Ok(None);
        }
        Err(e) => return Err(e.into()),
    };

    if envelope.kind != kind {
        return Err(CoreError::InvalidArgument(format!(
            "state file '{}' has kind '{}' but '{}' was requested",
            path.display(),
            envelope.kind,
            kind
        )));
    }

    let expected = checksum(kind, envelope.generation, &envelope.data)?;
    if expected != envelope.checksum {
        if quarantine_corrupt {
            quarantine(path);
            return Ok(None);
        }
        return Err(CoreError::InvalidArgument(format!(
            "state file '{}' failed its integrity check",
            path.display()
        )));
    }

    let data = serde_json::from_value(envelope.data).map_err(|e| {
        CoreError::InvalidArgument(format!(
            "state file '{}' data does not match the expected schema: {e}",
            path.display()
        ))
    })?;

    Ok(Some(StateDocument {
        generation: envelope.generation,
        data,
    }))
}

pub fn store_state<T: Serialize>(path: &Path, kind: &str, data: &T) -> Result<u64, CoreError> {
    let generation = load_state::<serde_json::Value>(path, kind)?;
    replace_state(path, kind, data, generation.map_or(0, |doc| doc.generation))
}

pub fn store_state_strict<T: Serialize>(
    path: &Path,
    kind: &str,
    data: &T,
) -> Result<u64, CoreError> {
    let generation = load_state_strict::<serde_json::Value>(path, kind)?;
    replace_state(path, kind, data, generation.map_or(0, |doc| doc.generation))
}

fn replace_state<T: Serialize>(
    path: &Path,
    kind: &str,
    data: &T,
    current_generation: u64,
) -> Result<u64, CoreError> {
    use std::sync::atomic::{AtomicU64, Ordering};

    static TEMP_SEQUENCE: AtomicU64 = AtomicU64::new(0);
    let generation = current_generation.saturating_add(1);
    let data_value = serde_json::to_value(data)?;
    let envelope = Envelope {
        kind: kind.to_string(),
        generation,
        checksum: checksum(kind, generation, &data_value)?,
        data: data_value,
    };

    let bytes = serde_json::to_vec_pretty(&envelope)?;
    let tmp = path.with_file_name(format!(
        ".{}.tmp-{}-{}-{}",
        path.file_name()
            .map_or_else(|| "state".to_string(), |n| n.to_string_lossy().to_string()),
        std::process::id(),
        now_ms(),
        TEMP_SEQUENCE.fetch_add(1, Ordering::Relaxed),
    ));

    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(&tmp)?;
    let write_result = file.write_all(&bytes).and_then(|()| file.sync_all());
    drop(file);
    if let Err(e) = write_result.and_then(|()| fs::rename(&tmp, path)) {
        let _ = fs::remove_file(&tmp);
        return Err(CoreError::Io(e));
    }

    #[cfg(unix)]
    {
        let parent = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        fs::File::open(parent)?.sync_all()?;
    }
    Ok(generation)
}
