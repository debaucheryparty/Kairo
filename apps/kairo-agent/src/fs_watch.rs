use std::fs;
use std::path::{Path, PathBuf};

use kairo_core::CoreError;
use kairo_protocol::v1::{FileEvent, FileEventKind};
use notify::{RecommendedWatcher, Watcher};

fn to_contained_relative(path: &Path, canonical_base: &Path) -> Option<String> {
    let mut ancestor = path;
    loop {
        match fs::canonicalize(ancestor) {
            Ok(real) => {
                let mut relative = real.strip_prefix(canonical_base).ok()?.to_path_buf();
                if ancestor != path {
                    relative.push(path.strip_prefix(ancestor).ok()?);
                }
                return Some(relative.to_string_lossy().replace('\\', "/"));
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                // A deletion or rename can remove the leaf before notify delivers the event.
                if fs::symlink_metadata(ancestor).is_ok_and(|meta| meta.file_type().is_symlink()) {
                    return None;
                }
                ancestor = ancestor.parent()?;
            }
            Err(_) => return None,
        }
    }
}

pub(crate) fn watch_resolved(
    base_root: PathBuf,
    full_path: &Path,
    recursive: bool,
) -> Result<(RecommendedWatcher, tokio::sync::mpsc::Receiver<FileEvent>), CoreError> {
    if !full_path.exists() {
        return Err(CoreError::NotFound(full_path.to_string_lossy().to_string()));
    }

    let canonical_base = fs::canonicalize(&base_root)?;
    let canonical_target = fs::canonicalize(full_path)?;
    if canonical_target != canonical_base && !canonical_target.starts_with(&canonical_base) {
        return Err(CoreError::BoundaryViolation {
            path: full_path.to_string_lossy().to_string(),
            target: "watch".to_string(),
        });
    }

    let (tx, rx) = tokio::sync::mpsc::channel(256);
    let canonical_base_cb = canonical_base;

    let mut watcher = RecommendedWatcher::new(
        move |res: Result<notify::Event, notify::Error>| {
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
                    let Some(normalized) = to_contained_relative(&path, &canonical_base_cb) else {
                        continue;
                    };

                    if normalized.contains(".tmp.") || normalized.contains(".tmp-") {
                        continue;
                    }

                    let _ = tx.try_send(FileEvent {
                        path: normalized,
                        kind: kind as i32,
                    });
                }
            }
        },
        notify::Config::default().with_follow_symlinks(false),
    )
    .map_err(|e| CoreError::InvalidArgument(format!("watcher error: {e}")))?;

    let mode = if recursive {
        notify::RecursiveMode::Recursive
    } else {
        notify::RecursiveMode::NonRecursive
    };

    watcher
        .watch(&canonical_target, mode)
        .map_err(|e| CoreError::InvalidArgument(format!("watcher error: {e}")))?;

    Ok((watcher, rx))
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[tokio::test]
    async fn test_watch_path_events() {
        let temp = TempDir::new().unwrap();
        let (_watcher, mut rx) = watch_resolved(temp.path().to_path_buf(), temp.path(), false)
            .expect("watch should succeed");

        std::fs::write(temp.path().join("watched.txt"), b"hello watch")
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

    #[cfg(unix)]
    #[test]
    fn test_watch_resolved_rejects_symlink_escape() {
        let temp = TempDir::new().unwrap();
        let outside = TempDir::new().unwrap();
        let secret_dir = outside.path().join("secret_dir");
        std::fs::create_dir_all(&secret_dir).unwrap();
        std::fs::write(secret_dir.join("secret.txt"), b"topsecret").unwrap();

        let link_path = temp.path().join("escape");
        std::os::unix::fs::symlink(&secret_dir, &link_path).unwrap();

        let err = watch_resolved(temp.path().to_path_buf(), &link_path, false).unwrap_err();
        assert!(matches!(err, CoreError::BoundaryViolation { .. }));

        // Also ensure to_contained_relative refuses paths resolving outside canonical_base.
        let canonical_base = fs::canonicalize(temp.path()).unwrap();
        assert!(to_contained_relative(&link_path.join("secret.txt"), &canonical_base).is_none());
    }
}
