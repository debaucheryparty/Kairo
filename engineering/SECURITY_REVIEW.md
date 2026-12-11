# Kairo Security Review

Scope: Baseline code (`21e7d19`) + Phase 0 audit (2026-12-10).  
**Hard Policy (ADR-0016):** Do **not** expose `kairo-agent` directly on public or untrusted networks until every **Phase 1 Mandatory Blocker** below is resolved and verified by automated tests.

---

## Threat Model

Assets: remote host (files, processes, services, SSH/agent credentials), `ManagedUserspace`, active client sessions, and audit integrity.

Adversaries considered:
1. Unauthenticated network peer reaching the agent WebSocket/tunnel port.
2. MITM or eavesdropper on unencrypted transport or unverified SSH onboarding connections.
3. Authenticated or weakly authenticated client escaping path boundaries or elevating privileges.
4. Malicious artifact/package delivered into the managed environment.
5. Oversized or malformed frames exhausting agent memory or mobile client decoder buffers.

---

## Mandatory Phase 1 Security Blockers

| ID | Defect (Verified in Source) | Risk | Mandatory Phase 1 Fix |
|---|---|---|---|
| **SEC-06 (Regression)** | [`apps/kairo-agent/src/server.rs:116`](../apps/kairo-agent/src/server.rs#L112-L119) logs `auth_token = ?self.config.auth_token`, printing the plaintext `Option<String>` token and bypassing `AgentConfig`'s redacted `Debug` impl. | High (credential leak in logs) | Remove token value from startup `info!` (log boolean `auth_configured` only) and add a log-redaction regression test. |
| **SEC-12 (TLS Listener)** | `AgentConfig` defines `tls_cert`/`tls_key` (`config.rs`), but `Server::run` (`server.rs`) binds plain TCP + `tokio_tungstenite::accept_async` only. | Critical (cleartext tokens/frames on network) | Wire `tokio-rustls` TLS termination directly in `Server::run` when certs are configured; refuse non-loopback plain WS unless behind verified tunnel or explicit dev flag. |
| **SEC-07 (Token Lifecycle)** | Bearer auth tokens in `server.rs`/`session.rs` have no expiry, rotation, or revocation mechanism. | High (permanent compromise if leaked) | Issue scoped/expiring session tokens with explicit revocation list and rotation path. |
| **SEC-03 (Read Auth)** | [`crates/kairo-core/src/auth.rs:48`](../crates/kairo-core/src/auth.rs#L48) returns `Ok(())` unconditionally for `OperationLevel::Read`. | Medium (bypasses permission layer if called outside session) | Bind `AuthContext` to verified session authentication state and enforce identity checks on `Read`. |
| **SEC-13 (Legacy FS Bypass)** | [`apps/kairo-agent/src/session.rs`](../apps/kairo-agent/src/session.rs) dispatches file opcodes to legacy [`apps/kairo-agent/src/fs.rs`](../apps/kairo-agent/src/fs.rs) (`sanitize_path` only checks `..` components, missing symlink canonicalization), bypassing hardened `KairoCore::fs()`. | High (symlink traversal outside intended root) | Route all file opcodes through `self.core.fs()` (`ExecutionTarget::Host` / `Managed`) with canonicalization containment, and deprecate `apps/kairo-agent/src/fs.rs`. |
| **SEC-08 (Bounds & Teardown)** | Socket-level WS caps and unbounded command/PTY output remain partially audited; `ServiceSupervisor` (`runtime.rs`) kills single PID instead of process group. | Medium (DoS / orphaned processes) | Enforce `WebSocketConfig` frame/message caps at accept, cap command output buffers, and use `setsid`/`setpgid` group teardown. |
| **SEC-14 (SSH Onboarding Contract)** | Legacy `kairo-web` mocked SSH (`BootScreen.tsx`, `AddServerModal.tsx`) and saved `authToken` in `localStorage`. | High (insecure client UX & MITM risk) | New Android SSH onboarding (Phase 3) must require **explicit user confirmation** before host changes, enforce **strict SSH host key/fingerprint verification**, avoid persisting raw SSH passwords/keys outside Android Keystore, and run real provisioning commands. |

---

## Previously Fixed Findings (Preserved from `2026-11-11` / `TEST_MATRIX.md`)

- **SEC-01 — Managed path traversal:** `KairoCore::fs()` rejects `..` escapes and drive prefixes (`BoundaryViolation`).
- **SEC-02 — Symlink / canonicalization containment (Managed):** `KairoCore::fs()` verifies canonical paths and rejects dangling symlink targets (note: bypassed today by `session.rs` using legacy `fs.rs` — tracked as **SEC-13** above).
- **SEC-04 — Managed package integrity:** Real HTTP/local download, streamed SHA-256 verification, zip-slip/symlink/size-cap tar extraction, persisted receipts.
- **SEC-05 — Managed state durability:** Single shared `KairoCore` per agent process + SHA-256 checksummed state envelopes (`state.rs`).
- **SEC-09 — Root-owned apt lock false positives:** Fixed (`EWOULDBLOCK`/`EBUSY` only).
- **SEC-10 — Xvfb display allocation race:** Fixed via process-wide lock + display claim.

---

## Verified Good Practices Retained

- Workspace lints deny `unsafe_code` (single scoped allow in `runtime.rs`) and `unwrap_used`.
- Package and systemd unit names are validated and executed as argv arrays, never shell strings.
- Per-IP handshake rate limiter (5 failures / 60s window, 300s lockout) active in `server.rs`.
- Audit ring records actor, target, action, severity, and outcome for `KairoCore` mutations.
