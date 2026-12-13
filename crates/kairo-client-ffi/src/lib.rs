#![allow(clippy::too_many_arguments, clippy::collapsible_if)]

pub mod client;
pub mod error;
pub mod ssh;
pub mod tls;
pub mod types;
pub mod video;

use std::time::Duration;

use tokio::runtime::Builder as RuntimeBuilder;

pub use client::KairoClient;
pub use error::FfiError;
pub use types::*;

uniffi::setup_scaffolding!();

#[uniffi::export]
#[must_use]
pub fn kairo_ffi_version() -> FfiClientVersion {
    FfiClientVersion {
        protocol_version: 1,
        crate_version: env!("CARGO_PKG_VERSION").to_string(),
    }
}

fn run_oneshot<F, T>(fut: F) -> Result<T, FfiError>
where
    F: std::future::Future<Output = Result<T, FfiError>>,
{
    let rt = RuntimeBuilder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| FfiError::ConnectionFailed {
            msg: format!("failed to build helper runtime: {e}"),
        })?;
    rt.block_on(fut)
}

#[uniffi::export]
pub fn kairo_probe_tls(
    host: String,
    port: u16,
    timeout_ms: u64,
) -> Result<FfiTlsProbeInfo, FfiError> {
    let timeout = Duration::from_millis(if timeout_ms == 0 {
        5_000
    } else {
        timeout_ms.clamp(500, 30_000)
    });
    run_oneshot(tls::probe_tls_certificate(host.trim(), port, timeout))
}

#[uniffi::export]
pub fn kairo_ssh_probe_host_key(
    host: String,
    port: u16,
    timeout_ms: u64,
) -> Result<FfiSshHostKeyInfo, FfiError> {
    let timeout = Duration::from_millis(if timeout_ms == 0 {
        5_000
    } else {
        timeout_ms.clamp(500, 30_000)
    });
    run_oneshot(ssh::probe_host_key(host.trim(), port, timeout))
}

#[uniffi::export]
pub fn kairo_ssh_exec(
    request: FfiSshRequest,
    command: String,
) -> Result<FfiSshExecResult, FfiError> {
    run_oneshot(ssh::exec_verified_command(&request, &command))
}

#[uniffi::export]
pub fn kairo_ssh_provision_agent(
    request: FfiSshRequest,
    options: FfiProvisionOptions,
) -> Result<FfiProvisionResult, FfiError> {
    run_oneshot(ssh::provision_kairo_agent(&request, &options))
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn ffi_version_reports_v1() {
        let v = kairo_ffi_version();
        assert_eq!(v.protocol_version, 1);
        assert!(!v.crate_version.is_empty());
    }

    #[test]
    fn ssh_exec_rejects_missing_host_key_fingerprint() {
        let req = FfiSshRequest {
            host: "127.0.0.1".to_string(),
            port: 22,
            username: "user".to_string(),
            expected_fingerprint: String::new(),
            password: "pw".to_string(),
            openssh_private_key_pem: String::new(),
            passphrase: String::new(),
            timeout_ms: 2000,
        };
        let err = kairo_ssh_exec(req, "id".to_string()).unwrap_err();
        assert!(matches!(err, FfiError::SshHostKeyMismatch { .. }));
    }

    #[test]
    fn ssh_probe_rejects_empty_host() {
        let err = kairo_ssh_probe_host_key("   ".to_string(), 22, 1000).unwrap_err();
        assert!(matches!(err, FfiError::InvalidConfig { .. }));
    }
}
