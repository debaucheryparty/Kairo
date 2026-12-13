use std::collections::HashMap;
use std::io::Write;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::thread;

use kairo_common::KairoId;
use kairo_core::{build_pty_scope_command, signal_kill_scoped};
use kairo_protocol::v1::PtySessionInfo;
use portable_pty::{Child, CommandBuilder, MasterPty, PtySize, native_pty_system};
use thiserror::Error;
use tokio::sync::broadcast;
use tracing::{debug, info};

use crate::auth::ActorPrincipal;

pub const BACKLOG_CAPACITY: usize = 64 * 1024;
const PTY_TASKS_MAX: u64 = 128;

#[derive(Debug, Error)]
pub enum PtyError {
    #[error("pty not found: {0}")]
    NotFound(String),

    #[error("permission denied: {0}")]
    PermissionDenied(String),

    #[error("pty spawn failed: {0}")]
    SpawnFailed(String),

    #[error("pty io error: {0}")]
    Io(String),

    #[error("pty resize failed: {0}")]
    ResizeFailed(String),
}

#[derive(Debug, Clone)]
pub struct RingBuffer {
    buf: Vec<u8>,
    capacity: usize,
}

impl RingBuffer {
    #[must_use]
    pub fn new(capacity: usize) -> Self {
        Self {
            buf: Vec::with_capacity(capacity),
            capacity,
        }
    }

    pub fn push(&mut self, data: &[u8]) {
        if data.len() >= self.capacity {
            self.buf.clear();
            self.buf
                .extend_from_slice(&data[data.len() - self.capacity..]);
        } else {
            let overflow = (self.buf.len() + data.len()).saturating_sub(self.capacity);
            if overflow > 0 {
                self.buf.drain(..overflow);
            }
            self.buf.extend_from_slice(data);
        }
    }

    #[must_use]
    pub fn get(&self) -> Vec<u8> {
        self.buf.clone()
    }
}

struct PtyInstance {
    owner: String,
    master: Option<Box<dyn MasterPty + Send>>,
    child: Option<Box<dyn Child + Send + Sync>>,
    scope_unit: Option<String>,
    writer: Arc<Mutex<Option<Box<dyn Write + Send>>>>,
    output_tx: broadcast::Sender<Vec<u8>>,
    backlog: Arc<Mutex<RingBuffer>>,
    shell: String,
    cols: u16,
    rows: u16,
}

impl Drop for PtyInstance {
    fn drop(&mut self) {
        if let Some(mut child) = self.child.take() {
            let pid = child.process_id();
            // portable-pty creates the Unix session and shell process group.
            // Job control can put the foreground command in a second group.
            #[cfg(unix)]
            if let Some(foreground) = self
                .master
                .as_ref()
                .and_then(|master| master.process_group_leader())
                .and_then(|group| u32::try_from(group).ok())
                .filter(|group| Some(*group) != pid)
            {
                signal_kill_scoped(Some(foreground), None);
            }
            signal_kill_scoped(pid, self.scope_unit.as_deref());
            thread::spawn(move || {
                let _ = child.kill();
                let _ = child.wait();
            });
        }
        self.master.take();
        if let Ok(mut writer) = self.writer.lock() {
            writer.take();
        }
    }
}

#[derive(Clone)]
pub struct PtyManager {
    instances: Arc<Mutex<HashMap<String, PtyInstance>>>,
}

impl Default for PtyManager {
    fn default() -> Self {
        Self::new()
    }
}

impl PtyManager {
    #[must_use]
    pub fn new() -> Self {
        Self {
            instances: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    pub fn create_pty(
        &self,
        principal: &ActorPrincipal,
        shell: Option<&str>,
        cols: u16,
        rows: u16,
        cwd: Option<&Path>,
    ) -> Result<(KairoId, broadcast::Receiver<Vec<u8>>), PtyError> {
        let pty_system = native_pty_system();
        let pair = pty_system
            .openpty(PtySize {
                rows,
                cols,
                pixel_width: 0,
                pixel_height: 0,
            })
            .map_err(|e| PtyError::SpawnFailed(e.to_string()))?;

        let default_shell = if cfg!(windows) {
            "cmd.exe".to_string()
        } else {
            std::env::var("SHELL").unwrap_or_else(|_| {
                if Path::new("/bin/bash").exists() {
                    "/bin/bash".to_string()
                } else {
                    "/bin/sh".to_string()
                }
            })
        };
        let shell_cmd = shell.unwrap_or(&default_shell);

        let (program, scope_args, scope_unit) = build_pty_scope_command(shell_cmd, PTY_TASKS_MAX);
        let mut cmd = CommandBuilder::new(program);
        for arg in scope_args {
            cmd.arg(arg);
        }
        if let Some(dir) = cwd {
            cmd.cwd(dir);
        } else if let Ok(home) = std::env::var("HOME") {
            cmd.cwd(home);
        } else if let Ok(profile) = std::env::var("USERPROFILE") {
            cmd.cwd(profile);
        }
        cmd.env("TERM", "xterm-256color");
        cmd.env("COLORTERM", "truecolor");

        let writer = pair
            .master
            .take_writer()
            .map_err(|e| PtyError::Io(e.to_string()))?;
        let mut reader = pair
            .master
            .try_clone_reader()
            .map_err(|e| PtyError::Io(e.to_string()))?;
        let child = pair
            .slave
            .spawn_command(cmd)
            .map_err(|e| PtyError::SpawnFailed(e.to_string()))?;
        drop(pair.slave);

        let (output_tx, output_rx) = broadcast::channel(512);
        let backlog = Arc::new(Mutex::new(RingBuffer::new(BACKLOG_CAPACITY)));

        let pty_id = KairoId::new();
        let pty_id_str = pty_id.to_string();

        let reader_id = pty_id_str.clone();
        let backlog_clone = Arc::clone(&backlog);
        let btx = output_tx.clone();

        thread::spawn(move || {
            let mut buf = [0u8; 4096];
            loop {
                match std::io::Read::read(&mut reader, &mut buf) {
                    Ok(0) => break,
                    Ok(n) => {
                        let chunk = buf[..n].to_vec();
                        let mut bg = backlog_clone
                            .lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner);
                        bg.push(&chunk);
                        let _ = btx.send(chunk);
                    }
                    Err(e) => {
                        debug!(pty_id = %reader_id, error = %e, "pty read ended");
                        break;
                    }
                }
            }
            debug!(pty_id = %reader_id, "pty reader thread exited");
        });

        let instance = PtyInstance {
            owner: principal.resource_owner().to_string(),
            master: Some(pair.master),
            child: Some(child),
            scope_unit,
            writer: Arc::new(Mutex::new(Some(writer))),
            output_tx,
            backlog,
            shell: shell_cmd.to_string(),
            cols,
            rows,
        };

        let mut lock = self
            .instances
            .lock()
            .map_err(|e| PtyError::Io(e.to_string()))?;
        lock.insert(pty_id_str.clone(), instance);

        info!(
            pty_id = %pty_id_str,
            owner_token_id = %principal.token_id,
            "pty session created with 64KB backlog buffer"
        );
        Ok((pty_id, output_rx))
    }

    pub fn attach_pty(
        &self,
        principal: &ActorPrincipal,
        pty_id: &str,
    ) -> Result<(Vec<u8>, broadcast::Receiver<Vec<u8>>), PtyError> {
        let lock = self
            .instances
            .lock()
            .map_err(|e| PtyError::Io(e.to_string()))?;

        let instance = lock
            .get(pty_id)
            .ok_or_else(|| PtyError::NotFound(pty_id.to_string()))?;

        if !principal.can_access(&instance.owner) {
            return Err(PtyError::PermissionDenied(format!(
                "pty '{pty_id}' is owned by another session"
            )));
        }

        let (backlog, rx) = {
            let backlog = instance
                .backlog
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            (backlog.get(), instance.output_tx.subscribe())
        };
        info!(
            pty_id,
            backlog_len = backlog.len(),
            "reattached to pty session"
        );
        Ok((backlog, rx))
    }

    pub fn list_ptys(&self, principal: &ActorPrincipal) -> Result<Vec<PtySessionInfo>, PtyError> {
        let lock = self
            .instances
            .lock()
            .map_err(|e| PtyError::Io(e.to_string()))?;

        let mut list = Vec::new();
        for (id, inst) in lock.iter() {
            if principal.can_access(&inst.owner) {
                list.push(PtySessionInfo {
                    pty_id: id.clone(),
                    shell: inst.shell.clone(),
                    cols: u32::from(inst.cols),
                    rows: u32::from(inst.rows),
                });
            }
        }
        Ok(list)
    }

    pub fn write_input(
        &self,
        principal: &ActorPrincipal,
        pty_id: &str,
        data: &[u8],
    ) -> Result<(), PtyError> {
        let writer = {
            let lock = self
                .instances
                .lock()
                .map_err(|e| PtyError::Io(e.to_string()))?;
            let instance = lock
                .get(pty_id)
                .ok_or_else(|| PtyError::NotFound(pty_id.to_string()))?;
            if !principal.can_access(&instance.owner) {
                return Err(PtyError::PermissionDenied(format!(
                    "pty '{pty_id}' is owned by another session"
                )));
            }
            Arc::clone(&instance.writer)
        };

        let mut writer_guard = writer.lock().map_err(|e| PtyError::Io(e.to_string()))?;

        let writer = writer_guard
            .as_mut()
            .ok_or_else(|| PtyError::Io("pty writer closed".to_string()))?;

        writer
            .write_all(data)
            .map_err(|e| PtyError::Io(e.to_string()))?;
        writer.flush().map_err(|e| PtyError::Io(e.to_string()))?;

        Ok(())
    }

    pub fn resize(
        &self,
        principal: &ActorPrincipal,
        pty_id: &str,
        cols: u16,
        rows: u16,
    ) -> Result<(), PtyError> {
        let mut lock = self
            .instances
            .lock()
            .map_err(|e| PtyError::Io(e.to_string()))?;

        let instance = lock
            .get_mut(pty_id)
            .ok_or_else(|| PtyError::NotFound(pty_id.to_string()))?;

        if !principal.can_access(&instance.owner) {
            return Err(PtyError::PermissionDenied(format!(
                "pty '{pty_id}' is owned by another session"
            )));
        }

        let master = instance
            .master
            .as_ref()
            .ok_or_else(|| PtyError::ResizeFailed("pty master closed".to_string()))?;

        master
            .resize(PtySize {
                rows,
                cols,
                pixel_width: 0,
                pixel_height: 0,
            })
            .map_err(|e| PtyError::ResizeFailed(e.to_string()))?;

        instance.cols = cols;
        instance.rows = rows;

        debug!(pty_id = %pty_id, cols, rows, "pty resized");
        Ok(())
    }

    pub(crate) fn close_session(&self, principal: &ActorPrincipal) {
        let closed: Vec<_> = {
            let mut instances = self
                .instances
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            instances
                .extract_if(|_, instance| principal.can_access(&instance.owner))
                .map(|(_, instance)| instance)
                .collect()
        };
        drop(closed);
    }

    pub fn close(&self, principal: &ActorPrincipal, pty_id: &str) -> Result<(), PtyError> {
        let instance = {
            let mut lock = self
                .instances
                .lock()
                .map_err(|e| PtyError::Io(e.to_string()))?;

            let existing = lock
                .get(pty_id)
                .ok_or_else(|| PtyError::NotFound(pty_id.to_string()))?;

            if !principal.can_access(&existing.owner) {
                return Err(PtyError::PermissionDenied(format!(
                    "pty '{pty_id}' is owned by another session"
                )));
            }

            lock.remove(pty_id)
                .ok_or_else(|| PtyError::NotFound(pty_id.to_string()))?
        };

        drop(instance);
        info!(pty_id = %pty_id, "pty session closed");
        Ok(())
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use std::time::Duration;
    use tokio::time::timeout;

    #[tokio::test]
    async fn test_pty_lifecycle_and_reattach() {
        let manager = PtyManager::new();
        let owner = ActorPrincipal::new("ktk_owner", false);
        let (pty_id, mut rx) = manager
            .create_pty(&owner, None, 80, 24, None)
            .expect("create pty should succeed");

        manager
            .resize(&owner, &pty_id.to_string(), 100, 30)
            .expect("resize should succeed");

        manager
            .write_input(&owner, &pty_id.to_string(), b"\n")
            .expect("write input should succeed");

        let out = timeout(Duration::from_secs(3), rx.recv()).await;
        assert!(out.is_ok(), "should receive pty output within timeout");

        drop(rx);

        let (backlog, mut reattach_rx) = manager
            .attach_pty(&owner, &pty_id.to_string())
            .expect("attach should succeed");
        assert!(
            !backlog.is_empty(),
            "backlog should contain previous output"
        );

        manager
            .write_input(&owner, &pty_id.to_string(), b"\n")
            .expect("write input after reattach");

        let out2 = timeout(Duration::from_secs(3), reattach_rx.recv()).await;
        assert!(out2.is_ok(), "should receive output after reattach");

        manager
            .close(&owner, &pty_id.to_string())
            .expect("close should succeed");
    }

    #[tokio::test]
    async fn test_pty_ownership_acl_blocks_cross_token_access() {
        let manager = PtyManager::new();
        let alice = ActorPrincipal::new("ktk_alice", false);
        let bob = ActorPrincipal::new("ktk_bob", false);
        let admin = ActorPrincipal::new("bootstrap", true);

        let (pty_id, _rx) = manager
            .create_pty(&alice, None, 80, 24, None)
            .expect("alice create pty");
        let id = pty_id.to_string();

        // Bob cannot see, attach, write, resize, or close Alice's PTY.
        assert!(manager.list_ptys(&bob).unwrap().is_empty());
        assert_eq!(manager.list_ptys(&alice).unwrap().len(), 1);
        assert!(manager.list_ptys(&admin).unwrap().is_empty());
        let alice_other_session = ActorPrincipal::new("ktk_alice", false);
        assert!(matches!(
            manager.attach_pty(&alice_other_session, &id),
            Err(PtyError::PermissionDenied(_))
        ));

        assert!(matches!(
            manager.attach_pty(&bob, &id),
            Err(PtyError::PermissionDenied(_))
        ));
        assert!(matches!(
            manager.write_input(&bob, &id, b"id\n"),
            Err(PtyError::PermissionDenied(_))
        ));
        assert!(matches!(
            manager.resize(&bob, &id, 90, 25),
            Err(PtyError::PermissionDenied(_))
        ));
        assert!(matches!(
            manager.close(&bob, &id),
            Err(PtyError::PermissionDenied(_))
        ));

        // PTY must still exist and work for Alice after Bob's unauthorized close attempt.
        assert_eq!(manager.list_ptys(&alice).unwrap().len(), 1);
        manager.close(&alice, &id).expect("alice close pty");
    }
}
