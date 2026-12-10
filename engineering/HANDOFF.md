# Kairo Handoff — Continuation Playbook

Read [`INDEX.md`](INDEX.md), [`MASTER_ROADMAP.md`](MASTER_ROADMAP.md), and [`SECURITY_REVIEW.md`](SECURITY_REVIEW.md) before editing code. The code and verified command output always win over documentation.

**Updated:** 2026-12-10 · **Baseline backup refs:** branch `backup/pre-mobile-pivot`, tag `pre-mobile-pivot-v0` (both at `21e7d19`).

---

## 1. Current Direction (`ADR-0016`)

Kairo is reviving as a **mobile-first, Pixel-inspired universal graphical computing environment** (`apps/kairo-android`: Kotlin + Jetpack Compose + Material 3 + selective Lawnchair/AOSP references) operating real remote operating systems (Linux first, native OS intact) over the preserved Rust backend (`crates/*`, `apps/kairo-agent`, `apps/kairo-cli`).

- `apps/kairo-web`, `packages/kairo-runtime`, and `apps/kairo-desktop` are **frozen without deletion**.
- `apps/kairo-desktop/src-tauri` is excluded from root `Cargo.toml` so `cargo check/test --workspace` succeeds cleanly on headless Linux and CI.
- `engineering/KAIRO_OS.md` (`ADR-0012` / `ADR-0013` browser + sway + wayvnc + noVNC direction) is **SUPERSEDED**.

---

## 2. Environment & Verification Discipline

- **Project owner workflow:** Smartphone + remote servers only, zero mandatory cloud costs, heavy builds offloaded to **GitHub Actions** (`ubuntu-latest`).
- **InstaBox storage warning:** Keep `/data` clean — do **not** install the Android SDK/NDK or run large local release builds directly on low-disk sandboxes. Use CI (`.github/workflows/rust-ci.yml`, plus future `android-ndk-check.yml` / `android-ci.yml`) for full test suites and APK builds.
- **Git identity:** Commits/tags use `aikyaam <httpsahilxd@gmail.com>`.
- **Evidence rule:** Only report tests/checks actually run in the current session; cite `TEST_MATRIX.md` with dates when referencing historical runs.

---

## 3. Next Concrete Work: Phase 1 (Requires Approval First)

Do not begin Phase 1 without explicit user sign-off. When approved, execute in order:

1. **Close Mandatory Security Blockers ([`SECURITY_REVIEW.md`](SECURITY_REVIEW.md)):**
   - Stop logging `auth_token` in `apps/kairo-agent/src/server.rs:116` (`SEC-06`).
   - Wire `rustls` TLS listener in `server.rs` (`tls_cert`/`tls_key`) (`SEC-12`).
   - Implement token expiry & revocation (`SEC-07`) and authenticate `OperationLevel::Read` in `crates/kairo-core/src/auth.rs` (`SEC-03`).
   - Route `session.rs` file opcodes through `KairoCore::fs()` instead of legacy `apps/kairo-agent/src/fs.rs` (`SEC-13`).
   - Bound WebSocket/command output buffers (`SEC-08`) and switch `ServiceSupervisor` teardown to process groups (`runtime.rs`).
2. **Core RPC & Discovery Alignment:**
   - Expose `KairoCore` APIs (packages, services, config, dots, audit) over additive `kairo-protocol` opcodes; fix `os_info.rs:75`.
3. **UniFFI + Android Cross-Compile CI Validation Spike:**
   - Validate a minimal `crates/kairo-client-ffi` (`uniffi` + `cargo-ndk` `arm64-v8a`) build in GitHub Actions before building out the full Android FFI layer.
