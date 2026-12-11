#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use kairo_agent::config::AgentConfig;
use kairo_agent::pty::PtyManager;
use kairo_agent::server::{build_tls_acceptor, hardened_ws_config};
use kairo_agent::session::Session;
use kairo_client_ffi::{
    FfiClientEvent, FfiConnectionConfig, FfiError, FfiFsScope, FfiTlsTrustMode, KairoClient,
    KairoEventListener, kairo_probe_tls,
};
use kairo_common::KairoId;
use tempfile::tempdir;
use tokio::net::TcpListener;
use tokio_tungstenite::accept_async_with_config;

struct RecordingListener {
    events: Arc<Mutex<Vec<FfiClientEvent>>>,
}

impl KairoEventListener for RecordingListener {
    fn on_event(&self, event: FfiClientEvent) {
        if let Ok(mut guard) = self.events.lock() {
            guard.push(event);
        }
    }
}

#[test]
fn ffi_e2e_tls_probe_pinning_handshake_core_fs_pty_and_auth() {
    let temp = tempdir().expect("create tempdir");
    let cert_path = temp.path().join("agent-cert.pem");
    let key_path = temp.path().join("agent-key.pem");

    let status = Command::new("openssl")
        .args([
            "req",
            "-x509",
            "-newkey",
            "rsa:2048",
            "-nodes",
            "-days",
            "1",
            "-keyout",
            key_path.to_str().unwrap(),
            "-out",
            cert_path.to_str().unwrap(),
            "-subj",
            "/CN=127.0.0.1",
            "-addext",
            "subjectAltName=IP:127.0.0.1,DNS:localhost",
        ])
        .status()
        .expect("openssl CLI should run for test certificate generation");
    assert!(status.success(), "openssl cert generation failed");

    let data_dir = temp.path().join("agent-data");
    std::fs::create_dir_all(&data_dir).expect("create data_dir");

    let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
    let (port, server_handle) = rt.block_on(async {
        let acceptor = build_tls_acceptor(cert_path.to_str().unwrap(), key_path.to_str().unwrap())
            .expect("tls acceptor");
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind port");
        let port = listener.local_addr().expect("local addr").port();

        let cfg = Arc::new(AgentConfig {
            bind_address: format!("127.0.0.1:{port}"),
            data_dir: data_dir.to_string_lossy().to_string(),
            agent_id: KairoId::new(),
            auth_token: Some("ffi-bootstrap-secret".to_string()),
            no_auth: false,
            allow_insecure_ws: false,
            tls_cert: None,
            tls_key: None,
            tunnel_url: None,
            tunnel_token: None,
            log_dir: None,
            log_json: false,
            gui_backend: kairo_agent::GuiBackendPreference::Auto,
        });

        let handle = tokio::spawn(async move {
            for _ in 0..4 {
                let Ok((tcp, _)) = listener.accept().await else {
                    break;
                };
                let acceptor = acceptor.clone();
                let cfg = Arc::clone(&cfg);
                tokio::spawn(async move {
                    if let Ok(tls) = acceptor.accept(tcp).await
                        && let Ok(ws) =
                            accept_async_with_config(tls, Some(hardened_ws_config())).await
                    {
                        let pty = Arc::new(PtyManager::new());
                        let mut session = Session::with_pty(cfg, pty);
                        let _ = session.run(ws).await;
                    }
                });
            }
        });
        (port, handle)
    });

    // 1. Probe TLS certificate SHA-256
    let probe = kairo_probe_tls("127.0.0.1".to_string(), port, 5000).expect("TLS probe");
    assert_eq!(probe.sha256_hex.len(), 64);

    let client = KairoClient::new().expect("create KairoClient");

    // 2. Reject mismatched pinned SHA-256 fingerprint
    let wrong_pin = "0".repeat(64);
    let err = client
        .connect(FfiConnectionConfig {
            endpoints: vec![format!("wss://127.0.0.1:{port}")],
            auth_token: "ffi-bootstrap-secret".to_string(),
            client_id: "ffi-test".to_string(),
            trust_mode: FfiTlsTrustMode::PinnedSha256 {
                sha256_hex: wrong_pin,
            },
            prefer_h264: true,
            connect_timeout_ms: 5000,
        })
        .unwrap_err();
    assert!(
        matches!(err, FfiError::TlsVerificationFailed { .. }),
        "expected TLS verification failure, got {err:?}"
    );

    // 3. Connect with valid pinned fingerprint + callback listener
    let recorded = Arc::new(Mutex::new(Vec::new()));
    client.set_event_listener(Some(Box::new(RecordingListener {
        events: Arc::clone(&recorded),
    })));

    let handshake = client
        .connect(FfiConnectionConfig {
            endpoints: vec![format!("wss://127.0.0.1:{port}")],
            auth_token: "ffi-bootstrap-secret".to_string(),
            client_id: "ffi-test".to_string(),
            trust_mode: FfiTlsTrustMode::PinnedSha256 {
                sha256_hex: probe.sha256_hex,
            },
            prefer_h264: true,
            connect_timeout_ms: 5000,
        })
        .expect("pinned wss handshake");
    assert!(client.is_connected());
    assert!(handshake.system_profile.is_some());
    assert!(handshake.capabilities.iter().any(|c| c == "video.h264.v1"));

    // 4. Core status + Auth token lifecycle
    let status = client.core_status().expect("core_status");
    assert!(status.userspace_initialized);
    let issued = client
        .auth_issue_token("android-device".to_string(), 3600)
        .expect("issue token");
    assert!(!issued.token.is_empty());
    assert!(
        client
            .auth_revoke_token(issued.token_id)
            .expect("revoke token")
    );

    // 5. Scoped FS write / read / list / delete with optimistic revision locking
    let w1 = client
        .fs_write(
            FfiFsScope::Session,
            "hello.txt".to_string(),
            b"kairo mobile".to_vec(),
            String::new(),
        )
        .expect("fs_write");
    assert_eq!(w1.bytes_written, 12);

    let r1 = client
        .fs_read(FfiFsScope::Session, "hello.txt".to_string(), 0, 1024)
        .expect("fs_read");
    assert_eq!(r1.content, b"kairo mobile");
    assert_eq!(r1.revision, w1.revision);

    let entries = client
        .fs_list(FfiFsScope::Session, ".".to_string())
        .expect("fs_list");
    assert!(entries.iter().any(|e| e.name == "hello.txt"));

    assert!(
        client
            .fs_delete(FfiFsScope::Session, "hello.txt".to_string())
            .expect("fs_delete")
    );

    // 6. PTY terminal creation + echo roundtrip via FfiClientEvent::TerminalOutput
    let pty_id = client
        .create_pty("/bin/sh".to_string(), 80, 24, String::new())
        .expect("create_pty");
    client
        .pty_input(pty_id.clone(), b"echo KAIRO_FFI_PTY_OK\n".to_vec())
        .expect("pty_input");

    let deadline = Instant::now() + Duration::from_secs(5);
    let mut saw_pty_output = false;
    while Instant::now() < deadline {
        if let Ok(guard) = recorded.lock() {
            let combined: String = guard
                .iter()
                .filter_map(|ev| match ev {
                    FfiClientEvent::TerminalOutput { pty_id: id, data } if id == &pty_id => {
                        Some(String::from_utf8_lossy(data).to_string())
                    }
                    _ => None,
                })
                .collect();
            if combined.contains("KAIRO_FFI_PTY_OK") {
                saw_pty_output = true;
                break;
            }
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(
        saw_pty_output,
        "did not receive TerminalOutput via FFI event listener"
    );
    client.pty_close(pty_id).expect("pty_close");

    // 7. Metrics + Apps query
    let metrics = client.get_metrics().expect("get_metrics");
    assert!(metrics.memory_total_bytes > 0);
    let _apps = client.list_apps().expect("list_apps");

    client.disconnect();
    assert!(!client.is_connected());
    server_handle.abort();
}
