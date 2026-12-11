use std::fs::{self, File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Component, Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use kairo_protocol::v1::{
    FileEntry, FileEvent, FileEventKind, FileType, ListDirectoryResponse, ReadFileResponse,
    WriteFileResponse,
};
use notify::{RecommendedWatcher, Watcher};
use thiserror::Error;

#[derive(Debug, Error, PartialEq, Eq)]
pub enum FsError {
    #[error("path not found: {0}")]
    NotFound(String),

    #[error("permission denied: {0}")]
    PermissionDenied(String),

    #[error("path traversal detected: {0}")]
    PathTraversal(String),

    #[error("revision conflict: expected {expected}, actual {actual}")]
    Conflict { expected: String, actual: String },

    #[error("watcher error: {0}")]
    Watcher(String),

    #[error("io error: {0}")]
    Io(String),
}

impl From<notify::Error> for FsError {
    fn from(err: notify::Error) -> Self {
        Self::Watcher(err.to_string())
    }
}

impl From<std::io::Error> for FsError {
    fn from(err: std::io::Error) -> Self {
        match err.kind() {
            std::io::ErrorKind::NotFound => Self::NotFound(err.to_string()),
            std::io::ErrorKind::PermissionDenied => Self::PermissionDenied(err.to_string()),
            _ => Self::Io(err.to_string()),
        }
    }
}

pub struct FilesystemHandler {
    root: PathBuf,
}

impl FilesystemHandler {
    #[must_use]
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    pub fn sanitize_path(&self, requested: &str) -> Result<PathBuf, FsError> {
        let req_path = Path::new(requested);
        for comp in req_path.components() {
            if matches!(comp, Component::ParentDir) {
                return Err(FsError::PathTraversal(requested.to_string()));
            }
        }

        let clean_relative = requested.trim_start_matches(['/', '\\']);
        let full = self.root.join(clean_relative);

        if !self.root.exists() {
            fs::create_dir_all(&self.root)?;
        }
        let canonical_root = fs::canonicalize(&self.root)?;
        let mut cursor = full.clone();
        loop {
            match fs::canonicalize(&cursor) {
                Ok(real) => {
                    if real != canonical_root && !real.starts_with(&canonical_root) {
                        return Err(FsError::PathTraversal(requested.to_string()));
                    }
                    break;
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                    if let Ok(meta) = fs::symlink_metadata(&cursor)
                        && meta.file_type().is_symlink()
                    {
                        return Err(FsError::PathTraversal(requested.to_string()));
                    }
                    if !cursor.pop() {
                        return Err(FsError::PathTraversal(requested.to_string()));
                    }
                }
                Err(e) => return Err(FsError::Io(e.to_string())),
            }
        }

        Ok(full)
    }

    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn watch_resolved(
        base_root: PathBuf,
        full_path: &Path,
        recursive: bool,
    ) -> Result<
        (
            RecommendedWatcher,
            tokio::sync::mpsc::UnboundedReceiver<FileEvent>,
        ),
        FsError,
    > {
        if !full_path.exists() {
            return Err(FsError::NotFound(full_path.to_string_lossy().to_string()));
        }

        let (tx, rx) = tokio::sync::mpsc::unbounded_channel();

        let mut watcher =
            notify::recommended_watcher(move |res: Result<notify::Event, notify::Error>| {
                if let Ok(event) = res {
                    let kind = match event.kind {
                        notify::EventKind::Create(_) => FileEventKind::Created,
                        notify::EventKind::Modify(notify::event::ModifyKind::Name(_)) => {
                            FileEventKind::Renamed
                        }
                        notify::EventKind::Modify(_) => FileEventKind::Modified,
                        notify::EventKind::Remove(_) => FileEventKind::Deleted,
                        notify::EventKind::Any => FileEventKind::Modified,
                        _ => FileEventKind::Unspecified,
                    };

                    for path in event.paths {
                        let relative = path
                            .strip_prefix(&base_root)
                            .map(|p| p.to_string_lossy().to_string())
                            .unwrap_or_else(|_| path.to_string_lossy().to_string());

                        let normalized = relative.replace('\\', "/");
                        if normalized.contains(".tmp.") || normalized.contains(".tmp-") {
                            continue;
                        }

                        let _ = tx.send(FileEvent {
                            path: normalized,
                            kind: kind as i32,
                        });
                    }
                }
            })?;

        let mode = if recursive {
            notify::RecursiveMode::Recursive
        } else {
            notify::RecursiveMode::NonRecursive
        };

        watcher.watch(full_path, mode)?;

        Ok((watcher, rx))
    }

    pub fn watch_path(
        &self,
        requested: &str,
        recursive: bool,
    ) -> Result<
        (
            RecommendedWatcher,
            tokio::sync::mpsc::UnboundedReceiver<FileEvent>,
        ),
        FsError,
    > {
        let full_path = self.sanitize_path(requested)?;
        Self::watch_resolved(self.root.clone(), &full_path, recursive)
    }

    pub fn list_directory(&self, path: &str) -> Result<ListDirectoryResponse, FsError> {
        let full_path = self.sanitize_path(path)?;
        if !full_path.exists() {
            return Err(FsError::NotFound(path.to_string()));
        }

        let read_dir = fs::read_dir(&full_path)?;
        let mut entries = Vec::new();

        for entry_res in read_dir {
            let entry = entry_res?;
            let metadata = entry.metadata()?;
            let file_name = entry.file_name().to_string_lossy().to_string();

            let file_type = if metadata.is_dir() {
                FileType::Directory as i32
            } else if metadata.is_symlink() {
                FileType::Symlink as i32
            } else {
                FileType::File as i32
            };

            let mtime_secs = metadata
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map_or(0, |d| d.as_secs() as i64);

            let revision = format!("{:x}-{:x}", mtime_secs, metadata.len());

            entries.push(FileEntry {
                path: file_name,
                file_type,
                size: metadata.len(),
                modified_at: mtime_secs,
                revision,
            });
        }

        Ok(ListDirectoryResponse { entries })
    }

    pub fn read_file(
        &self,
        path: &str,
        offset: u64,
        length: u64,
    ) -> Result<ReadFileResponse, FsError> {
        let full_path = self.sanitize_path(path)?;
        if !full_path.is_file() {
            return Err(FsError::NotFound(path.to_string()));
        }

        let mut file = File::open(&full_path)?;
        let metadata = file.metadata()?;
        let total_size = metadata.len();

        let mtime_secs = metadata
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map_or(0, |d| d.as_secs() as i64);
        let revision = format!("{:x}-{:x}", mtime_secs, total_size);

        if offset >= total_size {
            return Ok(ReadFileResponse {
                content: Vec::new(),
                revision,
            });
        }

        file.seek(SeekFrom::Start(offset))?;

        let to_read = if length == 0 {
            total_size.saturating_sub(offset)
        } else {
            length.min(total_size.saturating_sub(offset))
        };

        let mut content = vec![0u8; to_read as usize];
        file.read_exact(&mut content)?;

        Ok(ReadFileResponse { content, revision })
    }

    pub fn write_file(
        &self,
        path: &str,
        content: &[u8],
        expected_revision: Option<&str>,
    ) -> Result<WriteFileResponse, FsError> {
        let full_path = self.sanitize_path(path)?;

        if let Some(parent) = full_path.parent()
            && !parent.exists()
        {
            fs::create_dir_all(parent)?;
        }

        if full_path.exists() {
            let metadata = full_path.metadata()?;
            let mtime_secs = metadata
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map_or(0, |d| d.as_secs() as i64);
            let current_rev = format!("{:x}-{:x}", mtime_secs, metadata.len());

            if let Some(expected) = expected_revision
                && !expected.is_empty()
                && expected != current_rev
            {
                return Err(FsError::Conflict {
                    expected: expected.to_string(),
                    actual: current_rev,
                });
            }
        }

        let temp_path = full_path.with_extension(format!(
            "tmp.{}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos())
        ));
        {
            let mut file = OpenOptions::new()
                .write(true)
                .create(true)
                .truncate(true)
                .open(&temp_path)?;
            file.write_all(content)?;
            file.sync_all()?;
        }

        fs::rename(&temp_path, &full_path)?;

        let metadata = full_path.metadata()?;
        let mtime_secs = metadata
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map_or(0, |d| d.as_secs() as i64);
        let revision = format!("{:x}-{:x}", mtime_secs, metadata.len());

        Ok(WriteFileResponse { revision })
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn test_list_and_read_write_roundtrip() {
        let temp = TempDir::new().unwrap();
        let fs_handler = FilesystemHandler::new(temp.path());

        let write_res = fs_handler
            .write_file("test.txt", b"hello kairo fs", None)
            .expect("write should succeed");
        assert!(!write_res.revision.is_empty());

        let list_res = fs_handler.list_directory("").expect("list should succeed");
        assert_eq!(list_res.entries.len(), 1);
        assert_eq!(list_res.entries[0].path, "test.txt");
        assert_eq!(list_res.entries[0].file_type, FileType::File as i32);

        let read_res = fs_handler
            .read_file("test.txt", 0, 0)
            .expect("read should succeed");
        assert_eq!(read_res.content, b"hello kairo fs");
        assert_eq!(read_res.revision, write_res.revision);
    }

    #[test]
    fn test_revision_conflict() {
        let temp = TempDir::new().unwrap();
        let fs_handler = FilesystemHandler::new(temp.path());

        fs_handler
            .write_file("conflict.txt", b"v1", None)
            .expect("write v1");

        let err = fs_handler
            .write_file("conflict.txt", b"v2", Some("wrong-rev"))
            .unwrap_err();

        assert!(matches!(err, FsError::Conflict { .. }));
    }

    #[test]
    fn test_path_traversal_rejected() {
        let temp = TempDir::new().unwrap();
        let fs_handler = FilesystemHandler::new(temp.path());

        let err = fs_handler.list_directory("../etc").unwrap_err();
        assert_eq!(err, FsError::PathTraversal("../etc".to_string()));
    }

    #[cfg(unix)]
    #[test]
    fn test_symlink_escape_rejected() {
        let temp = TempDir::new().unwrap();
        let outside = TempDir::new().unwrap();
        std::fs::write(outside.path().join("secret.txt"), b"topsecret").unwrap();
        std::os::unix::fs::symlink(outside.path(), temp.path().join("escape")).unwrap();

        let fs_handler = FilesystemHandler::new(temp.path());
        let err = fs_handler.read_file("escape/secret.txt", 0, 0).unwrap_err();
        assert!(matches!(err, FsError::PathTraversal(_)));
    }

    #[tokio::test]
    async fn test_watch_path_events() {
        let temp = TempDir::new().unwrap();
        let fs_handler = FilesystemHandler::new(temp.path());

        let (_watcher, mut rx) = fs_handler
            .watch_path("", false)
            .expect("watch should succeed");

        fs_handler
            .write_file("watched.txt", b"hello watch", None)
            .expect("write should succeed");

        let mut matched = false;
        for _ in 0..5 {
            if let Ok(Some(event)) =
                tokio::time::timeout(std::time::Duration::from_secs(3), rx.recv()).await
                && event.path == "watched.txt"
            {
                assert!(
                    event.kind == FileEventKind::Created as i32
                        || event.kind == FileEventKind::Modified as i32
                        || event.kind == FileEventKind::Renamed as i32
                );
                matched = true;
                break;
            }
        }
        assert!(matched, "should receive event for watched.txt");
    }
}
