use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::audit::{AuditLog, AuditSeverity};
use crate::auth::{AuthContext, OperationLevel, PermissionManager};
use crate::error::CoreError;
use crate::system::SystemBoundaries;
use crate::target::ExecutionTarget;
use serde::{Deserialize, Serialize};
use tracing::warn;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FsScope {
    /// Confined to the agent `data_dir` (legacy default for relative/session paths).
    Session,
    /// Confined to `managed_root` (`<data_dir>/managed`).
    Managed,
    /// Real host filesystem root (`/` or `%SystemDrive%`).
    Host,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntryKind {
    File,
    Directory,
    Symlink,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FileMetadata {
    pub path: String,
    pub is_dir: bool,
    pub size: u64,
    pub readonly: bool,
    pub modified_ms: u64,
}

#[derive(Debug, Clone)]
pub struct ScopedFileEntry {
    pub name: String,
    pub kind: EntryKind,
    pub size: u64,
    pub modified_secs: i64,
    pub revision: String,
}

fn boundary_violation(path: &Path, target: &str) -> CoreError {
    CoreError::BoundaryViolation {
        path: path.to_string_lossy().to_string(),
        target: target.to_string(),
    }
}

pub(crate) fn managed_relative(relative_or_abs: &Path) -> Result<PathBuf, CoreError> {
    let text = relative_or_abs.to_string_lossy();
    let trimmed = text.trim_start_matches(['/', '\\']);

    let mut normalized = PathBuf::new();
    for component in Path::new(trimmed).components() {
        match component {
            Component::Normal(c) => normalized.push(c),
            Component::CurDir => {}
            Component::ParentDir => {
                if !normalized.pop() {
                    return Err(boundary_violation(relative_or_abs, "managed"));
                }
            }
            _ => return Err(boundary_violation(relative_or_abs, "managed")),
        }
    }
    Ok(normalized)
}

#[must_use]
pub fn format_revision(metadata: &fs::Metadata) -> String {
    let mtime_secs = metadata
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_secs() as i64);
    format!("{:x}-{:x}", mtime_secs, metadata.len())
}

pub struct FilesystemApi {
    boundaries: SystemBoundaries,
    permissions: PermissionManager,
    audit: Arc<AuditLog>,
}

impl FilesystemApi {
    #[must_use]
    pub fn new(
        boundaries: SystemBoundaries,
        permissions: PermissionManager,
        audit: Arc<AuditLog>,
    ) -> Self {
        if let Err(e) = fs::create_dir_all(&boundaries.managed_root) {
            warn!(
                root = %boundaries.managed_root.display(),
                error = %e,
                "managed root unavailable; managed filesystem operations will fail"
            );
        }

        Self {
            boundaries,
            permissions,
            audit,
        }
    }

    pub fn resolve_path(
        &self,
        relative_or_abs: &Path,
        target: ExecutionTarget,
    ) -> Result<PathBuf, CoreError> {
        match target {
            ExecutionTarget::Host => {
                if relative_or_abs.is_absolute() {
                    Ok(relative_or_abs.to_path_buf())
                } else {
                    Ok(self.boundaries.host_root.join(relative_or_abs))
                }
            }
            ExecutionTarget::Managed => {
                let relative = managed_relative(relative_or_abs)?;
                Ok(self.boundaries.managed_root.join(relative))
            }
        }
    }

    fn session_root(&self) -> &Path {
        if self.boundaries.data_dir.as_os_str().is_empty() {
            &self.boundaries.host_root
        } else {
            &self.boundaries.data_dir
        }
    }

    pub fn resolve_scoped(&self, scope: FsScope, requested: &Path) -> Result<PathBuf, CoreError> {
        match scope {
            FsScope::Session => {
                let root = self.session_root();
                if let Err(e) = fs::create_dir_all(root) {
                    return Err(CoreError::Io(e));
                }
                let relative = managed_relative(requested)
                    .map_err(|_| boundary_violation(requested, "session"))?;
                let candidate = root.join(relative);
                self.verify_contained_in(root, &candidate, "session")?;
                Ok(candidate)
            }
            FsScope::Managed => {
                let resolved = self.resolve_path(requested, ExecutionTarget::Managed)?;
                self.verify_contained_in(&self.boundaries.managed_root, &resolved, "managed")?;
                Ok(resolved)
            }
            FsScope::Host => {
                let resolved = self.resolve_path(requested, ExecutionTarget::Host)?;
                for component in requested.components() {
                    if matches!(component, Component::ParentDir) {
                        return Err(boundary_violation(requested, "host"));
                    }
                }
                Ok(resolved)
            }
        }
    }

    // Lexical normalization alone cannot stop symlink escapes, so confined
    // operations confirm that the real (canonicalized) path stays inside `root`.
    // When the target does not exist yet, the deepest existing ancestor is
    // checked and dangling symlinks among missing components are rejected.
    fn verify_contained_in(
        &self,
        root_dir: &Path,
        path: &Path,
        target_label: &str,
    ) -> Result<(), CoreError> {
        let root = fs::canonicalize(root_dir)?;
        let mut existing = path.to_path_buf();

        loop {
            match fs::canonicalize(&existing) {
                Ok(real) => {
                    if real != root && !real.starts_with(&root) {
                        return Err(boundary_violation(path, target_label));
                    }
                    return Ok(());
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                    if let Ok(meta) = fs::symlink_metadata(&existing)
                        && meta.file_type().is_symlink()
                    {
                        return Err(boundary_violation(path, target_label));
                    }
                    if !existing.pop() {
                        return Err(boundary_violation(path, target_label));
                    }
                }
                Err(e) => return Err(CoreError::Io(e)),
            }
        }
    }

    fn verify_contained(&self, path: &Path) -> Result<(), CoreError> {
        self.verify_contained_in(&self.boundaries.managed_root, path, "managed")
    }

    fn require_target_level(
        &self,
        target: ExecutionTarget,
        auth: &AuthContext,
    ) -> Result<(), CoreError> {
        let req_level = match target {
            ExecutionTarget::Host => OperationLevel::Privileged,
            ExecutionTarget::Managed => OperationLevel::Modify,
        };
        self.permissions.require_level(auth, req_level)
    }

    fn require_scope_write_level(
        &self,
        scope: FsScope,
        auth: &AuthContext,
    ) -> Result<(), CoreError> {
        let target = match scope {
            FsScope::Host => ExecutionTarget::Host,
            FsScope::Managed | FsScope::Session => ExecutionTarget::Managed,
        };
        self.require_target_level(target, auth)
    }

    pub fn list_dir(
        &self,
        path: &Path,
        target: ExecutionTarget,
        auth: &AuthContext,
    ) -> Result<Vec<FileMetadata>, CoreError> {
        self.permissions.require_level(auth, OperationLevel::Read)?;
        let resolved = self.resolve_path(path, target)?;
        if target == ExecutionTarget::Managed {
            self.verify_contained(&resolved)?;
        }

        let entries = fs::read_dir(&resolved).map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                CoreError::NotFound(resolved.to_string_lossy().to_string())
            } else {
                CoreError::Io(e)
            }
        })?;

        let mut out = Vec::new();
        for entry in entries.flatten() {
            let metadata = entry.metadata().ok();
            let is_dir = metadata.as_ref().is_some_and(|m| m.is_dir());
            let size = metadata.as_ref().map_or(0, |m| m.len());
            let readonly = metadata
                .as_ref()
                .is_some_and(|m| m.permissions().readonly());
            let modified_ms = metadata
                .and_then(|m| m.modified().ok())
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map(|d| d.as_millis() as u64)
                .unwrap_or(0);

            out.push(FileMetadata {
                path: entry.path().to_string_lossy().to_string(),
                is_dir,
                size,
                readonly,
                modified_ms,
            });
        }

        Ok(out)
    }

    pub fn list_scoped(
        &self,
        scope: FsScope,
        path: &Path,
        auth: &AuthContext,
    ) -> Result<Vec<ScopedFileEntry>, CoreError> {
        self.permissions.require_level(auth, OperationLevel::Read)?;
        let resolved = self.resolve_scoped(scope, path)?;
        if !resolved.exists() {
            return Err(CoreError::NotFound(path.to_string_lossy().to_string()));
        }

        let entries = fs::read_dir(&resolved)?;
        let mut out = Vec::new();
        for entry_res in entries {
            let entry = entry_res?;
            let meta = entry.metadata()?;
            let sym_meta = fs::symlink_metadata(entry.path()).ok();
            let kind = if sym_meta
                .as_ref()
                .is_some_and(|m| m.file_type().is_symlink())
            {
                EntryKind::Symlink
            } else if meta.is_dir() {
                EntryKind::Directory
            } else {
                EntryKind::File
            };
            let modified_secs = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map_or(0, |d| d.as_secs() as i64);

            out.push(ScopedFileEntry {
                name: entry.file_name().to_string_lossy().to_string(),
                kind,
                size: meta.len(),
                modified_secs,
                revision: format_revision(&meta),
            });
        }
        Ok(out)
    }

    pub fn read_file(
        &self,
        path: &Path,
        target: ExecutionTarget,
        auth: &AuthContext,
    ) -> Result<Vec<u8>, CoreError> {
        self.permissions.require_level(auth, OperationLevel::Read)?;
        let resolved = self.resolve_path(path, target)?;
        if target == ExecutionTarget::Managed {
            self.verify_contained(&resolved)?;
        }
        fs::read(&resolved).map_err(CoreError::Io)
    }

    pub fn read_scoped_range(
        &self,
        scope: FsScope,
        path: &Path,
        offset: u64,
        length: u64,
        auth: &AuthContext,
    ) -> Result<(Vec<u8>, String), CoreError> {
        self.permissions.require_level(auth, OperationLevel::Read)?;
        let resolved = self.resolve_scoped(scope, path)?;
        if !resolved.is_file() {
            return Err(CoreError::NotFound(path.to_string_lossy().to_string()));
        }

        let mut file = File::open(&resolved)?;
        let metadata = file.metadata()?;
        let total_size = metadata.len();
        let revision = format_revision(&metadata);

        if offset >= total_size {
            return Ok((Vec::new(), revision));
        }

        file.seek(SeekFrom::Start(offset))?;
        let to_read = if length == 0 {
            total_size.saturating_sub(offset)
        } else {
            length.min(total_size.saturating_sub(offset))
        };

        let mut content = vec![0u8; to_read as usize];
        file.read_exact(&mut content)?;
        Ok((content, revision))
    }

    pub fn write_file(
        &self,
        path: &Path,
        content: &[u8],
        target: ExecutionTarget,
        auth: &AuthContext,
    ) -> Result<(), CoreError> {
        self.require_target_level(target, auth)?;

        let resolved = self.resolve_path(path, target)?;
        if target == ExecutionTarget::Managed {
            self.verify_contained(&resolved)?;
        }
        self.write_atomic(&resolved, content, target, auth)
            .map(|_| ())
    }

    pub fn write_scoped_checked(
        &self,
        scope: FsScope,
        path: &Path,
        content: &[u8],
        expected_revision: Option<&str>,
        auth: &AuthContext,
    ) -> Result<String, CoreError> {
        self.require_scope_write_level(scope, auth)?;
        let resolved = self.resolve_scoped(scope, path)?;

        if resolved.exists() {
            let meta = fs::metadata(&resolved)?;
            let current_rev = format_revision(&meta);
            if let Some(expected) = expected_revision
                && !expected.is_empty()
                && expected != current_rev
            {
                return Err(CoreError::Conflict {
                    expected: expected.to_string(),
                    actual: current_rev,
                });
            }
        }

        let audit_target = match scope {
            FsScope::Host => ExecutionTarget::Host,
            FsScope::Managed | FsScope::Session => ExecutionTarget::Managed,
        };
        self.write_atomic(&resolved, content, audit_target, auth)
    }

    pub fn delete_scoped(
        &self,
        scope: FsScope,
        path: &Path,
        auth: &AuthContext,
    ) -> Result<(), CoreError> {
        self.require_scope_write_level(scope, auth)?;
        let resolved = self.resolve_scoped(scope, path)?;
        if !resolved.exists() {
            return Err(CoreError::NotFound(path.to_string_lossy().to_string()));
        }
        let audit_target = match scope {
            FsScope::Host => ExecutionTarget::Host,
            FsScope::Managed | FsScope::Session => ExecutionTarget::Managed,
        };
        self.delete_resolved(&resolved, audit_target, auth)
    }

    pub fn resolve_watch_root(
        &self,
        scope: FsScope,
        path: &Path,
        auth: &AuthContext,
    ) -> Result<(PathBuf, PathBuf), CoreError> {
        self.permissions.require_level(auth, OperationLevel::Read)?;
        let resolved = self.resolve_scoped(scope, path)?;
        if !resolved.exists() {
            return Err(CoreError::NotFound(path.to_string_lossy().to_string()));
        }
        let base = match scope {
            FsScope::Session => self.session_root().to_path_buf(),
            FsScope::Managed => self.boundaries.managed_root.clone(),
            FsScope::Host => self.boundaries.host_root.clone(),
        };
        Ok((base, resolved))
    }

    fn write_atomic(
        &self,
        resolved: &Path,
        content: &[u8],
        target: ExecutionTarget,
        auth: &AuthContext,
    ) -> Result<String, CoreError> {
        if let Some(parent) = resolved.parent() {
            fs::create_dir_all(parent)?;
        }

        let tmp = resolved.with_file_name(format!(
            ".{}.tmp-{}-{}",
            resolved
                .file_name()
                .map_or_else(|| "file".to_string(), |n| n.to_string_lossy().to_string()),
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |d| d.subsec_nanos()),
        ));

        let res = fs::write(&tmp, content).and_then(|()| fs::rename(&tmp, resolved));
        match res {
            Ok(()) => {
                let meta = fs::metadata(resolved)?;
                let revision = format_revision(&meta);
                self.audit.record(
                    &auth.actor_id,
                    target,
                    "fs.write",
                    AuditSeverity::Info,
                    true,
                    &format!(
                        "wrote {} bytes to {}",
                        content.len(),
                        resolved.to_string_lossy()
                    ),
                );
                Ok(revision)
            }
            Err(e) => {
                if let Err(cleanup_err) = fs::remove_file(&tmp)
                    && cleanup_err.kind() != std::io::ErrorKind::NotFound
                {
                    warn!(
                        tmp = %tmp.display(),
                        error = %cleanup_err,
                        "failed to remove temp file after failed write"
                    );
                }
                self.audit.record(
                    &auth.actor_id,
                    target,
                    "fs.write",
                    AuditSeverity::Warning,
                    false,
                    &format!("failed write to {}: {e}", resolved.to_string_lossy()),
                );
                Err(CoreError::Io(e))
            }
        }
    }

    pub fn delete(
        &self,
        path: &Path,
        target: ExecutionTarget,
        auth: &AuthContext,
    ) -> Result<(), CoreError> {
        self.require_target_level(target, auth)?;

        let resolved = self.resolve_path(path, target)?;
        if target == ExecutionTarget::Managed {
            self.verify_contained(&resolved)?;
        }

        self.delete_resolved(&resolved, target, auth)
    }

    fn delete_resolved(
        &self,
        resolved: &Path,
        target: ExecutionTarget,
        auth: &AuthContext,
    ) -> Result<(), CoreError> {
        let res = if resolved.is_dir() {
            fs::remove_dir_all(resolved)
        } else {
            fs::remove_file(resolved)
        };

        match res {
            Ok(()) => {
                self.audit.record(
                    &auth.actor_id,
                    target,
                    "fs.delete",
                    AuditSeverity::Warning,
                    true,
                    &format!("deleted {}", resolved.to_string_lossy()),
                );
                Ok(())
            }
            Err(e) => {
                self.audit.record(
                    &auth.actor_id,
                    target,
                    "fs.delete",
                    AuditSeverity::Warning,
                    false,
                    &format!("failed delete {}: {e}", resolved.to_string_lossy()),
                );
                Err(CoreError::Io(e))
            }
        }
    }
}
