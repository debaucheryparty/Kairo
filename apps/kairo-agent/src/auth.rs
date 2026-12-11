use std::collections::{HashMap, HashSet};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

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

#[derive(Debug, Clone)]
struct StoredToken {
    token_id: String,
    secret: String,
    label: String,
    expires_at_unix: i64,
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

fn now_unix() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

pub struct TokenManager {
    bootstrap_token: Option<String>,
    no_auth: bool,
    issued: Mutex<HashMap<String, StoredToken>>,
    revoked_ids: Mutex<HashSet<String>>,
}

impl TokenManager {
    #[must_use]
    pub fn new(bootstrap_token: Option<String>, no_auth: bool) -> Self {
        let normalized = bootstrap_token
            .map(|t| t.trim().to_string())
            .filter(|t| !t.is_empty());
        Self {
            bootstrap_token: normalized,
            no_auth,
            issued: Mutex::new(HashMap::new()),
            revoked_ids: Mutex::new(HashSet::new()),
        }
    }

    #[must_use]
    pub fn requires_auth(&self) -> bool {
        !self.no_auth && self.bootstrap_token.is_some()
    }

    pub fn issue(&self, label: &str, ttl_seconds: u64) -> IssuedTokenRecord {
        let ttl = ttl_seconds.clamp(60, 30 * 24 * 3600) as i64;
        let expires_at_unix = now_unix().saturating_add(ttl);
        let token_id = format!("ktk_{}", uuid::Uuid::new_v4().simple());
        let secret = format!(
            "{}{}",
            uuid::Uuid::new_v4().simple(),
            uuid::Uuid::new_v4().simple()
        );
        let full_token = format!("{token_id}.{secret}");
        let label_clean = if label.trim().is_empty() {
            "session".to_string()
        } else {
            label.trim().to_string()
        };

        let mut map = self
            .issued
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let now = now_unix();
        map.retain(|_, v| v.expires_at_unix > now);
        map.insert(
            token_id.clone(),
            StoredToken {
                token_id: token_id.clone(),
                secret: full_token.clone(),
                label: label_clean,
                expires_at_unix,
            },
        );

        IssuedTokenRecord {
            token: full_token,
            token_id,
            expires_at_unix,
        }
    }

    pub fn revoke(&self, token_id: &str) -> bool {
        let id = token_id.trim();
        if id.is_empty() {
            return false;
        }
        let mut revoked = self
            .revoked_ids
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        revoked.insert(id.to_string());
        let mut map = self
            .issued
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        map.remove(id);
        true
    }

    pub fn validate(&self, candidate: &str) -> Option<ValidatedToken> {
        if self.no_auth {
            return Some(ValidatedToken {
                token_id: "no-auth-dev".to_string(),
                label: "no-auth-dev".to_string(),
            });
        }

        let trimmed = candidate.trim();
        if trimmed.is_empty() {
            if self.bootstrap_token.is_none() {
                return Some(ValidatedToken {
                    token_id: "unconfigured".to_string(),
                    label: "unconfigured".to_string(),
                });
            }
            return None;
        }

        if let Some(expected) = &self.bootstrap_token
            && constant_time_eq(trimmed.as_bytes(), expected.as_bytes())
        {
            let revoked = self
                .revoked_ids
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if revoked.contains("bootstrap") {
                return None;
            }
            return Some(ValidatedToken {
                token_id: "bootstrap".to_string(),
                label: "bootstrap".to_string(),
            });
        }

        let now = now_unix();
        let revoked = self
            .revoked_ids
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let map = self
            .issued
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);

        for entry in map.values() {
            if revoked.contains(&entry.token_id) || entry.expires_at_unix <= now {
                continue;
            }
            if constant_time_eq(trimmed.as_bytes(), entry.secret.as_bytes()) {
                return Some(ValidatedToken {
                    token_id: entry.token_id.clone(),
                    label: entry.label.clone(),
                });
            }
        }

        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bootstrap_and_issued_token_lifecycle() {
        let mgr = TokenManager::new(Some("root-secret".to_string()), false);
        assert!(mgr.validate("root-secret").is_some());
        assert!(mgr.validate("wrong").is_none());

        let issued = mgr.issue("pixel-phone", 120);
        let valid = mgr.validate(&issued.token);
        assert_eq!(
            valid.as_ref().map(|v| v.token_id.as_str()),
            Some(issued.token_id.as_str())
        );

        assert!(mgr.revoke(&issued.token_id));
        assert!(mgr.validate(&issued.token).is_none());
    }

    #[test]
    fn expired_token_is_rejected() {
        let mgr = TokenManager::new(Some("root-secret".to_string()), false);
        let issued = mgr.issue("temp", 60);
        {
            let mut map = mgr
                .issued
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if let Some(entry) = map.get_mut(&issued.token_id) {
                entry.expires_at_unix = 1;
            }
        }
        assert!(mgr.validate(&issued.token).is_none());
    }
}
