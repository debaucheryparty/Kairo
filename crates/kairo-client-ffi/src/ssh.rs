use std::sync::{Arc, Mutex};
use std::time::Duration;

use russh::keys::{
    HashAlg, PrivateKeyWithHashAlg, PublicKey, PublicKeyOrCertificate, decode_secret_key,
};
use russh::{ChannelMsg, client};

use crate::error::FfiError;
use crate::types::{
    FfiProvisionOptions, FfiProvisionResult, FfiSshExecResult, FfiSshHostKeyInfo, FfiSshRequest,
};

fn extract_key_info(pk: &PublicKeyOrCertificate) -> (String, String, String) {
    let owned: PublicKey;
    let pub_key = match pk {
        PublicKeyOrCertificate::PublicKey { key, .. } => key,
        PublicKeyOrCertificate::Certificate(cert) => {
            owned = PublicKey::from(cert.public_key().clone());
            &owned
        }
    };
    let algo = pub_key.algorithm().as_str().to_string();
    let fp = pub_key.fingerprint(HashAlg::Sha256).to_string();
    let openssh = pub_key.to_openssh().unwrap_or_default();
    (algo, fp, openssh)
}

#[derive(Debug)]
struct SshProbeHandler {
    captured: Arc<Mutex<Option<(String, String, String)>>>,
}

impl client::Handler for SshProbeHandler {
    type Error = russh::Error;

    async fn check_server_key(
        &mut self,
        server_public_key: &PublicKeyOrCertificate,
    ) -> Result<bool, Self::Error> {
        let info = extract_key_info(server_public_key);
        if let Ok(mut lock) = self.captured.lock() {
            *lock = Some(info);
        }
        // Reject immediately after capturing host key so probe never establishes an unverified session.
        Ok(false)
    }
}

#[derive(Debug)]
struct StrictHostKeyHandler {
    expected_fingerprint: String,
    actual_fingerprint: Arc<Mutex<Option<String>>>,
}

impl client::Handler for StrictHostKeyHandler {
    type Error = russh::Error;

    async fn check_server_key(
        &mut self,
        server_public_key: &PublicKeyOrCertificate,
    ) -> Result<bool, Self::Error> {
        let (_algo, actual_fp, _openssh) = extract_key_info(server_public_key);
        if let Ok(mut lock) = self.actual_fingerprint.lock() {
            *lock = Some(actual_fp.clone());
        }
        let expected = self.expected_fingerprint.trim();
        let actual = actual_fp.trim();
        let matches = !expected.is_empty()
            && actual.len() == expected.len()
            && actual
                .as_bytes()
                .iter()
                .zip(expected.as_bytes())
                .fold(0u8, |acc, (a, b)| acc | (a ^ b))
                == 0;
        Ok(matches)
    }
}

pub async fn probe_host_key(
    host: &str,
    port: u16,
    timeout: Duration,
) -> Result<FfiSshHostKeyInfo, FfiError> {
    if host.trim().is_empty() {
        return Err(FfiError::InvalidConfig {
            msg: "SSH host cannot be empty".to_string(),
        });
    }
    let captured = Arc::new(Mutex::new(None));
    let handler = SshProbeHandler {
        captured: Arc::clone(&captured),
    };
    let config = Arc::new(client::Config {
        inactivity_timeout: Some(timeout),
        ..Default::default()
    });

    let addr = (host.trim(), port);
    let _ = tokio::time::timeout(timeout, client::connect(config, addr, handler))
        .await
        .map_err(|_| FfiError::Timeout {
            msg: format!("SSH host-key probe to {host}:{port} timed out"),
        })?;

    let (algorithm, sha256_fingerprint, openssh_public_key) = captured
        .lock()
        .ok()
        .and_then(|g| g.clone())
        .ok_or_else(|| FfiError::ConnectionFailed {
            msg: format!("SSH server at {host}:{port} did not present a host key"),
        })?;

    Ok(FfiSshHostKeyInfo {
        host: host.to_string(),
        port,
        algorithm,
        sha256_fingerprint,
        openssh_public_key,
    })
}

async fn connect_verified_ssh(
    req: &FfiSshRequest,
) -> Result<client::Handle<StrictHostKeyHandler>, FfiError> {
    if req.host.trim().is_empty() || req.username.trim().is_empty() {
        return Err(FfiError::InvalidConfig {
            msg: "SSH host and username are required".to_string(),
        });
    }
    if req.expected_fingerprint.trim().is_empty() {
        return Err(FfiError::SshHostKeyMismatch {
            expected: "<missing fingerprint>".to_string(),
            actual: "verification required before connecting".to_string(),
        });
    }

    let timeout = Duration::from_millis(req.timeout_ms.clamp(1000, 60_000));
    let actual_fp_store = Arc::new(Mutex::new(None));
    let handler = StrictHostKeyHandler {
        expected_fingerprint: req.expected_fingerprint.clone(),
        actual_fingerprint: Arc::clone(&actual_fp_store),
    };
    let config = Arc::new(client::Config {
        inactivity_timeout: Some(timeout),
        keepalive_interval: Some(Duration::from_secs(15)),
        ..Default::default()
    });

    let addr = (req.host.trim(), req.port);
    let mut session =
        match tokio::time::timeout(timeout, client::connect(config, addr, handler)).await {
            Ok(Ok(handle)) => handle,
            Ok(Err(e)) => {
                if let Some(actual) = actual_fp_store.lock().ok().and_then(|g| g.clone()) {
                    if actual != req.expected_fingerprint.trim() {
                        return Err(FfiError::SshHostKeyMismatch {
                            expected: req.expected_fingerprint.clone(),
                            actual,
                        });
                    }
                }
                return Err(FfiError::ConnectionFailed {
                    msg: format!("SSH connect failed: {e}"),
                });
            }
            Err(_) => {
                return Err(FfiError::Timeout {
                    msg: format!("SSH connect to {}:{} timed out", req.host, req.port),
                });
            }
        };

    let authed = if !req.openssh_private_key_pem.trim().is_empty() {
        let pass = if req.passphrase.is_empty() {
            None
        } else {
            Some(req.passphrase.as_str())
        };
        let key_pair = decode_secret_key(&req.openssh_private_key_pem, pass).map_err(|e| {
            FfiError::SshAuthFailed {
                msg: format!("invalid OpenSSH private key: {e}"),
            }
        })?;
        let hash_alg = if key_pair.algorithm().is_rsa() {
            Some(HashAlg::Sha256)
        } else {
            None
        };
        let key_with_alg = PrivateKeyWithHashAlg::new(Arc::new(key_pair), hash_alg);
        session
            .authenticate_publickey(&req.username, key_with_alg)
            .await
            .map_err(|e| FfiError::SshAuthFailed {
                msg: format!("SSH public key auth error: {e}"),
            })?
            .success()
    } else if !req.password.is_empty() {
        session
            .authenticate_password(&req.username, &req.password)
            .await
            .map_err(|e| FfiError::SshAuthFailed {
                msg: format!("SSH password auth error: {e}"),
            })?
            .success()
    } else {
        return Err(FfiError::InvalidConfig {
            msg: "either OpenSSH private key or password must be provided".to_string(),
        });
    };

    if !authed {
        return Err(FfiError::SshAuthFailed {
            msg: format!(
                "SSH credentials rejected for '{}@{}'",
                req.username, req.host
            ),
        });
    }

    Ok(session)
}

async fn run_exec_on_session(
    session: &client::Handle<StrictHostKeyHandler>,
    command: &str,
    stdin_payload: Option<&[u8]>,
) -> Result<FfiSshExecResult, FfiError> {
    let mut channel =
        session
            .channel_open_session()
            .await
            .map_err(|e| FfiError::ConnectionFailed {
                msg: format!("failed to open SSH session channel: {e}"),
            })?;
    channel
        .exec(true, command)
        .await
        .map_err(|e| FfiError::RemoteError {
            msg: format!("failed to execute remote SSH command: {e}"),
        })?;

    if let Some(data) = stdin_payload {
        channel
            .data(data)
            .await
            .map_err(|e| FfiError::RemoteError {
                msg: format!("failed sending SSH stdin payload: {e}"),
            })?;
        let _ = channel.eof().await;
    }

    let mut stdout_buf = Vec::new();
    let mut stderr_buf = Vec::new();
    let mut exit_code: i32 = -1;

    while let Some(msg) = channel.wait().await {
        match msg {
            ChannelMsg::Data { data } => stdout_buf.extend_from_slice(&data),
            ChannelMsg::ExtendedData { data, .. } => stderr_buf.extend_from_slice(&data),
            ChannelMsg::ExitStatus { exit_status } => {
                exit_code = exit_status as i32;
            }
            ChannelMsg::Eof => break,
            _ => {}
        }
    }

    Ok(FfiSshExecResult {
        exit_code,
        stdout: String::from_utf8_lossy(&stdout_buf).to_string(),
        stderr: String::from_utf8_lossy(&stderr_buf).to_string(),
    })
}

pub async fn exec_verified_command(
    req: &FfiSshRequest,
    command: &str,
) -> Result<FfiSshExecResult, FfiError> {
    let session = connect_verified_ssh(req).await?;
    let res = run_exec_on_session(&session, command, None).await?;
    let _ = session
        .disconnect(russh::Disconnect::ByApplication, "", "en")
        .await;
    Ok(res)
}

fn single_quote_shell(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\"'\"'"))
}

pub async fn provision_kairo_agent(
    req: &FfiSshRequest,
    options: &FfiProvisionOptions,
) -> Result<FfiProvisionResult, FfiError> {
    if options.bind_port == 0 {
        return Err(FfiError::InvalidConfig {
            msg: "bind_port must be > 0".to_string(),
        });
    }

    let session = connect_verified_ssh(req).await?;
    let token = if options.auth_token.trim().is_empty() {
        kairo_common::KairoId::new().to_string().replace('-', "")
    } else {
        options.auth_token.trim().to_string()
    };

    let host_q = single_quote_shell(req.host.trim());
    let token_q = single_quote_shell(&token);
    let port = options.bind_port;
    let enable_systemd = if options.enable_systemd { "1" } else { "0" };

    // Self-contained provisioning script with TLS cert generation + non-privileged startup.
    let script = format!(
        r#"set -eu
HOST_NAME={host_q}
PORT={port}
AUTH_TOKEN={token_q}
ENABLE_SYSTEMD={enable_systemd}
ARCH="$(uname -m)"
DISTRO="linux"
if [ -r /etc/os-release ]; then
  . /etc/os-release || true
  DISTRO="${{ID:-linux}}"
fi

KAIRO_BIN="$(command -v kairo-agent || true)"
if [ -z "$KAIRO_BIN" ] && [ -x "$HOME/.local/bin/kairo-agent" ]; then
  KAIRO_BIN="$HOME/.local/bin/kairo-agent"
fi
if [ -z "$KAIRO_BIN" ] && [ -x "/usr/local/bin/kairo-agent" ]; then
  KAIRO_BIN="/usr/local/bin/kairo-agent"
fi

if [ -z "$KAIRO_BIN" ]; then
  echo "KAIRO_ERR=kairo-agent binary not found in PATH, ~/.local/bin, or /usr/local/bin"
  echo "KAIRO_ARCH=$ARCH"
  echo "KAIRO_DISTRO=$DISTRO"
  exit 42
fi

CFG_DIR="$HOME/.config/kairo"
DATA_DIR="$HOME/.local/share/kairo"
mkdir -p "$CFG_DIR" "$DATA_DIR"
chmod 700 "$CFG_DIR"

CERT="$CFG_DIR/agent-cert.pem"
KEY="$CFG_DIR/agent-key.pem"
if [ ! -s "$CERT" ] || [ ! -s "$KEY" ]; then
  SAN_VAL="DNS:$HOST_NAME,DNS:localhost,IP:127.0.0.1"
  case "$HOST_NAME" in
    *[!0-9.]*) ;;
    *.*) SAN_VAL="IP:$HOST_NAME,DNS:localhost,IP:127.0.0.1" ;;
  esac
  openssl req -x509 -newkey rsa:2048 -nodes -days 3650 \
    -keyout "$KEY" -out "$CERT" -subj "/CN=$HOST_NAME" \
    -addext "subjectAltName=$SAN_VAL" \
    -addext "basicConstraints=CA:FALSE" \
    -addext "extendedKeyUsage=serverAuth" >/dev/null 2>&1
  chmod 600 "$KEY"
fi

CERT_FP="$(openssl x509 -in "$CERT" -outform DER 2>/dev/null | sha256sum | awk '{{print $1}}')"

ENV_FILE="$CFG_DIR/agent.env"
umask 077
printf 'KAIRO_AUTH_TOKEN=%s\n' "$AUTH_TOKEN" > "$ENV_FILE"

STARTED_BY="nohup"
if [ "$ENABLE_SYSTEMD" = "1" ] && command -v systemctl >/dev/null 2>&1 && systemctl --user status >/dev/null 2>&1; then
  UNIT_DIR="$HOME/.config/systemd/user"
  mkdir -p "$UNIT_DIR"
  cat > "$UNIT_DIR/kairo-agent.service" <<UNITEOF
[Unit]
Description=Kairo Remote OS Agent
After=network.target

[Service]
Type=simple
EnvironmentFile=$ENV_FILE
ExecStart=$KAIRO_BIN --bind 0.0.0.0:$PORT --data-dir $DATA_DIR --tls-cert $CERT --tls-key $KEY
Restart=on-failure
RestartSec=3

[Install]
WantedBy=default.target
UNITEOF
  systemctl --user daemon-reload
  systemctl --user enable --now kairo-agent.service
  STARTED_BY="systemd-user"
else
  pkill -f "kairo-agent.*0.0.0.0:$PORT" >/dev/null 2>&1 || true
  KAIRO_AUTH_TOKEN="$AUTH_TOKEN" nohup "$KAIRO_BIN" \
    --bind "0.0.0.0:$PORT" \
    --data-dir "$DATA_DIR" \
    --tls-cert "$CERT" \
    --tls-key "$KEY" \
    >"$DATA_DIR/agent-nohup.log" 2>&1 </dev/null &
fi

echo "KAIRO_OK=1"
echo "KAIRO_ARCH=$ARCH"
echo "KAIRO_DISTRO=$DISTRO"
echo "KAIRO_TLS_SHA256=$CERT_FP"
echo "KAIRO_STARTED_BY=$STARTED_BY"
"#
    );

    let res = run_exec_on_session(&session, &script, None).await?;
    let _ = session
        .disconnect(russh::Disconnect::ByApplication, "", "en")
        .await;

    let mut ok = false;
    let mut distro = String::new();
    let mut arch = String::new();
    let mut tls_sha256 = String::new();
    let mut started_by = String::new();
    let mut err_msg = String::new();

    for line in res.stdout.lines() {
        if let Some(v) = line.strip_prefix("KAIRO_OK=") {
            ok = v.trim() == "1";
        } else if let Some(v) = line.strip_prefix("KAIRO_DISTRO=") {
            distro = v.trim().to_string();
        } else if let Some(v) = line.strip_prefix("KAIRO_ARCH=") {
            arch = v.trim().to_string();
        } else if let Some(v) = line.strip_prefix("KAIRO_TLS_SHA256=") {
            tls_sha256 = v.trim().to_string();
        } else if let Some(v) = line.strip_prefix("KAIRO_STARTED_BY=") {
            started_by = v.trim().to_string();
        } else if let Some(v) = line.strip_prefix("KAIRO_ERR=") {
            err_msg = v.trim().to_string();
        }
    }

    let endpoint_url = format!("wss://{}:{port}", req.host.trim());
    let success = ok && res.exit_code == 0 && !tls_sha256.is_empty();
    let status_message = if success {
        format!("kairo-agent started via {started_by} on port {port}")
    } else if !err_msg.is_empty() {
        err_msg
    } else {
        format!("provisioning exited with code {}", res.exit_code)
    };

    Ok(FfiProvisionResult {
        success,
        endpoint_url,
        auth_token: token,
        tls_cert_sha256: tls_sha256,
        distro,
        arch,
        status_message,
        log_output: format!("{}\n{}", res.stdout, res.stderr),
    })
}
