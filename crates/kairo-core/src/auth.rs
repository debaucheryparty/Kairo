use crate::error::CoreError;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum OperationLevel {
    Read,
    Modify,
    Privileged,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuthContext {
    pub actor_id: String,
    pub authenticated: bool,
    pub is_elevated: bool,
    pub has_sudo: bool,
    pub confirmed: bool,
}

impl AuthContext {
    #[must_use]
    pub fn new(actor_id: impl Into<String>, is_elevated: bool, has_sudo: bool) -> Self {
        Self {
            actor_id: actor_id.into(),
            authenticated: true,
            is_elevated,
            has_sudo,
            confirmed: false,
        }
    }

    #[must_use]
    pub fn unauthenticated(actor_id: impl Into<String>) -> Self {
        Self {
            actor_id: actor_id.into(),
            authenticated: false,
            is_elevated: false,
            has_sudo: false,
            confirmed: false,
        }
    }

    #[must_use]
    pub fn with_confirmed(mut self, confirmed: bool) -> Self {
        self.confirmed = confirmed;
        self
    }

    #[must_use]
    pub fn is_privileged(&self) -> bool {
        self.authenticated && (self.is_elevated || (self.has_sudo && self.confirmed))
    }
}

#[derive(Debug, Default, Clone)]
pub struct PermissionManager;

impl PermissionManager {
    #[must_use]
    pub fn new() -> Self {
        Self
    }

    pub fn require_level(
        &self,
        auth: &AuthContext,
        required: OperationLevel,
    ) -> Result<(), CoreError> {
        if !auth.authenticated || auth.actor_id.trim().is_empty() {
            return Err(CoreError::PermissionDenied(format!(
                "actor '{}' is not authenticated",
                auth.actor_id
            )));
        }

        match required {
            OperationLevel::Read => Ok(()),
            OperationLevel::Modify => {
                if auth.is_elevated || auth.has_sudo || auth.confirmed {
                    Ok(())
                } else {
                    Err(CoreError::PermissionDenied(format!(
                        "actor '{}' lacks modification authorization",
                        auth.actor_id
                    )))
                }
            }
            OperationLevel::Privileged => {
                if auth.is_privileged() {
                    Ok(())
                } else {
                    Err(CoreError::PermissionDenied(format!(
                        "actor '{}' lacks privileged authorization (elevated or confirmed sudo required)",
                        auth.actor_id
                    )))
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unauthenticated_actor_cannot_read_or_modify() {
        let pm = PermissionManager::new();
        let anon = AuthContext::unauthenticated("anon");
        assert!(pm.require_level(&anon, OperationLevel::Read).is_err());
        assert!(pm.require_level(&anon, OperationLevel::Modify).is_err());
        assert!(pm.require_level(&anon, OperationLevel::Privileged).is_err());

        let blank = AuthContext::new("   ", false, false);
        assert!(pm.require_level(&blank, OperationLevel::Read).is_err());
    }

    #[test]
    fn authenticated_actor_can_read() {
        let pm = PermissionManager::new();
        let actor = AuthContext::new("session-1", false, false);
        assert!(pm.require_level(&actor, OperationLevel::Read).is_ok());
    }
}
