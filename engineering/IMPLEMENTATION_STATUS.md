# Kairo Implementation Status

Inventory of every subsystem with honest statuses. Evidence rules:
- `IMPLEMENTED` = code exists and is wired into the product.
- `TESTED` = automated tests exist and have verified passing output.
- `PRODUCTION_READY` = `TESTED` + real-platform verification + security blockers closed.
- `FROZEN` = preserved on disk without deletion; excluded from active roadmap.
- **Last updated:** 2026-12-14 (`main` @ `04df8fe` + surface snapshot RPC).

| Subsystem | Status | Source | Verification Evidence | Notes |
|---|---|---|---|---|
| **Protocol messages (`kairo-protocol`)** | TESTED | `crates/kairo-protocol`, `proto/kairo/v1/` | `cargo test -p kairo-protocol` (opcode round-trip incl. `SurfaceSnapshot = 84`) | 13 `.proto` files, 20-byte header, 16 MiB cap. |
| **Transport (`kairo-transport`)** | TESTED | `crates/kairo-transport` | `TEST_MATRIX.md` gate 13; `cargo check --workspace` (2026-12-10) | WS + reverse tunnel + fallback; TLS listener wiring & socket caps pending Phase 1. |
| **Host discovery (`kairo-discovery`)** | TESTED | `crates/kairo-discovery` | `TEST_MATRIX.md` gate 13 (35 unit + discovery integration) | Linux-focused; `os_info.rs:75` still hardcodes `native_adapter_available = false`. |
| **Platform bridge (`kairo-bridge`)** | TESTED | `crates/kairo-bridge` | `TEST_MATRIX.md` gate 13 (11 bridge tests) | `apt`/`pacman`, `systemd`/`openrc`; missing `dnf`, Windows native adapters, display/audio/input traits. |
| **Core APIs & Managed Userspace (`kairo-core`)** | TESTED | `crates/kairo-core` | `TEST_MATRIX.md` gate 13 (core, userspace, config, dots, package, runtime) | SEC-03 (`Read` auth) open; `ServiceSupervisor` kills root PID only; not yet exposed over `kairo-protocol`. |
| **Agent server & session (`kairo-agent`)** | IMPLEMENTED (BLOCKED FOR PUBLIC USE) | `apps/kairo-agent/src/{server,session}.rs` | `TEST_MATRIX.md` gate 13 | **Phase 1 blockers:** plaintext `auth_token` log (`server.rs:116`), no TLS listener, no token expiry/revocation, `session.rs` uses legacy `fs.rs`. |
| **Terminal (PTY)** | TESTED | `apps/kairo-agent/src/pty.rs` | `TEST_MATRIX.md` gate 13 (`terminal_test`) | Working with backlog replay. |
| **Remote GUI (X11 / Xvfb)** | TESTED | `apps/kairo-agent/src/gui/x11.rs` | `cargo test -p kairo-agent` (5 X11 tests incl. snapshot) | Damage tiles in `raw_rgba` by default, opt-in H.264 per surface when an encoder exists; resize/DPI/orientation, IME input, WM readiness gate, and on-demand `SurfaceSnapshot` stills for switcher cards (`engineering/SURFACE_PREVIEWS.md`). Wayland backend tracks surfaces but returns `CapabilityUnavailable` for snapshots. |
| **GPU / Media / Notifications** | PARTIAL / STUB | `apps/kairo-agent/src/{gpu,media,notification}.rs` | `TEST_MATRIX.md` gate 13 | GPU detection real, `start_stream` stub; `media` uses `playerctl` only; `notification` in-memory stub. |
| **Observability & CLI (`kairo-cli`)** | TESTED | `apps/kairo-agent/src/logging.rs`, `apps/kairo-cli` | `TEST_MATRIX.md` gate 13 | Daily rotated logs, JSON option, `session_id` spans; CLI tests pass historically. |
| **CI — Rust backend** | CONFIGURED (Phase 0) | `.github/workflows/rust-ci.yml` | Pending push to GitHub Actions | Runs `fmt`, `clippy -D warnings`, `check`, `test` with `protoc` + headless X11 test deps. |
| **Web client & TS runtime (`kairo-web`, `kairo-runtime`)** | FROZEN | `apps/kairo-web`, `packages/kairo-runtime` | `pnpm typecheck` **PASS** (2026-12-10); 0 tests | Contains simulated boot/local fallbacks and opcode drift; preserved without deletion, no new features. |
| **Desktop shell (`kairo-desktop`)** | FROZEN | `apps/kairo-desktop` | Excluded from root `Cargo.toml` | Preserved standalone via `[workspace]` in `src-tauri/Cargo.toml`; unblocks root `cargo check --workspace`. |
| **Android client (`kairo-android`, `kairo-client-ffi`)** | IMPLEMENTED (UNTESTED ON DEVICE) | `apps/kairo-android`, `crates/kairo-client-ffi` | `./gradlew :app:assembleDebug` green; Rust FFI e2e tests pass; **no instrumented Android test yet** | Kotlin + Compose shell, UniFFI bindings + 3-ABI `libkairo_client_ffi.so`; host activities for Files/Terminal/System, real X11 window switcher, snapshot previews. Not verified on the Redmi 9 Power. |
