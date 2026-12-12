use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use kairo_core::CoreError;
use kairo_core::state::{load_state_strict, store_state_strict};
use serde::{Deserialize, Serialize};
use tokio::sync::watch;
use tracing::error;

const TOKENS_STATE_KIND: &str = "kairo-auth-tokens";
const MIN_TOKEN_TTL: u64 = 60;
const MAX_TOKEN_TTL: u64 = 30 * 24 * 3600;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActorPrincipal {
    pub token_id: String,
    pub is_admin: bool,
    resource_owner: String,
}

impl ActorPrincipal {
    #[must_use]
    pub fn new(token_id: impl Into<String>, is_admin: bool) -> Self {
        Self::for_session(token_id, is_admin, &uuid::Uuid::new_v4().to_string())
    }

    #[must_use]
    pub fn for_session(token_id: impl Into<String>, is_admin: bool, session_id: &str) -> Self {
        let token_id = token_id.into();
        Self {
            resource_owner: format!("{session_id}:{token_id}"),
            token_id,
            is_admin,
        }
    }

    #[must_use]
    pub fn resource_owner(&self) -> &str {
        &self.resource_owner
    }

    #[must_use]
    pub fn can_access(&self, owner: &str) -> bool {
        self.resource_owner == owner
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidatedToken {
    pub token_id: String,
    pub label: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IssuedTokenRecord {
    pub token: String,
    pub token_id: String,
    pub expires_at_unix: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct StoredToken {
    token_id: String,
    secret_hash_hex: String,
    label: String,
    expires_at_unix: i64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct PersistedTokenState {
    #[serde(default)]
    issued: HashMap<String, StoredToken>,
    #[serde(default)]
    revoked_ids: HashSet<String>,
}

fn sha256_hex(raw: &str) -> String {
    kairo_core::sha256_hex(raw.as_bytes())
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= std::hint::black_box(x ^ y);
    }
    diff == 0
}

fn now_unix() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

pub struct TokenManager {
    bootstrap_hash: Option<String>,
    no_auth: bool,
    state_path: Option<PathBuf>,
    inner: Mutex<PersistedTokenState>,
    usable: bool,
    changes: watch::Sender<()>,
}

impl TokenManager {
    #[must_use]
    pub fn new(bootstrap_token: Option<String>, no_auth: bool) -> Self {
        Self {
            bootstrap_hash: bootstrap_token
                .as_deref()
                .map(str::trim)
                .filter(|token| !token.is_empty())
                .map(sha256_hex),
            no_auth,
            state_path: None,
            inner: Mutex::new(PersistedTokenState::default()),
            usable: true,
            changes: watch::channel(()).0,
        }
    }

    #[must_use]
    pub fn with_state_path(
        bootstrap_token: Option<String>,
        no_auth: bool,
        state_path: PathBuf,
    ) -> Self {
        let mut manager = Self::new(bootstrap_token, no_auth);
        match load_state_strict::<PersistedTokenState>(&state_path, TOKENS_STATE_KIND) {
            Ok(Some(doc)) => {
                let mut data = doc.data;
                let now = now_unix();
                data.issued.retain(|id, entry| {
                    entry.expires_at_unix > now && !data.revoked_ids.contains(id)
                });
                // Issued credentials are removed from the allowlist on revocation.
                // Only the configured bootstrap credential needs a persistent tombstone.
                data.revoked_ids.retain(|id| id == "bootstrap");
                manager.inner = Mutex::new(data);
            }
            Ok(None) => {}
            Err(e) => {
                error!(path = %state_path.display(), error = %e, "token store is unavailable");
                manager.usable = false;
            }
        }
        manager.state_path = Some(state_path);
        manager
    }

    fn ensure_usable(&self) -> Result<(), CoreError> {
        if self.usable {
            Ok(())
        } else {
            Err(CoreError::InvalidArgument(
                "token store is unavailable".into(),
            ))
        }
    }

    fn persist_locked(&self, inner: &PersistedTokenState) -> Result<(), CoreError> {
        if let Some(path) = &self.state_path {
            if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
                std::fs::create_dir_all(parent)?;
            }
            store_state_strict(path, TOKENS_STATE_KIND, inner)?;
        }
        Ok(())
    }

    #[must_use]
    pub fn requires_auth(&self) -> bool {
        !self.no_auth && self.bootstrap_hash.is_some()
    }

    pub(crate) fn subscribe(&self) -> watch::Receiver<()> {
        self.changes.subscribe()
    }

    pub(crate) fn is_active(&self, token_id: &str) -> bool {
        if self.no_auth {
            return true;
        }
        if !self.usable {
            return false;
        }
        let inner = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        match token_id {
            "bootstrap" => !inner.revoked_ids.contains(token_id),
            "unconfigured" => self.bootstrap_hash.is_none(),
            id => inner
                .issued
                .get(id)
                .is_some_and(|token| token.expires_at_unix > now_unix()),
        }
    }

    pub fn issue(&self, label: &str, ttl_seconds: u64) -> Result<IssuedTokenRecord, CoreError> {
        self.ensure_usable()?;
        let ttl = ttl_seconds.clamp(MIN_TOKEN_TTL, MAX_TOKEN_TTL) as i64;
        let now = now_unix();
        let expires_at_unix = now.saturating_add(ttl);
        let token_id = format!("ktk_{}", uuid::Uuid::new_v4().simple());
        let secret = format!(
            "{}{}",
            uuid::Uuid::new_v4().simple(),
            uuid::Uuid::new_v4().simple()
        );
        let full_token = format!("{token_id}.{secret}");
        let secret_hash_hex = sha256_hex(&full_token);
        let label_clean = if label.trim().is_empty() {
            "session".to_string()
        } else {
            label.trim().to_string()
        };

        let mut inner = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        inner.issued.retain(|_, v| v.expires_at_unix > now);
        inner.issued.insert(
            token_id.clone(),
            StoredToken {
                token_id: token_id.clone(),
                secret_hash_hex,
                label: label_clean,
                expires_at_unix,
            },
        );
        if let Err(e) = self.persist_locked(&inner) {
            inner.issued.remove(&token_id);
            return Err(e);
        }

        Ok(IssuedTokenRecord {
            token: full_token,
            token_id,
            expires_at_unix,
        })
    }

    pub fn revoke(&self, token_id: &str) -> Result<bool, CoreError> {
        self.ensure_usable()?;
        let id = token_id.trim();
        if id.is_empty() {
            return Ok(false);
        }
        let now = now_unix();
        let mut inner = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let revoked = if id == "bootstrap" && self.bootstrap_hash.is_some() {
            inner.revoked_ids.insert(id.to_string());
            true
        } else {
            inner.issued.remove(id).is_some()
        };
        inner.issued.retain(|_, v| v.expires_at_unix > now);

        // Keep the credential invalid in memory even if disk persistence fails.
        // A repeated revoke retries persistence of the current allowlist.
        self.changes.send_replace(());
        self.persist_locked(&inner)?;
        Ok(revoked)
    }

    pub fn validate(&self, candidate: &str) -> Option<ValidatedToken> {
        if self.no_auth {
            return Some(ValidatedToken {
                token_id: "no-auth-dev".to_string(),
                label: "no-auth-dev".to_string(),
            });
        }

        if !self.usable {
            return None;
        }

        let trimmed = candidate.trim();
        if trimmed.is_empty() {
            if self.bootstrap_hash.is_none() {
                return Some(ValidatedToken {
                    token_id: "unconfigured".to_string(),
                    label: "unconfigured".to_string(),
                });
            }
            return None;
        }

        let candidate_hash = sha256_hex(trimmed);
        if let Some(expected) = &self.bootstrap_hash
            && constant_time_eq(candidate_hash.as_bytes(), expected.as_bytes())
        {
            let inner = self
                .inner
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if inner.revoked_ids.contains("bootstrap") {
                return None;
            }
            return Some(ValidatedToken {
                token_id: "bootstrap".to_string(),
                label: "bootstrap".to_string(),
            });
        }

        let now = now_unix();
        let (token_id, _) = trimmed.split_once('.')?;
        let inner = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let entry = inner.issued.get(token_id)?;
        if entry.expires_at_unix <= now
            || !constant_time_eq(candidate_hash.as_bytes(), entry.secret_hash_hex.as_bytes())
        {
            return None;
        }
        Some(ValidatedToken {
            token_id: entry.token_id.clone(),
            label: entry.label.clone(),
        })
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn bootstrap_and_issued_token_lifecycle() {
        let mgr = TokenManager::new(Some("root-secret".to_string()), false);
        assert!(mgr.validate("root-secret").is_some());
        assert!(mgr.validate("wrong").is_none());

        let issued = mgr.issue("pixel-phone", 120).unwrap();
        let valid = mgr.validate(&issued.token);
        assert_eq!(
            valid.as_ref().map(|v| v.token_id.as_str()),
            Some(issued.token_id.as_str())
        );

        assert!(mgr.revoke(&issued.token_id).unwrap());
        assert!(mgr.validate(&issued.token).is_none());
    }

    #[test]
    fn expired_token_is_rejected() {
        let mgr = TokenManager::new(Some("root-secret".to_string()), false);
        let issued = mgr.issue("temp", 60).unwrap();
        {
            let mut inner = mgr
                .inner
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if let Some(entry) = inner.issued.get_mut(&issued.token_id) {
                entry.expires_at_unix = 1;
            }
        }
        assert!(mgr.validate(&issued.token).is_none());
    }

    #[test]
    fn token_issuance_and_revocation_persist_across_restart_and_hash_secrets() {
        let temp = TempDir::new().unwrap();
        let state_path = temp.path().join("state").join("tokens.json");

        let mgr1 = TokenManager::with_state_path(
            Some("root-secret".to_string()),
            false,
            state_path.clone(),
        );
        let tok_a = mgr1.issue("device-a", 600).unwrap();
        let tok_b = mgr1.issue("device-b", 600).unwrap();
        assert!(mgr1.validate(&tok_a.token).is_some());
        assert!(mgr1.validate(&tok_b.token).is_some());

        // Raw secret must never be written to disk in plaintext.
        let disk_contents = std::fs::read_to_string(&state_path).unwrap();
        assert!(!disk_contents.contains(&tok_a.token));
        assert!(!disk_contents.contains(&tok_b.token));

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&state_path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }

        // Revoke tok_a, then simulate agent restart with a new TokenManager.
        assert!(mgr1.revoke(&tok_a.token_id).unwrap());
        drop(mgr1);

        let mgr2 = TokenManager::with_state_path(
            Some("root-secret".to_string()),
            false,
            state_path.clone(),
        );
        assert!(
            mgr2.validate(&tok_a.token).is_none(),
            "revoked token must remain invalid after restart"
        );
        assert_eq!(
            mgr2.validate(&tok_b.token).map(|v| v.token_id),
            Some(tok_b.token_id.clone()),
            "valid issued token must survive restart"
        );

        // Revoking bootstrap also persists across restart.
        assert!(mgr2.revoke("bootstrap").unwrap());
        let mgr3 =
            TokenManager::with_state_path(Some("root-secret".to_string()), false, state_path);
        assert!(mgr3.validate("root-secret").is_none());
    }

    #[test]
    fn corrupt_token_state_fails_closed_across_restarts() {
        let temp = TempDir::new().unwrap();
        let path = temp.path().join("tokens.json");
        std::fs::write(&path, "invalid JSON").unwrap();

        for _ in 0..2 {
            let manager =
                TokenManager::with_state_path(Some("bootstrap-secret".into()), false, path.clone());
            assert!(manager.validate("bootstrap-secret").is_none());
            assert!(manager.issue("new", 60).is_err());
            assert!(manager.revoke("bootstrap").is_err());
        }
        assert!(path.exists());
    }

    #[test]
    fn ttl_is_clamped_to_the_supported_range() {
        let manager = TokenManager::new(Some("bootstrap-secret".into()), false);
        for (requested, expected) in [(0, MIN_TOKEN_TTL), (u64::MAX, MAX_TOKEN_TTL)] {
            let before = now_unix();
            let token = manager.issue("test", requested).unwrap();
            let after = now_unix();
            assert!(
                (before + expected as i64..=after + expected as i64)
                    .contains(&token.expires_at_unix)
            );
        }
    }

    #[test]
    fn actor_principal_access_rules() {
        let admin = ActorPrincipal::new("bootstrap", true);
        let alice = ActorPrincipal::new("ktk_alice", false);
        let bob = ActorPrincipal::new("ktk_bob", false);

        let alice_other_session = ActorPrincipal::new("ktk_alice", false);
        assert!(alice.can_access(alice.resource_owner()));
        assert!(!alice.can_access(bob.resource_owner()));
        assert!(!bob.can_access(alice.resource_owner()));
        assert!(!admin.can_access(alice.resource_owner()));
        assert!(!alice_other_session.can_access(alice.resource_owner()));
    }
}
