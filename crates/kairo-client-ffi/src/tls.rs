use std::sync::Arc;
use std::time::Duration;

use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{ClientConfig, DigitallySignedStruct, RootCertStore, SignatureScheme};
use sha2::{Digest, Sha256};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::TcpStream;
use tokio_rustls::TlsConnector;
use tokio_tungstenite::tungstenite::Message as WsMessage;
use tokio_tungstenite::{WebSocketStream, client_async};

use crate::error::FfiError;
use crate::types::{FfiTlsProbeInfo, FfiTlsTrustMode};

pub trait AsyncRw: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> AsyncRw for T {}
pub type BoxedWsStream = WebSocketStream<Box<dyn AsyncRw>>;

#[must_use]
pub fn normalize_sha256_hex(input: &str) -> String {
    input
        .chars()
        .filter(|c| c.is_ascii_hexdigit())
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

#[must_use]
pub fn cert_sha256_hex(cert: &CertificateDer<'_>) -> String {
    let digest = Sha256::digest(cert.as_ref());
    let mut hex = String::with_capacity(64);
    for byte in digest {
        use std::fmt::Write;
        let _ = write!(hex, "{byte:02x}");
    }
    hex
}

#[derive(Debug)]
struct PinnedCertVerifier {
    expected_sha256_hex: String,
    provider: Arc<rustls::crypto::CryptoProvider>,
}

impl ServerCertVerifier for PinnedCertVerifier {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        let actual = cert_sha256_hex(end_entity);
        if actual.len() == self.expected_sha256_hex.len()
            && actual
                .as_bytes()
                .iter()
                .zip(self.expected_sha256_hex.as_bytes())
                .fold(0u8, |acc, (a, b)| acc | (a ^ b))
                == 0
        {
            Ok(ServerCertVerified::assertion())
        } else {
            Err(rustls::Error::General(format!(
                "pinned TLS certificate SHA-256 mismatch: expected {}, got {}",
                self.expected_sha256_hex, actual
            )))
        }
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(
            message,
            cert,
            dss,
            &self.provider.signature_verification_algorithms,
        )
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(
            message,
            cert,
            dss,
            &self.provider.signature_verification_algorithms,
        )
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.provider
            .signature_verification_algorithms
            .supported_schemes()
    }
}

#[derive(Debug)]
struct ProbeCertCapturer {
    provider: Arc<rustls::crypto::CryptoProvider>,
    captured_sha256: std::sync::Mutex<Option<String>>,
}

impl ServerCertVerifier for ProbeCertCapturer {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        if let Ok(mut lock) = self.captured_sha256.lock() {
            *lock = Some(cert_sha256_hex(end_entity));
        }
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(
            message,
            cert,
            dss,
            &self.provider.signature_verification_algorithms,
        )
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(
            message,
            cert,
            dss,
            &self.provider.signature_verification_algorithms,
        )
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.provider
            .signature_verification_algorithms
            .supported_schemes()
    }
}

fn parse_ws_url(url: &str) -> Result<(bool, String, u16), FfiError> {
    if let Some(rest) = url.strip_prefix("wss://") {
        let host_port = rest.split('/').next().unwrap_or(rest);
        let (host, port) = split_host_port(host_port, 443)?;
        Ok((true, host, port))
    } else if let Some(rest) = url.strip_prefix("ws://") {
        let host_port = rest.split('/').next().unwrap_or(rest);
        let (host, port) = split_host_port(host_port, 80)?;
        Ok((false, host, port))
    } else {
        Err(FfiError::InvalidConfig {
            msg: format!("unsupported WebSocket URL scheme: {url}"),
        })
    }
}

fn split_host_port(host_port: &str, default_port: u16) -> Result<(String, u16), FfiError> {
    if host_port.starts_with('[') {
        if let Some(end) = host_port.find(']') {
            let host = &host_port[1..end];
            let port = if let Some(port_part) = host_port[end + 1..].strip_prefix(':') {
                port_part
                    .parse::<u16>()
                    .map_err(|_| FfiError::InvalidConfig {
                        msg: format!("invalid port in '{host_port}'"),
                    })?
            } else {
                default_port
            };
            return Ok((host.to_string(), port));
        }
        return Err(FfiError::InvalidConfig {
            msg: format!("malformed IPv6 host in '{host_port}'"),
        });
    }

    if let Some((h, p)) = host_port.rsplit_once(':') {
        let port = p.parse::<u16>().map_err(|_| FfiError::InvalidConfig {
            msg: format!("invalid port in '{host_port}'"),
        })?;
        Ok((h.to_string(), port))
    } else {
        Ok((host_port.to_string(), default_port))
    }
}

fn is_loopback_host(host: &str) -> bool {
    host.eq_ignore_ascii_case("localhost") || host == "127.0.0.1" || host == "::1"
}

fn build_tls_config(trust_mode: &FfiTlsTrustMode) -> Result<Arc<ClientConfig>, FfiError> {
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let cfg = match trust_mode {
        FfiTlsTrustMode::SystemRoots | FfiTlsTrustMode::AllowInsecurePlaintext => {
            let roots = RootCertStore {
                roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
            };
            ClientConfig::builder_with_provider(provider)
                .with_safe_default_protocol_versions()
                .map_err(|e| FfiError::TlsVerificationFailed { msg: e.to_string() })?
                .with_root_certificates(roots)
                .with_no_client_auth()
        }
        FfiTlsTrustMode::CustomCaPem { pem } => {
            let mut roots = RootCertStore::empty();
            let mut count = 0usize;
            for item in CertificateDer::pem_slice_iter(pem.as_bytes()) {
                let cert = item.map_err(|e| FfiError::InvalidConfig {
                    msg: format!("invalid CA PEM: {e}"),
                })?;
                roots.add(cert).map_err(|e| FfiError::InvalidConfig {
                    msg: format!("cannot add CA cert: {e}"),
                })?;
                count += 1;
            }
            if count == 0 {
                return Err(FfiError::InvalidConfig {
                    msg: "custom CA PEM contains no certificates".to_string(),
                });
            }
            ClientConfig::builder_with_provider(provider)
                .with_safe_default_protocol_versions()
                .map_err(|e| FfiError::TlsVerificationFailed { msg: e.to_string() })?
                .with_root_certificates(roots)
                .with_no_client_auth()
        }
        FfiTlsTrustMode::PinnedSha256 { sha256_hex } => {
            let normalized = normalize_sha256_hex(sha256_hex);
            if normalized.len() != 64 {
                return Err(FfiError::InvalidConfig {
                    msg: "pinned SHA-256 fingerprint must be 64 hex characters".to_string(),
                });
            }
            let verifier = Arc::new(PinnedCertVerifier {
                expected_sha256_hex: normalized,
                provider: Arc::clone(&provider),
            });
            ClientConfig::builder_with_provider(provider)
                .with_safe_default_protocol_versions()
                .map_err(|e| FfiError::TlsVerificationFailed { msg: e.to_string() })?
                .dangerous()
                .with_custom_certificate_verifier(verifier)
                .with_no_client_auth()
        }
    };

    Ok(Arc::new(cfg))
}

pub async fn connect_websocket(
    url: &str,
    trust_mode: &FfiTlsTrustMode,
    timeout: Duration,
) -> Result<BoxedWsStream, FfiError> {
    let (use_tls, host, port) = parse_ws_url(url)?;

    if !use_tls
        && !matches!(trust_mode, FfiTlsTrustMode::AllowInsecurePlaintext)
        && !is_loopback_host(&host)
    {
        return Err(FfiError::TlsVerificationFailed {
            msg: format!(
                "refusing plaintext ws:// connection to non-loopback host '{host}'; use wss:// or explicitly enable AllowInsecurePlaintext"
            ),
        });
    }

    let addr = format!("{host}:{port}");
    let tcp = tokio::time::timeout(timeout, TcpStream::connect(&addr))
        .await
        .map_err(|_| FfiError::Timeout {
            msg: format!("TCP connect to {addr} timed out"),
        })?
        .map_err(|e| FfiError::ConnectionFailed {
            msg: format!("TCP connect to {addr} failed: {e}"),
        })?;
    let _ = tcp.set_nodelay(true);

    if use_tls {
        let tls_cfg = build_tls_config(trust_mode)?;
        let connector = TlsConnector::from(tls_cfg);
        let server_name =
            ServerName::try_from(host.clone()).map_err(|e| FfiError::InvalidConfig {
                msg: format!("invalid TLS server name '{host}': {e}"),
            })?;
        let tls_stream = tokio::time::timeout(timeout, connector.connect(server_name, tcp))
            .await
            .map_err(|_| FfiError::Timeout {
                msg: format!("TLS handshake with {addr} timed out"),
            })?
            .map_err(|e| FfiError::TlsVerificationFailed {
                msg: format!("TLS handshake failed: {e}"),
            })?;
        let boxed: Box<dyn AsyncRw> = Box::new(tls_stream);
        let (ws, _) = client_async(url, boxed)
            .await
            .map_err(|e| FfiError::ConnectionFailed {
                msg: format!("WebSocket upgrade failed: {e}"),
            })?;
        Ok(ws)
    } else {
        let boxed: Box<dyn AsyncRw> = Box::new(tcp);
        let (ws, _) = client_async(url, boxed)
            .await
            .map_err(|e| FfiError::ConnectionFailed {
                msg: format!("WebSocket upgrade failed: {e}"),
            })?;
        Ok(ws)
    }
}

pub async fn probe_tls_certificate(
    host: &str,
    port: u16,
    timeout: Duration,
) -> Result<FfiTlsProbeInfo, FfiError> {
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let capturer = Arc::new(ProbeCertCapturer {
        provider: Arc::clone(&provider),
        captured_sha256: std::sync::Mutex::new(None),
    });
    let cfg = ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|e| FfiError::TlsVerificationFailed { msg: e.to_string() })?
        .dangerous()
        .with_custom_certificate_verifier(Arc::clone(&capturer) as Arc<dyn ServerCertVerifier>)
        .with_no_client_auth();

    let addr = format!("{host}:{port}");
    let tcp = tokio::time::timeout(timeout, TcpStream::connect(&addr))
        .await
        .map_err(|_| FfiError::Timeout {
            msg: format!("TCP connect to {addr} timed out"),
        })?
        .map_err(|e| FfiError::ConnectionFailed {
            msg: format!("TCP connect to {addr} failed: {e}"),
        })?;

    let server_name =
        ServerName::try_from(host.to_string()).map_err(|e| FfiError::InvalidConfig {
            msg: format!("invalid TLS host '{host}': {e}"),
        })?;
    let connector = TlsConnector::from(Arc::new(cfg));
    let _tls = tokio::time::timeout(timeout, connector.connect(server_name, tcp))
        .await
        .map_err(|_| FfiError::Timeout {
            msg: format!("TLS probe to {addr} timed out"),
        })?
        .map_err(|e| FfiError::TlsVerificationFailed {
            msg: format!("TLS probe failed: {e}"),
        })?;

    let sha256_hex = capturer
        .captured_sha256
        .lock()
        .ok()
        .and_then(|g| g.clone())
        .ok_or_else(|| FfiError::TlsVerificationFailed {
            msg: "server presented no TLS certificate".to_string(),
        })?;

    Ok(FfiTlsProbeInfo {
        host: host.to_string(),
        port,
        sha256_hex,
        common_names: vec![host.to_string()],
    })
}

pub fn ws_binary(bytes: bytes::Bytes) -> WsMessage {
    WsMessage::Binary(bytes)
}
