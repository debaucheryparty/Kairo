#[derive(Debug, thiserror::Error, uniffi::Error)]
pub enum FfiError {
    #[error("invalid config: {msg}")]
    InvalidConfig { msg: String },

    #[error("connection failed: {msg}")]
    ConnectionFailed { msg: String },

    #[error("authentication failed: {msg}")]
    AuthenticationFailed { msg: String },

    #[error("TLS verification failed: {msg}")]
    TlsVerificationFailed { msg: String },

    #[error("SSH host key mismatch: expected {expected}, got {actual}")]
    SshHostKeyMismatch { expected: String, actual: String },

    #[error("SSH authentication failed: {msg}")]
    SshAuthFailed { msg: String },

    #[error("protocol error: {msg}")]
    ProtocolError { msg: String },

    #[error("operation timed out: {msg}")]
    Timeout { msg: String },

    #[error("remote error: {msg}")]
    RemoteError { msg: String },

    #[error("client is not connected")]
    NotConnected,
}
