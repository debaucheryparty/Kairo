#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use futures_util::{SinkExt, StreamExt};
use kairo_agent::{AgentConfig, PtyManager, Session};
use kairo_common::KairoId;
use kairo_protocol::v1::{
    AttachPtyRequest, AttachPtyResponse, ClosePtyRequest, CreatePtyRequest, CreatePtyResponse,
    ErrorCode, HandshakeAck, HandshakeInit, KairoError, ListPtysRequest, ListPtysResponse,
    PtyInput, PtyOutput, ResizePtyRequest,
};
use kairo_protocol::{KairoMessage, MessageKind, Opcode};
use prost::Message as ProstMessage;
use tempfile::TempDir;
use tokio::net::TcpListener;
use tokio::time::timeout;
use tokio_tungstenite::connect_async;
use tokio_tungstenite::tungstenite::Message as WsMessage;

#[tokio::test]
async fn test_terminal_pty_e2e_over_websocket() {
    let temp = TempDir::new().expect("create temp dir");
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind listener");
    let addr = listener.local_addr().expect("local addr");

    let config = Arc::new(AgentConfig {
        bind_address: addr.to_string(),
        data_dir: temp.path().to_string_lossy().to_string(),
        agent_id: KairoId::new(),
        ..Default::default()
    });

    let server_handle = tokio::spawn(async move {
        let (stream, _) = listener.accept().await.expect("accept connection");
        let ws_stream = tokio_tungstenite::accept_async(stream)
            .await
            .expect("ws accept");
        let mut session = Session::new(config);
        session.run(ws_stream).await
    });

    let ws_url = format!("ws://{addr}");
    let (mut client_ws, _) = connect_async(&ws_url).await.expect("client connect");

    let init = HandshakeInit {
        protocol_version: 1,
        client_id: "test-term-client".to_string(),
        ..Default::default()
    };
    let mut payload = Vec::new();
    init.encode(&mut payload).expect("encode init");
    let msg = KairoMessage::new(MessageKind::HandshakeInit, 1, Bytes::from(payload));
    client_ws
        .send(WsMessage::Binary(msg.encode().expect("encode msg")))
        .await
        .expect("send init");

    let ack_raw = timeout(Duration::from_secs(5), client_ws.next())
        .await
        .expect("ack timeout")
        .expect("ack item")
        .expect("ack ws");
    let ack_msg = match ack_raw {
        WsMessage::Binary(b) => KairoMessage::decode(b).expect("decode ack msg"),
        other => panic!("expected binary, got {other:?}"),
    };
    assert_eq!(ack_msg.kind, MessageKind::HandshakeAck);
    let _ = HandshakeAck::decode(ack_msg.payload).expect("decode ack");

    let create_req = CreatePtyRequest {
        shell: String::new(),
        cols: 80,
        rows: 24,
        working_directory: String::new(),
    };
    let mut create_payload = Vec::new();
    create_req
        .encode(&mut create_payload)
        .expect("encode create pty");
    let create_msg = KairoMessage::with_opcode(
        MessageKind::Request,
        Opcode::TerminalCreatePty,
        2,
        Bytes::from(create_payload),
    );
    client_ws
        .send(WsMessage::Binary(
            create_msg.encode().expect("encode create msg"),
        ))
        .await
        .expect("send create pty");

    let mut pty_id = String::new();
    let mut received_output = false;

    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    while tokio::time::Instant::now() < deadline && (pty_id.is_empty() || !received_output) {
        let next_msg = timeout(Duration::from_secs(2), client_ws.next()).await;
        let Ok(Some(Ok(WsMessage::Binary(b)))) = next_msg else {
            continue;
        };
        let Ok(parsed) = KairoMessage::decode(b) else {
            continue;
        };
        if parsed.opcode() == Opcode::TerminalCreatePty && parsed.kind == MessageKind::Response {
            let resp = CreatePtyResponse::decode(parsed.payload).expect("decode create pty resp");
            pty_id = resp.pty_id;
        } else if parsed.opcode() == Opcode::TerminalOutput {
            let out = PtyOutput::decode(parsed.payload).expect("decode pty out");
            if !out.data.is_empty() {
                received_output = true;
            }
        }
    }

    assert!(!pty_id.is_empty(), "should receive pty_id");

    let input_req = PtyInput {
        pty_id: pty_id.clone(),
        data: b"echo kairo_alive\n".to_vec(),
    };
    let mut input_payload = Vec::new();
    input_req.encode(&mut input_payload).expect("encode input");
    let input_msg = KairoMessage::with_opcode(
        MessageKind::Request,
        Opcode::TerminalInput,
        3,
        Bytes::from(input_payload),
    );
    client_ws
        .send(WsMessage::Binary(
            input_msg.encode().expect("encode input msg"),
        ))
        .await
        .expect("send input");

    let resize_req = ResizePtyRequest {
        pty_id: pty_id.clone(),
        cols: 120,
        rows: 40,
    };
    let mut resize_payload = Vec::new();
    resize_req
        .encode(&mut resize_payload)
        .expect("encode resize");
    let resize_msg = KairoMessage::with_opcode(
        MessageKind::Request,
        Opcode::TerminalResize,
        4,
        Bytes::from(resize_payload),
    );
    client_ws
        .send(WsMessage::Binary(
            resize_msg.encode().expect("encode resize msg"),
        ))
        .await
        .expect("send resize");

    let close_req = ClosePtyRequest {
        pty_id: pty_id.clone(),
    };
    let mut close_payload = Vec::new();
    close_req.encode(&mut close_payload).expect("encode close");
    let close_msg = KairoMessage::with_opcode(
        MessageKind::Request,
        Opcode::TerminalClose,
        5,
        Bytes::from(close_payload),
    );
    client_ws
        .send(WsMessage::Binary(
            close_msg.encode().expect("encode close msg"),
        ))
        .await
        .expect("send close");

    client_ws.close(None).await.expect("client close");
    let _ = server_handle.await;
}

type ClientWebSocket =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

async fn connect_terminal(url: &str) -> ClientWebSocket {
    let (mut ws, _) = connect_async(url).await.expect("connect");
    let init = HandshakeInit {
        protocol_version: 1,
        client_id: "same-client-id".into(),
        auth_token: "test-bootstrap-token".into(),
        ..Default::default()
    };
    let message = KairoMessage::new(MessageKind::HandshakeInit, 1, init.encode_to_vec().into());
    ws.send(WsMessage::Binary(message.encode().unwrap()))
        .await
        .unwrap();
    let ack = terminal_reply(&mut ws, 1).await;
    assert!(HandshakeAck::decode(ack.payload).unwrap().authenticated);
    ws
}

async fn terminal_request(
    ws: &mut ClientWebSocket,
    opcode: Opcode,
    id: u64,
    payload: impl ProstMessage,
) -> KairoMessage {
    let message = KairoMessage::with_opcode(
        MessageKind::Request,
        opcode,
        id,
        payload.encode_to_vec().into(),
    );
    ws.send(WsMessage::Binary(message.encode().unwrap()))
        .await
        .unwrap();
    terminal_reply(ws, id).await
}

async fn terminal_reply(ws: &mut ClientWebSocket, id: u64) -> KairoMessage {
    timeout(Duration::from_secs(5), async {
        loop {
            if let WsMessage::Binary(bytes) = ws.next().await.unwrap().unwrap() {
                let message = KairoMessage::decode(bytes).unwrap();
                if message.request_id == id {
                    return message;
                }
            }
        }
    })
    .await
    .expect("terminal request timed out")
}

#[tokio::test]
async fn test_terminal_ownership_across_websocket_sessions() {
    let temp = TempDir::new().unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("ws://{}", listener.local_addr().unwrap());
    let config = Arc::new(AgentConfig {
        data_dir: temp.path().to_string_lossy().to_string(),
        auth_token: Some("test-bootstrap-token".into()),
        ..Default::default()
    });

    let pty = Arc::new(PtyManager::new());
    let server = tokio::spawn(async move {
        let mut sessions = tokio::task::JoinSet::new();
        for _ in 0..2 {
            let (stream, _) = listener.accept().await.unwrap();
            let ws = tokio_tungstenite::accept_async(stream).await.unwrap();
            let mut session = Session::with_pty(config.clone(), pty.clone());
            sessions.spawn(async move {
                let _ = session.run(ws).await;
            });
        }
        while sessions.join_next().await.is_some() {}
    });

    let mut owner = connect_terminal(&url).await;
    let created = terminal_request(
        &mut owner,
        Opcode::TerminalCreatePty,
        2,
        CreatePtyRequest {
            cols: 80,
            rows: 24,
            ..Default::default()
        },
    )
    .await;
    let id = CreatePtyResponse::decode(created.payload).unwrap().pty_id;
    assert!(!id.is_empty());

    let mut other = connect_terminal(&url).await;
    let listed = terminal_request(&mut other, Opcode::TerminalList, 3, ListPtysRequest {}).await;
    assert!(
        ListPtysResponse::decode(listed.payload)
            .unwrap()
            .sessions
            .is_empty()
    );
    let attach = AttachPtyRequest { pty_id: id.clone() };
    let close = ClosePtyRequest { pty_id: id };
    let denied = [
        terminal_request(&mut other, Opcode::TerminalAttach, 4, attach.clone()).await,
        terminal_request(&mut other, Opcode::TerminalClose, 5, close.clone()).await,
    ];
    for response in denied {
        assert_eq!(response.kind, MessageKind::Error);
        assert_eq!(
            KairoError::decode(response.payload).unwrap().code,
            ErrorCode::PermissionDenied as i32
        );
    }

    let attached = terminal_request(&mut owner, Opcode::TerminalAttach, 6, attach).await;
    assert_eq!(attached.kind, MessageKind::Response);
    assert_eq!(
        AttachPtyResponse::decode(attached.payload).unwrap().pty_id,
        close.pty_id
    );
    owner.close(None).await.unwrap();
    other.close(None).await.unwrap();
    timeout(Duration::from_secs(5), server)
        .await
        .unwrap()
        .unwrap();
}
