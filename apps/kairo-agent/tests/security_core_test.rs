#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use futures_util::{SinkExt, StreamExt};
use kairo_agent::server::{build_tls_acceptor, hardened_ws_config};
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

#[tokio::test]
async fn test_tls_wss_listener_roundtrip() {
    let temp = TempDir::new().expect("tempdir");
    let cert_path = temp.path().join("cert.pem");
    let key_path = temp.path().join("key.pem");

    let status = std::process::Command::new("openssl")
        .args([
            "req",
            "-x509",
            "-newkey",
            "rsa:2048",
            "-nodes",
            "-keyout",
            key_path.to_str().unwrap(),
            "-out",
            cert_path.to_str().unwrap(),
            "-days",
            "1",
            "-subj",
            "/CN=localhost",
            "-addext",
            "subjectAltName=DNS:localhost,IP:127.0.0.1",
            "-addext",
            "basicConstraints=CA:FALSE",
            "-addext",
            "extendedKeyUsage=serverAuth",
        ])
        .output();

    let Ok(out) = status else {
        eprintln!("Skipping TLS test: openssl unavailable");
        return;
    };
    if !out.status.success() {
        eprintln!(
            "Skipping TLS test: openssl failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        return;
    }

    let acceptor = build_tls_acceptor(cert_path.to_str().unwrap(), key_path.to_str().unwrap())
        .expect("build tls acceptor");

    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    let config = Arc::new(AgentConfig {
        bind_address: addr.to_string(),
        data_dir: temp.path().to_string_lossy().to_string(),
        agent_id: KairoId::new(),
        auth_token: Some("tls-secret".to_string()),
        ..Default::default()
    });
    let core = make_shared_core(&config.data_dir);

    let server_handle = tokio::spawn(async move {
        let (tcp, _) = listener.accept().await.expect("accept");
        let tls = acceptor.accept(tcp).await.expect("tls accept");
        let ws = accept_async_with_config(tls, Some(hardened_ws_config()))
            .await
            .expect("wss accept");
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

    let mut root_store = rustls::RootCertStore::empty();
    let certs: Vec<CertificateDer<'static>> = CertificateDer::pem_file_iter(&cert_path)
        .expect("read cert")
        .collect::<Result<Vec<_>, _>>()
        .expect("parse certs");
    for cert in certs {
        root_store.add(cert).expect("add root cert");
    }

    let client_cfg = rustls::ClientConfig::builder_with_provider(Arc::new(
        rustls::crypto::ring::default_provider(),
    ))
    .with_safe_default_protocol_versions()
    .expect("versions")
    .with_root_certificates(root_store)
    .with_no_client_auth();

    let connector = tokio_rustls::TlsConnector::from(Arc::new(client_cfg));
    let tcp = TcpStream::connect(addr).await.expect("tcp connect");
    let server_name = rustls_pki_types::ServerName::try_from("localhost").expect("server name");
    let tls_stream = connector
        .connect(server_name, tcp)
        .await
        .expect("tls connect");

    let (mut ws, _) =
        tokio_tungstenite::client_async(format!("wss://localhost:{}", addr.port()), tls_stream)
            .await
            .expect("wss client handshake");

    let ack = handshake(&mut ws, "tls-secret").await;
    assert!(ack.authenticated);
    assert!(ack.system_profile.is_some());

    ws.close(None).await.expect("close");
    let _ = server_handle.await;
}
