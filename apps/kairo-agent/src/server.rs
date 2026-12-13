use std::collections::HashMap;
use std::future::Future;
use std::net::{IpAddr, SocketAddr};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use rustls_pki_types::pem::PemObject;
use rustls_pki_types::{CertificateDer, PrivateKeyDer};
use tokio::net::TcpListener;
use tokio_rustls::TlsAcceptor;
use tokio_tungstenite::accept_async_with_config;
use tokio_tungstenite::tungstenite::protocol::WebSocketConfig;
use tracing::{debug, error, info, warn};

use crate::app_manager::AppManager;
use crate::auth::TokenManager;
use crate::config::AgentConfig;
use crate::gpu::GpuManager;
use crate::media::MediaManager;
use crate::notification::NotificationManager;
use crate::pty::PtyManager;
use crate::session::{Session, SessionError};
use kairo_bridge::PlatformBridge;
use kairo_core::{CoreConfig, KairoCore};
use kairo_protocol::MAX_MESSAGE_LEN;
use kairo_transport::tunnel::{ReverseTunnelClient, TunnelConfig, VirtualStream};

struct RateLimiter {
    attempts: Mutex<HashMap<IpAddr, (u32, Instant)>>,
    max_attempts: u32,
    window: Duration,
    lockout: Duration,
}

impl RateLimiter {
    fn new(max_attempts: u32, window: Duration, lockout: Duration) -> Self {
        Self {
            attempts: Mutex::new(HashMap::new()),
            max_attempts,
            window,
            lockout,
        }
    }

    fn is_allowed(&self, ip: &IpAddr) -> bool {
        let Ok(mut map) = self.attempts.lock() else {
            return true;
        };
        let now = Instant::now();
        map.retain(|_, (_, time)| now.duration_since(*time) < self.lockout);

        if let Some((count, time)) = map.get(ip) {
            return *count < self.max_attempts || now.duration_since(*time) >= self.lockout;
        }
        true
    }

    fn record_failure(&self, ip: IpAddr) {
        let Ok(mut map) = self.attempts.lock() else {
            return;
        };
        let now = Instant::now();
        let entry = map.entry(ip).or_insert((0, now));
        if now.duration_since(entry.1) > self.window {
            entry.0 = 1;
            entry.1 = now;
        } else {
            entry.0 += 1;
            entry.1 = now;
        }
    }

    fn record_success(&self, ip: &IpAddr) {
        let Ok(mut map) = self.attempts.lock() else {
            return;
        };
        map.remove(ip);
    }
}

#[must_use]
pub fn is_loopback_bind(bind_address: &str) -> bool {
    if let Ok(sock) = bind_address.parse::<SocketAddr>() {
        return sock.ip().is_loopback();
    }
    let host = bind_address
        .rsplit_once(':')
        .map_or(bind_address, |(h, _)| h)
        .trim_matches(['[', ']']);
    host.eq_ignore_ascii_case("localhost") || host == "127.0.0.1" || host == "::1"
}

pub fn validate_transport_policy(
    config: &AgentConfig,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let has_cert = config
        .tls_cert
        .as_deref()
        .is_some_and(|s| !s.trim().is_empty());
    let has_key = config
        .tls_key
        .as_deref()
        .is_some_and(|s| !s.trim().is_empty());

    if has_cert != has_key {
        return Err("tls_cert and tls_key must both be provided together".into());
    }

    let loopback = is_loopback_bind(&config.bind_address);

    // A reverse tunnel does not encrypt traffic arriving on the local listener.
    if !has_cert && !loopback && !config.allow_insecure_ws {
        return Err(format!(
            "refusing to bind unencrypted WebSocket listener on non-loopback address '{}'; configure --tls-cert and --tls-key or pass --allow-insecure-ws explicitly",
            config.bind_address
        )
        .into());
    }

    Ok(())
}

pub fn build_tls_acceptor(
    cert_path: &str,
    key_path: &str,
) -> Result<TlsAcceptor, Box<dyn std::error::Error + Send + Sync>> {
    let certs: Vec<CertificateDer<'static>> =
        CertificateDer::pem_file_iter(cert_path)?.collect::<Result<Vec<_>, _>>()?;
    if certs.is_empty() {
        return Err(format!("no TLS certificates found in '{cert_path}'").into());
    }
    let key = PrivateKeyDer::from_pem_file(key_path)?;

    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let server_config = rustls::ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()?
        .with_no_client_auth()
        .with_single_cert(certs, key)?;

    Ok(TlsAcceptor::from(Arc::new(server_config)))
}

#[must_use]
pub fn hardened_ws_config() -> WebSocketConfig {
    let mut cfg = WebSocketConfig::default();
    cfg.max_message_size = Some(MAX_MESSAGE_LEN);
    cfg.max_frame_size = Some(MAX_MESSAGE_LEN);
    cfg
}

/// Upper bound on how long the transport (TLS and/or WebSocket) handshake may
/// take before the peer is dropped.
///
/// A client that opens a TCP connection and then stalls mid-handshake would
/// otherwise pin a spawned task and socket indefinitely, which is a cheap
/// resource-exhaustion vector against a small VPS.
const WEB_HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);

/// Result of a deadline-bounded transport handshake.
enum HandshakeOutcome<T> {
    /// Handshake succeeded and the stream is ready to serve.
    Ready(T),
    /// The peer did not finish the handshake within [`WEB_HANDSHAKE_TIMEOUT`].
    /// This is a routine, expected outcome (silent or very slow peer), not a
    /// failure of the agent, so callers close the connection quietly.
    TimedOut,
    /// The handshake failed with a real transport error.
    Failed(String),
}

/// Runs `handshake` under [`WEB_HANDSHAKE_TIMEOUT`], folding the timeout case
/// into [`HandshakeOutcome::TimedOut`] so callers never treat it as an error.
///
/// The error type is generic because the two handshake stages disagree: TLS
/// yields [`std::io::Error`] while tungstenite yields its own error. Both are
/// only ever rendered into a log line here, so the concrete type is erased.
async fn handshake_with_deadline<T, E, F>(handshake: F) -> HandshakeOutcome<T>
where
    F: Future<Output = Result<T, E>>,
    E: std::fmt::Display,
{
    match tokio::time::timeout(WEB_HANDSHAKE_TIMEOUT, handshake).await {
        Ok(Ok(stream)) => HandshakeOutcome::Ready(stream),
        Ok(Err(e)) => HandshakeOutcome::Failed(e.to_string()),
        Err(_) => HandshakeOutcome::TimedOut,
    }
}

pub struct Server {
    config: Arc<AgentConfig>,
    tokens: Arc<TokenManager>,
    core: Arc<KairoCore>,
    pty: Arc<PtyManager>,
    gpu: Arc<GpuManager>,
    media: Arc<MediaManager>,
    notification: Arc<NotificationManager>,
    limiter: Arc<RateLimiter>,
}

impl Server {
    #[must_use]
    pub fn new(mut config: AgentConfig) -> Self {
        if !config.no_auth {
            config.auth_token = config.resolved_auth_token();
        }
        let tokens_state_path = Path::new(&config.data_dir)
            .join("state")
            .join("tokens.json");
        let tokens = Arc::new(TokenManager::with_state_path(
            config.auth_token.clone(),
            config.no_auth,
            tokens_state_path,
        ));
        let config = Arc::new(config);

        // One core per agent process: sessions share the managed userspace,
        // package registry and service supervisor instead of rebuilding them
        // per connection.
        let profile = kairo_discovery::discover();
        let bridge = Arc::new(PlatformBridge::from_profile(&profile));
        let core = Arc::new(KairoCore::new(
            bridge,
            profile,
            CoreConfig {
                data_dir: config.data_dir.clone(),
                audit_capacity: 1000,
            },
        ));

        Self {
            config,
            tokens,
            core,
            pty: Arc::new(PtyManager::new()),
            gpu: Arc::new(GpuManager::new()),
            media: Arc::new(MediaManager::new()),
            notification: Arc::new(NotificationManager::new()),
            limiter: Arc::new(RateLimiter::new(
                5,
                Duration::from_secs(60),
                Duration::from_secs(300),
            )),
        }
    }

    #[must_use]
    pub fn token_manager(&self) -> Arc<TokenManager> {
        Arc::clone(&self.tokens)
    }

    pub async fn run(self) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        validate_transport_policy(&self.config)?;

        let tls_acceptor = match (
            self.config
                .tls_cert
                .as_deref()
                .filter(|s| !s.trim().is_empty()),
            self.config
                .tls_key
                .as_deref()
                .filter(|s| !s.trim().is_empty()),
        ) {
            (Some(cert), Some(key)) => Some(build_tls_acceptor(cert, key)?),
            _ => None,
        };

        let listener = TcpListener::bind(&self.config.bind_address).await?;
        // Log authentication state only; credentials must never enter startup logs.
        info!(
            bind = %self.config.bind_address,
            data_dir = %self.config.data_dir,
            agent_id = %self.config.agent_id,
            auth_configured = self.tokens.requires_auth(),
            tls_enabled = tls_acceptor.is_some(),
            "kairo-agent listener started"
        );

        let (tunnel_stream_tx, mut tunnel_stream_rx) =
            tokio::sync::mpsc::channel::<VirtualStream>(32);

        // Persisted managed services flagged for autostart come up with the
        // agent, before any client connects.
        if let Err(e) = self.core.services().start_autostart_services().await {
            warn!(error = %e, "managed service autostart failed");
        }

        if let Some(tunnel_url) = &self.config.tunnel_url {
            let token = self
                .config
                .tunnel_token
                .clone()
                .or_else(|| self.config.auth_token.clone())
                .unwrap_or_default();
            let hostname =
                sysinfo::System::host_name().unwrap_or_else(|| "kairo-agent".to_string());
            let tunnel_cfg = TunnelConfig {
                relay_url: tunnel_url.clone(),
                agent_id: self.config.agent_id.to_string(),
                auth_token: token,
                hostname,
                keepalive_interval: Duration::from_secs(15),
            };
            let stream_sender = tunnel_stream_tx.clone();
            tokio::spawn(async move {
                let client = ReverseTunnelClient::new(tunnel_cfg);
                loop {
                    info!("starting reverse tunnel to relay");
                    if let Err(e) = client.run(stream_sender.clone()).await {
                        warn!("reverse tunnel connection ended: {e}, reconnecting in 5s");
                        tokio::time::sleep(Duration::from_secs(5)).await;
                    }
                }
            });
        }

        loop {
            tokio::select! {
                accept_res = listener.accept() => {
                    let (tcp_stream, peer_addr) = match accept_res {
                        Ok(res) => res,
                        Err(e) => {
                            warn!(error = %e, "failed to accept tcp connection");
                            continue;
                        }
                    };

                    if !self.limiter.is_allowed(&peer_addr.ip()) {
                        warn!(peer = %peer_addr, "dropping connection from rate-limited peer");
                        continue;
                    }

                    info!(peer = %peer_addr, "accepted tcp connection");

                    let config = Arc::clone(&self.config);
                    let tokens = Arc::clone(&self.tokens);
                    let core = Arc::clone(&self.core);
                    let pty = Arc::clone(&self.pty);
                    let app = Arc::new(AppManager::from_preference(config.gui_backend));
                    let gpu = Arc::clone(&self.gpu);
                    let media = Arc::clone(&self.media);
                    let notification = Arc::clone(&self.notification);
                    let limiter = Arc::clone(&self.limiter);
                    let tls_acceptor = tls_acceptor.clone();
                    tokio::spawn(async move {
                        let ws_cfg = hardened_ws_config();
                        let mut session = Session::with_core_and_tokens(
                            config,
                            tokens,
                            core,
                            pty,
                            app,
                            gpu,
                            media,
                            notification,
                        );

                        let session_res = if let Some(acceptor) = tls_acceptor {
                            let tls_stream = match handshake_with_deadline(acceptor.accept(tcp_stream)).await {
                                HandshakeOutcome::Ready(s) => s,
                                HandshakeOutcome::TimedOut => {
                                    debug!(peer = %peer_addr, "tls handshake timed out, closing connection");
                                    return;
                                }
                                HandshakeOutcome::Failed(e) => {
                                    warn!(peer = %peer_addr, error = %e, "tls handshake failed");
                                    return;
                                }
                            };
                            let ws_stream = match handshake_with_deadline(accept_async_with_config(tls_stream, Some(ws_cfg))).await {
                                HandshakeOutcome::Ready(ws) => ws,
                                HandshakeOutcome::TimedOut => {
                                    debug!(peer = %peer_addr, "wss websocket handshake timed out, closing connection");
                                    return;
                                }
                                HandshakeOutcome::Failed(e) => {
                                    warn!(peer = %peer_addr, error = %e, "wss websocket handshake failed");
                                    return;
                                }
                            };
                            info!(peer = %peer_addr, "wss connection established");
                            session.run(ws_stream).await
                        } else {
                            let ws_stream = match handshake_with_deadline(accept_async_with_config(tcp_stream, Some(ws_cfg))).await {
                                HandshakeOutcome::Ready(ws) => ws,
                                HandshakeOutcome::TimedOut => {
                                    debug!(peer = %peer_addr, "websocket handshake timed out, closing connection");
                                    return;
                                }
                                HandshakeOutcome::Failed(e) => {
                                    warn!(peer = %peer_addr, error = %e, "websocket handshake failed");
                                    return;
                                }
                            };
                            info!(peer = %peer_addr, "websocket connection established");
                            session.run(ws_stream).await
                        };

                        match session_res {
                            Ok(()) => {
                                limiter.record_success(&peer_addr.ip());
                            }
                            Err(e) => {
                                if matches!(e, SessionError::AuthenticationFailed) {
                                    limiter.record_failure(peer_addr.ip());
                                }
                                error!(
                                    peer = %peer_addr,
                                    session_id = %session.session_id(),
                                    state = ?session.state(),
                                    classification = e.classification(),
                                    error = %e,
                                    "session ended with error"
                                );
                            }
                        }
                    });
                }
                Some(vstream) = tunnel_stream_rx.recv() => {
                    info!(stream_id = vstream.stream_id, "accepted virtual tunnel stream");
                    let config = Arc::clone(&self.config);
                    let tokens = Arc::clone(&self.tokens);
                    let core = Arc::clone(&self.core);
                    let pty = Arc::clone(&self.pty);
                    let app = Arc::new(AppManager::from_preference(config.gui_backend));
                    let gpu = Arc::clone(&self.gpu);
                    let media = Arc::clone(&self.media);
                    let notification = Arc::clone(&self.notification);

                    tokio::spawn(async move {
                        let (v_sender, mut v_rx) = vstream.split();
                        let (client_duplex, server_duplex) = tokio::io::duplex(64 * 1024);
                        let (mut duplex_read, mut duplex_write) = tokio::io::split(client_duplex);

                        let pipe_to_vstream = tokio::spawn(async move {
                            use tokio::io::AsyncReadExt;
                            let mut buf = vec![0u8; 16384];
                            loop {
                                match duplex_read.read(&mut buf).await {
                                    Ok(0) => break,
                                    Ok(n) => {
                                        if v_sender.send(bytes::Bytes::copy_from_slice(&buf[..n])).await.is_err() {
                                            break;
                                        }
                                    }
                                    Err(_) => break,
                                }
                            }
                            let _ = v_sender.close().await;
                        });

                        let pipe_from_vstream = tokio::spawn(async move {
                            use tokio::io::AsyncWriteExt;
                            while let Some(chunk) = v_rx.recv().await {
                                if duplex_write.write_all(&chunk).await.is_err() {
                                    break;
                                }
                            }
                        });

                        let ws_stream = match accept_async_with_config(server_duplex, Some(hardened_ws_config())).await {
                            Ok(ws) => ws,
                            Err(e) => {
                                warn!(error = %e, "tunnel virtual stream websocket handshake failed");
                                pipe_to_vstream.abort();
                                pipe_from_vstream.abort();
                                return;
                            }
                        };

                        let mut session = Session::with_core_and_tokens(
                            config,
                            tokens,
                            core,
                            pty,
                            app,
                            gpu,
                            media,
                            notification,
                        );
                        let _ = session.run(ws_stream).await;
                        pipe_to_vstream.abort();
                        pipe_from_vstream.abort();
                    });
                }
                _ = tokio::signal::ctrl_c() => {
                    info!("received shutdown signal, shutting down kairo-agent listener");
                    break;
                }
            }
        }

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn non_loopback_plain_ws_is_rejected_by_default() {
        let cfg = AgentConfig {
            bind_address: "0.0.0.0:9600".to_string(),
            ..Default::default()
        };
        assert!(validate_transport_policy(&cfg).is_err());

        let allowed = AgentConfig {
            bind_address: "0.0.0.0:9600".to_string(),
            allow_insecure_ws: true,
            ..Default::default()
        };
        assert!(validate_transport_policy(&allowed).is_ok());

        let loopback = AgentConfig {
            bind_address: "127.0.0.1:9600".to_string(),
            ..Default::default()
        };
        assert!(validate_transport_policy(&loopback).is_ok());
    }

    #[test]
    fn partial_tls_config_is_rejected() {
        let cfg = AgentConfig {
            bind_address: "127.0.0.1:9600".to_string(),
            tls_cert: Some("/tmp/cert.pem".to_string()),
            tls_key: None,
            ..Default::default()
        };
        assert!(validate_transport_policy(&cfg).is_err());
    }

    #[test]
    fn tunnel_does_not_exempt_non_loopback_listeners_from_tls() {
        for bind_address in [
            "0.0.0.0:9600",
            "192.0.2.1:9600",
            "[::]:9600",
            "[2001:db8::1]:9600",
        ] {
            let mut cfg = AgentConfig {
                bind_address: bind_address.to_string(),
                tunnel_url: Some("wss://relay.example.test".to_string()),
                ..Default::default()
            };
            assert!(validate_transport_policy(&cfg).is_err(), "{bind_address}");
            cfg.allow_insecure_ws = true;
            assert!(validate_transport_policy(&cfg).is_ok(), "{bind_address}");
            cfg.allow_insecure_ws = false;
            cfg.tls_cert = Some("cert.pem".to_string());
            cfg.tls_key = Some("key.pem".to_string());
            assert!(validate_transport_policy(&cfg).is_ok(), "{bind_address}");
        }
        for bind_address in [
            "127.0.0.1:9600",
            "127.0.0.2:9600",
            "[::1]:9600",
            "localhost:9600",
        ] {
            let cfg = AgentConfig {
                bind_address: bind_address.to_string(),
                tunnel_url: Some("wss://relay.example.test".to_string()),
                ..Default::default()
            };
            assert!(validate_transport_policy(&cfg).is_ok(), "{bind_address}");
        }
    }
}
