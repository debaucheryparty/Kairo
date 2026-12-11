use kairo_common::KairoId;
use serde::Deserialize;
use std::fmt;
use std::fs;
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize, clap::ValueEnum)]
#[serde(rename_all = "lowercase")]
pub enum GuiBackendPreference {
    #[default]
    Auto,
    X11,
    Wayland,
}

#[derive(Clone, Deserialize)]
pub struct AgentConfig {
    pub bind_address: String,
    pub data_dir: String,
    pub agent_id: KairoId,
    pub auth_token: Option<String>,
    pub no_auth: bool,
    #[serde(default)]
    pub allow_insecure_ws: bool,
    pub tls_cert: Option<String>,
    pub tls_key: Option<String>,
    pub tunnel_url: Option<String>,
    pub tunnel_token: Option<String>,
    #[serde(default)]
    pub log_dir: Option<String>,
    #[serde(default)]
    pub log_json: bool,
    #[serde(default)]
    pub gui_backend: GuiBackendPreference,
}

impl AgentConfig {
    #[must_use]
    pub fn resolved_auth_token(&self) -> Option<String> {
        if let Some(token) = &self.auth_token {
            let trimmed = token.trim();
            if !trimmed.is_empty() {
                return Some(trimmed.to_string());
            }
        }

        let token_path = Path::new(&self.data_dir).join("token");
        if let Ok(content) = fs::read_to_string(&token_path) {
            let trimmed = content.trim().to_string();
            if !trimmed.is_empty() {
                return Some(trimmed);
            }
        }

        let token = format!(
            "{}{}",
            uuid::Uuid::new_v4().simple(),
            uuid::Uuid::new_v4().simple()
        );

        if let Some(parent) = token_path.parent() {
            let _ = fs::create_dir_all(parent);
        }

        #[cfg(unix)]
        {
            use std::io::Write;
            use std::os::unix::fs::OpenOptionsExt;
            if let Ok(mut file) = fs::OpenOptions::new()
                .write(true)
                .create(true)
                .truncate(true)
                .mode(0o600)
                .open(&token_path)
            {
                let _ = file.write_all(token.as_bytes());
            }
        }

        #[cfg(not(unix))]
        {
            let _ = fs::write(&token_path, token.as_bytes());
        }

        Some(token)
    }
}

impl fmt::Debug for AgentConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AgentConfig")
            .field("bind_address", &self.bind_address)
            .field("data_dir", &self.data_dir)
            .field("agent_id", &self.agent_id)
            .field(
                "auth_token",
                &self.auth_token.as_ref().map(|_| "[REDACTED]"),
            )
            .field("no_auth", &self.no_auth)
            .field("allow_insecure_ws", &self.allow_insecure_ws)
            .field("tls_cert", &self.tls_cert)
            .field("tls_key", &self.tls_key.as_ref().map(|_| "[REDACTED]"))
            .field("tunnel_url", &self.tunnel_url)
            .field(
                "tunnel_token",
                &self.tunnel_token.as_ref().map(|_| "[REDACTED]"),
            )
            .field("log_dir", &self.log_dir)
            .field("log_json", &self.log_json)
            .field("gui_backend", &self.gui_backend)
            .finish()
    }
}

impl Default for AgentConfig {
    fn default() -> Self {
        Self {
            bind_address: "0.0.0.0:9600".to_string(),
            data_dir: "/var/lib/kairo".to_string(),
            agent_id: KairoId::new(),
            auth_token: None,
            no_auth: false,
            allow_insecure_ws: false,
            tls_cert: None,
            tls_key: None,
            tunnel_url: None,
            tunnel_token: None,
            log_dir: None,
            log_json: false,
            gui_backend: GuiBackendPreference::Auto,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debug_redacts_secrets() {
        let cfg = AgentConfig {
            auth_token: Some("super-secret-token-value".to_string()),
            tls_key: Some("/tmp/secret.key".to_string()),
            tunnel_token: Some("tunnel-secret-value".to_string()),
            ..Default::default()
        };
        let rendered = format!("{cfg:?}");
        assert!(!rendered.contains("super-secret-token-value"));
        assert!(!rendered.contains("/tmp/secret.key"));
        assert!(!rendered.contains("tunnel-secret-value"));
        assert!(rendered.contains("[REDACTED]"));
    }
}
