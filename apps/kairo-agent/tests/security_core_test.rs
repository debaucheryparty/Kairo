#![allow(clippy::expect_used)]

use std::sync::{Arc, Mutex};
use std::time::Duration;

use bytes::Bytes;
use futures_util::{SinkExt, StreamExt};
use kairo_agent::server::{Server, hardened_ws_config};
use kairo_agent::{AgentConfig, Session, TokenManager};
use kairo_bridge::PlatformBridge;
use kairo_common::KairoId;
use kairo_core::{CoreConfig, KairoCore};
use kairo_protocol::v1::{
    AuthIssueTokenRequest, AuthIssueTokenResponse, AuthRevokeTokenRequest, AuthRevokeTokenResponse,
    CoreAuditListRequest, CoreAuditListResponse, CoreConfigRequest, CoreConfigResponse,
    CoreManagedPackagesRequest, CoreManagedPackagesResponse, CoreManagedServicesRequest,
    CoreManagedServicesResponse, CoreStatusRequest, CoreStatusResponse, DeleteFileRequest,
    DeleteFileResponse, ErrorCode, FsTarget, HandshakeAck, HandshakeInit, KairoError,
    ReadFileRequest, WriteFileRequest,
};
use kairo_protocol::{KairoMessage, MessageKind, Opcode};
use prost::Message as ProstMessage;
use rustls_pki_types::CertificateDer;
use rustls_pki_types::pem::PemObject;
use tempfile::TempDir;
use tokio::net::{TcpListener, TcpStream};
use tokio::time::timeout;
use tokio_tungstenite::tungstenite::Message as WsMessage;
use tokio_tungstenite::{accept_async_with_config, connect_async};
use tracing::instrument::WithSubscriber;

async fn recv_msg<S>(ws: &mut tokio_tungstenite::WebSocketStream<S>) -> KairoMessage
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
{
    let raw = timeout(Duration::from_secs(5), ws.next())
        .await
        .expect("ws recv timeout")
        .expect("ws stream item")
        .expect("ws message");
    match raw {
        WsMessage::Binary(b) => KairoMessage::decode(b).expect("decode kairo message"),
        other => panic!("expected binary frame, got {other:?}"),
    }
}

async fn send_req<S, M: ProstMessage>(
    ws: &mut tokio_tungstenite::WebSocketStream<S>,
    opcode: Opcode,
    request_id: u64,
    req: &M,
) -> KairoMessage
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
{
    let mut buf = Vec::new();
    req.encode(&mut buf).expect("encode req");
    let msg = KairoMessage::with_opcode(MessageKind::Request, opcode, request_id, Bytes::from(buf));
    ws.send(WsMessage::Binary(msg.encode().expect("encode msg")))
        .await
        .expect("send request");
    recv_msg(ws).await
}

async fn handshake<S>(ws: &mut tokio_tungstenite::WebSocketStream<S>, token: &str) -> HandshakeAck
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
{
    let init = HandshakeInit {
        protocol_version: 1,
        client_id: "security-test-client".to_string(),
        auth_token: token.to_string(),
        ..Default::default()
    };
    let mut buf = Vec::new();
    init.encode(&mut buf).expect("encode init");
    let msg = KairoMessage::new(MessageKind::HandshakeInit, 1, Bytes::from(buf));
    ws.send(WsMessage::Binary(msg.encode().expect("encode init msg")))
        .await
        .expect("send init");

    let ack_msg = recv_msg(ws).await;
    assert_eq!(ack_msg.kind, MessageKind::HandshakeAck);
    HandshakeAck::decode(ack_msg.payload).expect("decode ack")
}

fn make_shared_core(data_dir: &str) -> Arc<KairoCore> {
    let profile = kairo_discovery::discover();
    let bridge = Arc::new(PlatformBridge::from_profile(&profile));
    Arc::new(KairoCore::new(
        bridge,
        profile,
        CoreConfig {
            data_dir: data_dir.to_string(),
            audit_capacity: 200,
        },
    ))
}

#[cfg(unix)]
#[tokio::test]
async fn test_ws_symlink_escape_and_scoped_delete_enforced() {
    let temp = TempDir::new().expect("tempdir");
    let outside = TempDir::new().expect("outside tempdir");
    std::fs::write(outside.path().join("host-secret.txt"), b"secret").expect("write outside");

    // Put symlink in both session root and managed root pointing outside
    std::os::unix::fs::symlink(outside.path(), temp.path().join("escape_sess")).expect("symlink");
    let managed_dir = temp.path().join("managed");
    std::fs::create_dir_all(&managed_dir).expect("create managed");
    std::os::unix::fs::symlink(outside.path(), managed_dir.join("escape_managed"))
        .expect("symlink");

    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    let config = Arc::new(AgentConfig {
        bind_address: addr.to_string(),
        data_dir: temp.path().to_string_lossy().to_string(),
        agent_id: KairoId::new(),
        no_auth: true,
        ..Default::default()
    });
    let core = make_shared_core(&config.data_dir);

    let server_handle = tokio::spawn(async move {
        let (stream, _) = listener.accept().await.expect("accept");
        let ws = accept_async_with_config(stream, Some(hardened_ws_config()))
            .await
            .expect("ws accept");
        let mut session = Session::with_core(
            config,
            core,
            Arc::new(kairo_agent::PtyManager::new()),
            Arc::new(kairo_agent::AppManager::new()),
            Arc::new(kairo_agent::GpuManager::new()),
            Arc::new(kairo_agent::MediaManager::new()),
            Arc::new(kairo_agent::NotificationManager::new()),
        );
        session.run(ws).await
    });

    let (mut ws, _) = connect_async(format!("ws://{addr}"))
        .await
        .expect("connect");
    let ack = handshake(&mut ws, "").await;
    assert!(ack.authenticated);

    // 1. Symlink escape in Session scope rejected
    let sess_err_msg = send_req(
        &mut ws,
        Opcode::FsReadFile,
        2,
        &ReadFileRequest {
            path: "escape_sess/host-secret.txt".to_string(),
            offset: 0,
            length: 0,
            target: FsTarget::Session as i32,
        },
    )
    .await;
    assert_eq!(sess_err_msg.kind, MessageKind::Error);
    let sess_err = KairoError::decode(sess_err_msg.payload).expect("decode err");
    assert_eq!(sess_err.code, ErrorCode::PermissionDenied as i32);

    // 2. Symlink escape in Managed scope rejected
    let managed_err_msg = send_req(
        &mut ws,
        Opcode::FsReadFile,
        3,
        &ReadFileRequest {
            path: "escape_managed/host-secret.txt".to_string(),
            offset: 0,
            length: 0,
            target: FsTarget::Managed as i32,
        },
    )
    .await;
    assert_eq!(managed_err_msg.kind, MessageKind::Error);
    let managed_err = KairoError::decode(managed_err_msg.payload).expect("decode err");
    assert_eq!(managed_err.code, ErrorCode::PermissionDenied as i32);

    // 3. Normal write + delete in Managed scope succeeds
    let write_msg = send_req(
        &mut ws,
        Opcode::FsWriteFile,
        4,
        &WriteFileRequest {
            path: "app/note.txt".to_string(),
            content: b"managed file".to_vec(),
            expected_revision: String::new(),
            target: FsTarget::Managed as i32,
        },
    )
    .await;
    assert_eq!(write_msg.kind, MessageKind::Response);
    assert!(managed_dir.join("app/note.txt").exists());

    let del_msg = send_req(
        &mut ws,
        Opcode::FsDelete,
        5,
        &DeleteFileRequest {
            path: "app/note.txt".to_string(),
            target: FsTarget::Managed as i32,
        },
    )
    .await;
    assert_eq!(del_msg.kind, MessageKind::Response);
    let del_resp = DeleteFileResponse::decode(del_msg.payload).expect("decode del");
    assert!(del_resp.success);
    assert!(!managed_dir.join("app/note.txt").exists());

    ws.close(None).await.expect("close");
    let _ = server_handle.await;
}

#[tokio::test]
async fn test_token_lifecycle_and_core_rpcs_over_ws() {
    let temp = TempDir::new().expect("tempdir");
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");

    let config = Arc::new(AgentConfig {
        bind_address: addr.to_string(),
        data_dir: temp.path().to_string_lossy().to_string(),
        agent_id: KairoId::new(),
        auth_token: Some("bootstrap-secret-token".to_string()),
        ..Default::default()
    });
    let token_state = temp.path().join("state/tokens.json");
    let tokens = Arc::new(TokenManager::with_state_path(
        config.auth_token.clone(),
        false,
        token_state.clone(),
    ));
    let core = make_shared_core(&config.data_dir);

    let tokens_srv = Arc::clone(&tokens);
    let core_srv = Arc::clone(&core);
    let cfg_srv = Arc::clone(&config);
    let server_handle = tokio::spawn(async move {
        // Handle 4 sequential client connections
        for connection in 0..4 {
            let tokens = if connection == 3 {
                Arc::new(TokenManager::with_state_path(
                    cfg_srv.auth_token.clone(),
                    false,
                    token_state.clone(),
                ))
            } else {
                Arc::clone(&tokens_srv)
            };
            let (stream, _) = listener.accept().await.expect("accept");
            let ws = accept_async_with_config(stream, Some(hardened_ws_config()))
                .await
                .expect("ws accept");
            let mut session = Session::with_core_and_tokens(
                Arc::clone(&cfg_srv),
                tokens,
                Arc::clone(&core_srv),
                Arc::new(kairo_agent::PtyManager::new()),
                Arc::new(kairo_agent::AppManager::new()),
                Arc::new(kairo_agent::GpuManager::new()),
                Arc::new(kairo_agent::MediaManager::new()),
                Arc::new(kairo_agent::NotificationManager::new()),
            );
            let _ = session.run(ws).await;
        }
    });

    // Connection 1: wrong token rejected
    let (mut ws_bad, _) = connect_async(format!("ws://{addr}"))
        .await
        .expect("connect");
    let ack_bad = handshake(&mut ws_bad, "wrong-token").await;
    assert!(!ack_bad.authenticated);
    let _ = ws_bad.close(None).await;

    // Connection 2: valid bootstrap token -> issue secondary token + call Core* RPCs
    let (mut ws, _) = connect_async(format!("ws://{addr}"))
        .await
        .expect("connect");
    let ack = handshake(&mut ws, "bootstrap-secret-token").await;
    assert!(ack.authenticated);
    assert!(ack.capabilities.contains(&"core.v1".to_string()));
    assert!(ack.capabilities.contains(&"auth.v1".to_string()));

    let issued_msg = send_req(
        &mut ws,
        Opcode::AuthIssueToken,
        10,
        &AuthIssueTokenRequest {
            label: "android-client".to_string(),
            ttl_seconds: 300,
        },
    )
    .await;
    assert_eq!(issued_msg.kind, MessageKind::Response);
    let issued = AuthIssueTokenResponse::decode(issued_msg.payload).expect("decode issue");
    assert!(!issued.token.is_empty());
    assert!(issued.token_id.starts_with("ktk_"));

    let config_doc = serde_json::json!({
        "version": 1,
        "files": [
            { "path": "etc/greeting.txt", "content": "hello kairo os" }
        ],
        "packages": [],
        "services": []
    })
    .to_string();

    let apply_msg = send_req(
        &mut ws,
        Opcode::CoreConfigApply,
        11,
        &CoreConfigRequest {
            document_json: config_doc.clone(),
        },
    )
    .await;
    let apply_resp = CoreConfigResponse::decode(apply_msg.payload).expect("decode apply");
    assert!(apply_resp.success, "apply failed: {}", apply_resp.message);

    let drift_msg = send_req(
        &mut ws,
        Opcode::CoreConfigDrift,
        12,
        &CoreConfigRequest {
            document_json: config_doc,
        },
    )
    .await;
    let drift_resp = CoreConfigResponse::decode(drift_msg.payload).expect("decode drift");
    assert!(
        drift_resp.success,
        "expected zero drift: {}",
        drift_resp.message
    );

    let status_msg = send_req(&mut ws, Opcode::CoreStatus, 13, &CoreStatusRequest {}).await;
    let status = CoreStatusResponse::decode(status_msg.payload).expect("decode status");
    assert!(status.userspace_initialized);
    assert!(!status.config_applied_version.is_empty());

    let pkgs_msg = send_req(
        &mut ws,
        Opcode::CoreManagedPackages,
        14,
        &CoreManagedPackagesRequest {},
    )
    .await;
    let pkgs = CoreManagedPackagesResponse::decode(pkgs_msg.payload).expect("decode pkgs");
    assert_eq!(pkgs.packages_json, "[]");

    let svcs_msg = send_req(
        &mut ws,
        Opcode::CoreManagedServices,
        15,
        &CoreManagedServicesRequest {},
    )
    .await;
    let svcs = CoreManagedServicesResponse::decode(svcs_msg.payload).expect("decode svcs");
    assert_eq!(svcs.services_json, "[]");

    let audit_msg = send_req(
        &mut ws,
        Opcode::CoreAuditList,
        16,
        &CoreAuditListRequest { limit: 20 },
    )
    .await;
    let audit = CoreAuditListResponse::decode(audit_msg.payload).expect("decode audit");
    assert!(audit.events_json.contains("auth.issue_token"));
    assert!(audit.events_json.contains("fs.write"));

    ws.close(None).await.expect("close");

    // Connection 3: authenticate with issued token, revoke it, then verify rejection
    let (mut ws2, _) = connect_async(format!("ws://{addr}"))
        .await
        .expect("connect");
    let ack2 = handshake(&mut ws2, &issued.token).await;
    assert!(ack2.authenticated);

    let revoke_msg = send_req(
        &mut ws2,
        Opcode::AuthRevokeToken,
        20,
        &AuthRevokeTokenRequest {
            token_id: issued.token_id.clone(),
        },
    )
    .await;
    let revoke_resp = AuthRevokeTokenResponse::decode(revoke_msg.payload).expect("decode revoke");
    assert!(revoke_resp.revoked);
    let ended = timeout(Duration::from_secs(5), ws2.next())
        .await
        .expect("revoked connection should terminate");
    assert!(!matches!(ended, Some(Ok(WsMessage::Binary(_)))));

    // Connection 4: a freshly loaded token manager rejects the revoked token
    let (mut ws3, _) = connect_async(format!("ws://{addr}"))
        .await
        .expect("connect");
    let ack3 = handshake(&mut ws3, &issued.token).await;
    assert!(!ack3.authenticated);
    let _ = ws3.close(None).await;

    server_handle.await.expect("server tasks");
}

// Keep the real listener from outliving a failed assertion in its test.
struct AbortServerOnDrop(tokio::task::AbortHandle);

impl Drop for AbortServerOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}

struct CapturedLogWriter(Arc<Mutex<Vec<u8>>>);

impl std::io::Write for CapturedLogWriter {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0
            .lock()
            .map_err(|_| std::io::Error::other("log capture lock poisoned"))?
            .extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn run_openssl(command: &mut std::process::Command) {
    let output = command
        .output()
        .expect("openssl must be installed for TLS security tests");
    assert!(
        output.status.success(),
        "openssl failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

fn tls_client_config(roots: rustls::RootCertStore) -> Arc<rustls::ClientConfig> {
    Arc::new(
        rustls::ClientConfig::builder_with_provider(Arc::new(
            rustls::crypto::ring::default_provider(),
        ))
        .with_safe_default_protocol_versions()
        .expect("TLS protocol versions")
        .with_root_certificates(roots)
        .with_no_client_auth(),
    )
}

async fn connect_wss(
    url: &str,
    config: Arc<rustls::ClientConfig>,
) -> Result<
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<TcpStream>>,
    Box<tokio_tungstenite::tungstenite::Error>,
> {
    let (ws, _) = timeout(
        Duration::from_secs(5),
        tokio_tungstenite::connect_async_tls_with_config(
            url,
            None,
            false,
            Some(tokio_tungstenite::Connector::Rustls(config)),
        ),
    )
    .await
    .expect("WSS connection timeout")
    .map_err(Box::new)?;
    Ok(ws)
}

#[tokio::test]
async fn test_server_run_wss_trust_and_token_revocation() {
    let temp = TempDir::new().expect("tempdir");
    let ca_path = temp.path().join("ca.pem");
    let ca_key_path = temp.path().join("ca-key.pem");
    let cert_path = temp.path().join("cert.pem");
    let key_path = temp.path().join("key.pem");
    let csr_path = temp.path().join("server.csr");
    let extensions_path = temp.path().join("server.ext");
    std::fs::write(
        &extensions_path,
        "subjectAltName=DNS:localhost,IP:127.0.0.1\nbasicConstraints=critical,CA:FALSE\nextendedKeyUsage=serverAuth\n",
    )
    .expect("write certificate extensions");
    run_openssl(
        std::process::Command::new("openssl")
            .args([
                "req",
                "-x509",
                "-newkey",
                "rsa:2048",
                "-nodes",
                "-days",
                "1",
                "-subj",
                "/CN=Kairo Security Test CA",
                "-addext",
                "basicConstraints=critical,CA:TRUE",
                "-keyout",
            ])
            .arg(&ca_key_path)
            .arg("-out")
            .arg(&ca_path),
    );
    run_openssl(
        std::process::Command::new("openssl")
            .args([
                "req",
                "-new",
                "-newkey",
                "rsa:2048",
                "-nodes",
                "-subj",
                "/CN=localhost",
                "-keyout",
            ])
            .arg(&key_path)
            .arg("-out")
            .arg(&csr_path),
    );
    run_openssl(
        std::process::Command::new("openssl")
            .args(["x509", "-req", "-days", "1", "-in"])
            .arg(&csr_path)
            .arg("-CA")
            .arg(&ca_path)
            .arg("-CAkey")
            .arg(&ca_key_path)
            .arg("-CAcreateserial")
            .arg("-extfile")
            .arg(&extensions_path)
            .arg("-out")
            .arg(&cert_path),
    );

    // Reserve a free port, then hand it to the production Server::run listener.
    let reservation = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("reserve port");
    let addr = reservation.local_addr().expect("listener address");
    let server = Server::new(AgentConfig {
        bind_address: addr.to_string(),
        data_dir: temp.path().to_string_lossy().into_owned(),
        auth_token: Some("tls-bootstrap-secret".to_string()),
        tunnel_token: Some("tls-tunnel-secret".to_string()),
        tls_cert: Some(cert_path.to_string_lossy().into_owned()),
        tls_key: Some(key_path.to_string_lossy().into_owned()),
        ..Default::default()
    });
    drop(reservation);
    let logs = Arc::new(Mutex::new(Vec::new()));
    let log_writer = Arc::clone(&logs);
    let subscriber = tracing_subscriber::fmt()
        .with_ansi(false)
        .with_writer(move || CapturedLogWriter(Arc::clone(&log_writer)))
        .finish();
    let server_handle = tokio::spawn(server.run().with_subscriber(subscriber));
    let _abort_on_drop = AbortServerOnDrop(server_handle.abort_handle());
    timeout(Duration::from_secs(5), async {
        loop {
            assert!(
                !server_handle.is_finished(),
                "Server::run stopped before accepting connections"
            );
            match TcpStream::connect(addr).await {
                Ok(stream) => {
                    drop(stream);
                    break;
                }
                Err(error) if error.kind() == std::io::ErrorKind::ConnectionRefused => {
                    tokio::time::sleep(Duration::from_millis(10)).await;
                }
                Err(error) => panic!("listener readiness probe failed: {error}"),
            }
        }
    })
    .await
    .expect("Server::run listener readiness timeout");

    let mut roots = rustls::RootCertStore::empty();
    for cert in CertificateDer::pem_file_iter(&ca_path).expect("read test CA") {
        roots
            .add(cert.expect("parse test CA"))
            .expect("trust test CA");
    }
    let trusted = tls_client_config(roots);
    let url = format!("wss://127.0.0.1:{}", addr.port());

    let untrusted = connect_wss(&url, tls_client_config(rustls::RootCertStore::empty())).await;
    assert!(
        matches!(
            untrusted.as_ref().map_err(AsRef::as_ref),
            Err(tokio_tungstenite::tungstenite::Error::Io(error))
                if matches!(
                    error.get_ref().and_then(|source| source.downcast_ref::<rustls::Error>()),
                    Some(rustls::Error::InvalidCertificate(rustls::CertificateError::UnknownIssuer))
                )
        ),
        "an untrusted CA must fail certificate validation: {untrusted:?}"
    );

    let mut admin = connect_wss(&url, Arc::clone(&trusted))
        .await
        .expect("trusted WSS connect");
    let ack = handshake(&mut admin, "tls-bootstrap-secret").await;
    assert!(ack.authenticated);
    assert!(ack.system_profile.is_some());
    let issued_msg = send_req(
        &mut admin,
        Opcode::AuthIssueToken,
        10,
        &AuthIssueTokenRequest {
            label: "wss-client".to_string(),
            ttl_seconds: 300,
        },
    )
    .await;
    assert_eq!(issued_msg.kind, MessageKind::Response);
    let issued = AuthIssueTokenResponse::decode(issued_msg.payload).expect("issued token");

    let mut client = connect_wss(&url, Arc::clone(&trusted))
        .await
        .expect("issued token WSS connect");
    assert!(handshake(&mut client, &issued.token).await.authenticated);
    let revoke_msg = send_req(
        &mut admin,
        Opcode::AuthRevokeToken,
        11,
        &AuthRevokeTokenRequest {
            token_id: issued.token_id,
        },
    )
    .await;
    assert_eq!(revoke_msg.kind, MessageKind::Response);
    assert!(
        AuthRevokeTokenResponse::decode(revoke_msg.payload)
            .expect("revoke response")
            .revoked
    );
    let ended = timeout(Duration::from_secs(5), client.next())
        .await
        .expect("revoked WSS session must terminate");
    assert!(!matches!(ended, Some(Ok(WsMessage::Binary(_)))));

    let mut revoked = connect_wss(&url, Arc::clone(&trusted))
        .await
        .expect("revoked token TLS still connects");
    assert!(!handshake(&mut revoked, &issued.token).await.authenticated);
    let _ = revoked.close(None).await;
    admin.close(None).await.expect("close admin");
    server_handle.abort();
    assert!(
        server_handle
            .await
            .expect_err("server was cancelled")
            .is_cancelled()
    );
    let output =
        String::from_utf8(logs.lock().expect("captured logs").clone()).expect("UTF-8 log output");
    assert!(output.contains("kairo-agent listener started"));
    for secret in [
        "tls-bootstrap-secret",
        "tls-tunnel-secret",
        issued.token.as_str(),
    ] {
        assert!(
            !output.contains(secret),
            "credentials must not appear in server logs"
        );
    }
}

#[tokio::test]
async fn test_server_run_rejects_non_loopback_tunnel_without_tls() {
    let temp = TempDir::new().expect("tempdir");
    for bind_address in ["0.0.0.0:0", "[::]:0", "192.0.2.1:0"] {
        let server = Server::new(AgentConfig {
            bind_address: bind_address.to_string(),
            data_dir: temp.path().to_string_lossy().into_owned(),
            auth_token: Some("transport-test-secret".to_string()),
            tunnel_url: Some("wss://relay.example.test".to_string()),
            ..Default::default()
        });
        let error = timeout(Duration::from_secs(5), server.run())
            .await
            .expect("policy rejection must happen before listening or connecting to the relay")
            .expect_err("non-loopback plaintext with a tunnel must be rejected");
        assert!(
            error
                .to_string()
                .contains("refusing to bind unencrypted WebSocket listener")
        );
        assert!(error.to_string().contains("--allow-insecure-ws"));
    }
}
