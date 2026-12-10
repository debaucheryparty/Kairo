# Kairo Architecture

This document records the **verified current codebase** (`main` @ `21e7d19` + Phase 0 workspace decoupling) alongside the **approved target architecture** ([`../KAIRO_TRANSITION.md`](../KAIRO_TRANSITION.md), **ADR-0016**).

## System Overview (Target Alignment)

```
┌──────────────────────────────────────────┐        ┌──────────────────────────────────────────┐
│ Android Client (SD 662 / 4 GB RAM)       │        │ Remote Host / VPS (Native OS Preserved)  │
│  • Kairo Mobile (Saved VPS, Android      │        │  kairo-agent                             │
│    Keystore, verified SSH onboarding)    │◄──────►│   ├─ Session / Auth / Rate-Limiter       │
│  • Kairo OS Shell (Kotlin + Compose +    │  TLS   │   ├─ KairoCore (ManagedUserspace,        │
│    Material 3 + selective Lawnchair UX)  │  WS /  │   │   Host/Managed FS, Pkg, Svc, Config,  │
│  • MediaCodec SurfaceView (codec-aware   │ Tunnel │   │   Dots, Audit)                        │
│    GOP buffering + keyframe recovery)    │        │   ├─ Platform Adapters (kairo-bridge)    │
│  • Shared Rust Core (kairo-client-ffi,   │        │   └─ Kairo Graphics & Adaptive Input     │
│    UniFFI — gated on Phase 1 CI spike)   │        │       (X11/Xvfb H.264 first -> Wayland)    │
└──────────────────────────────────────────┘        └──────────────────────────────────────────┘

Frozen (Preserved on Disk, Excluded from Active Roadmap):
  • apps/kairo-web + packages/kairo-runtime
  • apps/kairo-desktop (excluded from root Cargo.toml workspace)
```

Kairo operates real remote operating systems (Linux first; cross-platform adapter traits preserved) without replacing or re-imaging the host OS. Kairo also maintains an optional **managed userspace** separable from host resources via `ExecutionTarget::{Host, Managed}`.

## Verified Component Map (Current Repository)

### Active Rust Workspace (`Cargo.toml`)

| Crate / App | Responsibility | Key Modules & Verified State |
|---|---|---|
| `crates/kairo-common` | Shared IDs & common errors | `id.rs`; workspace lints (`unsafe_code = deny`, `unwrap_used = deny`). |
| `crates/kairo-protocol` | Wire protocol: protobuf + 20-byte header (`KR`, v1, 16 MiB cap) | `message.rs`, `build.rs` (`prost`), 13 `.proto` files in `proto/kairo/v1/`. |
| `crates/kairo-transport` | Connection & NAT traversal | `websocket.rs` (`rustls-tls-native-roots`), `tunnel.rs` (`ReverseTunnelClient`), `fallback.rs`. |
| `crates/kairo-discovery` | Read-only host capability probe -> `SystemProfile` | `os_info.rs` (note: line 75 still hardcodes `native_adapter_available = false`), `init.rs`, `packages.rs`, `privileges.rs`, `isolation.rs`, `display.rs`, `hardware.rs`. |
| `crates/kairo-bridge` | Platform adapter traits behind capability selection | `traits.rs`, `selector.rs`, `package/{apt,pacman,validation}.rs`, `service/{systemd,openrc}.rs`, `common/{runner,process,lock}.rs`. |
| `crates/kairo-core` | Platform-independent core APIs + managed userspace | `auth.rs` (SEC-03 open on `Read`), `audit.rs`, `fs.rs` (canonical/symlink-safe), `package*.rs`, `service.rs` + `runtime.rs`, `config.rs`, `dots.rs`, `userspace.rs`, `state.rs`, `target.rs`. |
| `apps/kairo-agent` | Headless remote host daemon | `server.rs` (rate limit, WS + tunnel, TLS not yet wired), `session.rs` (1,423 LOC), `pty.rs`, `fs.rs` (legacy handler still wired in `session.rs`), `process.rs`, `system.rs`, `app_manager.rs`, `gpu.rs` (detection real, stream stub), `gui/x11.rs` (Xvfb raw RGBA), `media.rs`, `notification.rs`, `logging.rs`. |
| `apps/kairo-cli` | Headless local operator CLI | `main.rs` driving `KairoCore` (`status`, `config`, `pkg`, `svc`, `dots`, `--json`). |

### Frozen Clients (Preserved Without Deletion)

| Path | Role | Phase 0 Status |
|---|---|---|
| `apps/kairo-web` | React 19 + Tailwind 4 browser desktop shell | Frozen (`pnpm typecheck` passes; contains fake boot/local IndexedDB fallbacks; not target client). |
| `packages/kairo-runtime` | Hand-written TS protobuf + WebSocket client | Frozen (opcode enum drifted vs `.proto` — missing `62..64`). |
| `apps/kairo-desktop` | Tauri v2 desktop wrapper + sidecar config | Frozen; excluded from root `Cargo.toml` workspace (keeps standalone `[workspace]` + lints in `src-tauri/Cargo.toml`). |

### Planned Mobile & FFI Additions (Phase 1 / Phase 3+)

| Path | Role | Phase |
|---|---|---|
| `crates/kairo-client-ffi` | Rust UniFFI wrapper over `kairo-protocol` + `kairo-transport` + verified SSH bootstrap | Phase 1 CI spike first; full implementation Phase 3. |
| `apps/kairo-android` | Kotlin + Jetpack Compose + Material 3 app (Kairo Mobile + Kairo OS) | Phase 3–4 (`engineering/ANDROID_BUILD_STRATEGY.md`). |

## Verified Architectural Debts & Phase 1 Blockers

1. **Security blockers before public exposure (details in [`SECURITY_REVIEW.md`](SECURITY_REVIEW.md)):**
   - `server.rs:116` prints `auth_token` via `Option` `Debug`.
   - `tls_cert`/`tls_key` in `AgentConfig` are unused by `Server::run`.
   - Bearer tokens lack expiry/revocation (`SEC-07`); `auth.rs:48` returns `Ok(())` for `OperationLevel::Read` (`SEC-03`).
   - `session.rs` still routes file ops to legacy `apps/kairo-agent/src/fs.rs` instead of symlink-safe `KairoCore::fs()`.
2. **Core RPC gap:** `KairoCore` config/dots/managed-package/managed-service/audit APIs are currently accessible only via `kairo-cli`, not over `kairo-protocol`.
3. **Graphics bottleneck (`gui/x11.rs` + `gpu.rs`):** Sends uncompressed `raw_rgba` over fixed `1920x1080` `Xvfb` without DPI/orientation resize or Android IME text injection; `gpu.rs` streaming is stubbed. Phase 2 upgrades X11/Xvfb first with H.264 encoding and codec-aware buffering + IDR keyframe recovery.
4. **Process teardown (`runtime.rs`):** `ServiceSupervisor` kills only the root PID instead of a process group/cgroup.
5. **Singletons & stubs:** `AppManager` shares one global `RemoteGuiBackend` across sessions; `NotificationManager` is an in-memory stub (needs D-Bus bridge); `MediaManager` invokes `playerctl` only (needs audio stream); `system.rs` shells out directly to `docker`.
