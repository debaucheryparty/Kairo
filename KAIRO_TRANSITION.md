# Kairo Transition Report (`KAIRO_TRANSITION.md`)

**Status:** Proposal awaiting approval (no code or roadmap files modified yet)  
**Target Repo State Inspected:** `main` @ `21e7d19`  
**Rule of Evidence:** Every statement in **Part 1** and **Part 2** is verified from repository files or direct command output (`pnpm typecheck` on 2026-12-10; historical Rust runs cited from [`engineering/TEST_MATRIX.md`](engineering/TEST_MATRIX.md)). **Parts 3–6** are architectural proposals.

---

## 1. Verified Repository Baseline

### 1.1 Workspace Inventory & Current Health

| Component | Path | Verified Role & Key Findings | Status |
|---|---|---|---|
| **Common** | `crates/kairo-common` | `KairoId`, `CommonError`, workspace lints (`unsafe_code = "deny"`, `unwrap_used = "deny"`). | Clean, tested (5 unit tests in `TEST_MATRIX.md`). |
| **Protocol** | `crates/kairo-protocol` + `proto/kairo/v1/*.proto` | 13 `.proto` files compiled via `prost`/`prost-build`; 20-byte framing header (`KR`, `version = 1`, `MAX_MESSAGE_LEN = 16 MiB`). | Solid wire foundation (3 unit tests in `TEST_MATRIX.md`). |
| **Transport** | `crates/kairo-transport` | WebSocket (`tokio-tungstenite` + `rustls-tls-native-roots`), `ReverseTunnelClient` (`tunnel.rs`, 352 LOC) multiplexing `VirtualStream`s, fallback probes. | Reusable (5 unit tests in `TEST_MATRIX.md`). |
| **Discovery** | `crates/kairo-discovery` | Read-only `SystemProfile` probe (`os_info`, `hardware`, `packages`, `init`, `display` via `WAYLAND_DISPLAY`/`DISPLAY`, `privileges`, `isolation` checking cgroup v1/v2, userns, and AppArmor `apparmor_restrict_unprivileged_userns`). `os_info.rs:75` still hardcodes `native_adapter_available = false` (overridden in `session.rs`). | Tested (35 unit tests), Linux-focused, missing encoder/audio/compositor/Windows probes. |
| **Bridge** | `crates/kairo-bridge` | Trait-based `PlatformAdapter` (`ServiceOps`, `PackageOps`, `ProcessOps`, `CommandRunner`). Implements Linux `apt`/`pacman`, `systemd`/`openrc`, and `CommonProcessManager`; non-Linux or `dnf` returns `Unsupported*`. | Clean seam (11 tests w/ mocks); missing `dnf`, Windows, display/input/audio/app traits. |
| **Core** | `crates/kairo-core` | `ManagedUserspace` (tiered isolation + non-root layout), SHA-256 checksummed state store (`state.rs`), symlink/canonicalization-safe `FilesystemApi` (`ExecutionTarget::{Host, Managed}`), real package installer w/ receipts/rollback, `ServiceSupervisor` (`runtime.rs`, single-PID `libc::kill` stop), `config.rs`, `dots.rs`, `auth.rs` (`OperationLevel::Read` currently returns `Ok(())`), `audit.rs`. | Strongest asset (15 tests), **currently only exposed to `kairo-cli`, not over `kairo-protocol`**. |
| **Agent** | `apps/kairo-agent` | WS + reverse-tunnel server (`server.rs`), auth rate limiter (5 fails/60s -> 300s lockout), `Session` (`session.rs`, 1,423 LOC), PTY (`pty.rs`), `AppManager` (`.desktop` scanner + singleton GUI backend), `GpuManager` (NVIDIA/DRM probe + stub streams), `MediaManager` (`playerctl` only), `NotificationManager` (in-memory stub). | Working core (14 unit + 25 integration tests), **has security/wiring drift (see §1.2)**. |
| **Remote GUI** | `apps/kairo-agent/src/gui/x11.rs` | Spawns headless `Xvfb` (`1920x1080x24`, `:100..250`), forces `GDK_BACKEND=x11`/`QT_QPA_PLATFORM=xcb`, clears `WAYLAND_DISPLAY`, polls `x11rb` `damage` + `get_image(Z_PIXMAP)`, converts BGRA->RGBA and sends **uncompressed `raw_rgba`** frames. | Verified working for simple X11 (`xterm`), **unusable over mobile links** (~8 MB/frame). |
| **CLI** | `apps/kairo-cli` | Drives `KairoCore` locally (packages, services, userspace, config, dots, audit). | Tested (included in `TEST_MATRIX.md` gate 12). |
| **Desktop App** | `apps/kairo-desktop` | Tauri v2 wrapper + `kairo-backend` sidecar in `tauri.conf.json`. `binaries/` only has an empty `kairo-backend-aarch64-apple-darwin` placeholder (Linux `cargo check --workspace` fails unless `kairo-agent` is copied into `binaries/`). | Desktop-only artifact; blocks clean workspace builds on Linux. |
| **Web Client** | `apps/kairo-web` | React 19 + Tailwind 4 + Material 3 + `@xterm/xterm` "end-4/Hyprland" browser desktop shell (`Desktop`, `Dock`, `TopBar`, `Workspaces`, `WindowManager`, `RemoteSurfaceViewer`). | `pnpm typecheck` **PASS (exit 0)** verified on 2026-12-10; **0 tests**; contains simulated UX & local storage leaks (see §1.2). |
| **TS Runtime** | `packages/kairo-runtime` | Hand-rolled protobuf codec (`protocol.ts`) + 20-byte envelope (`envelope.ts`) + `ResilientTransport`. | `pnpm typecheck` **PASS**, **0 tests**, **drifted from `.proto`** (missing opcodes `62..64`, ignores `system_profile` in `HandshakeAck`). |
| **CI & Install** | `.github/workflows/desktop-release.yml`, `scripts/install.sh` | CI only builds Tauri desktop bundles on tags. `install.sh` expects root + `systemd` + GitHub `kairo-agent-$TARGET.tar.gz` release assets (which CI does not build). | No PR test CI, no Linux agent release artifacts, no Android APK CI. |

> **Test Note:** `pnpm typecheck` was directly run and passed (`tsc --noEmit` exit 0). Full `cargo test --workspace` was **not** re-run on this machine due to `/data` having 1.8 GiB free; [`engineering/TEST_MATRIX.md`](engineering/TEST_MATRIX.md) records the last verified run at 149 Windows / 154 Linux tests passing (2026-11-12).

### 1.2 Verified Defects, Drift & Conflicts with the Revised Vision

1. **Superseded Roadmap (`engineering/KAIRO_OS.md`, `MASTER_ROADMAP.md` ADR-0012..0015):** The prior 2026-11-20 plan locked Kairo into a **browser-only (`apps/kairo-web`)** UI streaming a full **sway + wayvnc + noVNC** container desktop. That conflicts directly with the new mobile-first Pixel/Android shell operating the native host OS without wrapping it in a simulated desktop.
2. **Legacy Agent Filesystem Bypass (`apps/kairo-agent/src/session.rs`):** `Session` still uses legacy `apps/kairo-agent/src/fs.rs` (`FilesystemHandler`), which only rejects `..` and lacks symlink canonicalization, ignoring `KairoCore::fs()` (`crates/kairo-core/src/fs.rs`) which already implements traversal-safe canonical checks and `ExecutionTarget::{Host, Managed}`.
3. **Plaintext Token Log & Unimplemented Agent TLS (`apps/kairo-agent/src/server.rs`):**
   - `server.rs:116` logs `auth_token = ?self.config.auth_token`, printing the `Option<String>` token in plaintext and bypassing `AgentConfig`'s redacted `Debug` implementation.
   - `AgentConfig` defines `tls_cert`/`tls_key` (`config.rs`), but `Server::run` binds plain TCP + `accept_async` without TLS.
   - Tokens have no expiry or per-session revocation, and `PermissionManager::require_level(OperationLevel::Read)` returns `Ok(())` unconditionally (`crates/kairo-core/src/auth.rs:48`).
4. **Mobile-Hostile Graphics & Input Pipeline (`apps/kairo-agent/src/gui/x11.rs`, `gpu.rs`):**
   - Sends uncompressed `raw_rgba` over WebSocket (`RawSurfaceFrame`), saturating mobile LTE/Wi-Fi and stressing 4 GB RAM devices.
   - Hardcodes `1920x1080` `Xvfb`, provides no window manager (floating/unmanaged chrome, hardcoded `--force-device-scale-factor=1.25`), and forces apps off Wayland (`env_remove("WAYLAND_DISPLAY")`).
   - `KeycodeMapper` handles ASCII/navigation XTEST keys only — no Android IME Unicode/compose/text-commit injection, no touch/pinch/drag-scroll mapping, no audio, no clipboard sync.
   - `GpuManager::start_stream` and `get_stream_stats` (`gpu.rs`) are non-functional stubs (`"kairo-gpu://stream/{id}"`).
5. **Simulated & Browser-Coupled UX in `apps/kairo-web`:**
   - `BootScreen.tsx` plays timed fake SSH/provisioning steps.
   - `AddServerModal.tsx` prompts for SSH credentials (`port 22`, password/key), whereas `kairo-agent` speaks token-authenticated Kairo WebSocket/Tunnel (`port 9600`), not SSH.
   - `lib/api/server.ts` falls back to browser `IndexedDB` + hardcoded `"Local Ubuntu (WSL)"` / `username: "sahil"`; `storage/db.ts` writes `authToken` to `localStorage`; `TrashApp.tsx` and `SettingsApp.tsx` (wallpaper/bar) store fake browser-local state; `BrowserApp.tsx` embeds a local `<iframe>`.
6. **Agent/Core Gaps for Real Remote OS Operations:**
   - `AppManager` holds a single global `RemoteGuiBackend` shared across sessions; `launch_app` returns an empty `surface_id`.
   - `NotificationManager` is an in-memory stub disconnected from host D-Bus (`org.freedesktop.Notifications`).
   - `MediaManager` invokes `playerctl` only (no bidirectional audio stream).
   - `system.rs` shells out directly to `docker` CLI outside `kairo-bridge`.
   - `ServiceSupervisor::stop_service` signals only the root PID (`libc::kill`), risking orphaned child processes unless moved to process groups/cgroups.

---

## 2. Component Classification Matrix

| Bucket | Verified Components | Disposition |
|---|---|---|
| **Reusable (Keep / Extend)** | `kairo-common`, `kairo-protocol` framing + `proto/kairo/v1/*.proto`, `kairo-transport` (WS + `ReverseTunnelClient`), `kairo-core` (`ManagedUserspace`, `FilesystemApi`, `package/*`, `ServiceSupervisor`, `config`, `dots`, `audit`, `state`), `kairo-discovery` (`hardware`, `isolation`, `packages`, `init`, `privileges`), `kairo-bridge` trait model + `apt`/`pacman`/`systemd`/`openrc`, `apps/kairo-agent` (`server` rate-limiter, `session` latest-wins frame queue, `pty`, `app_manager` `.desktop` scanner, `gpu` NVML/DRM detection), `apps/kairo-cli`. | Retain intact; preserve existing Rust unit/integration suites. |
| **Incompatible (Replace / Re-architect)** | `gui/x11.rs` raw uncompressed `Xvfb` `1920x1080` `raw_rgba` pixel loop as primary mobile stream; `apps/kairo-web` React desktop-in-browser shell (`Desktop`/`Dock`/`Workspaces`/`WindowManager`) as primary client; `apps/kairo-desktop` Tauri sidecar wrapper; `packages/kairo-runtime` hand-rolled TS protobuf codec as Android transport. | Freeze/demote `kairo-web` & `kairo-desktop`; do not build Android around Tauri/WebView or raw RGBA. |
| **Obsolete (Retire Gradually, Do Not Delete Yet)** | `engineering/KAIRO_OS.md` & `MASTER_ROADMAP.md` M10–M20 sway/noVNC web roadmap; `apps/kairo-agent/src/fs.rs` (superseded by `core.fs()`); fake `BootScreen`/`IndexedDB` WSL mock/`TrashApp`/`BrowserApp` iframe in `kairo-web`; stubbed `gpu.rs` `kairo-gpu://` URL generator; `docker` shell-outs in `system.rs` (migrate behind service/runtime traits). | Mark deprecated once replacements pass tests; zero deletion during transition approval. |
| **Missing (Must Build)** | **Kairo Mobile (Android)** app (Kotlin + Jetpack Compose + Rust FFI `cargo-ndk`/`uniffi` client); **Kairo OS** Pixel-inspired mobile shell (Launcher, Multitasking/App Switcher, Remote Files, Notifications, Quick Settings); **Kairo Graphics** hardware/software **H.264/VP8** frame encoder + `MediaCodec` zero-copy Android `Surface` decoder; **Wayland headless compositor backend** (with XWayland fallback) + dynamic viewport/DPI/rotation resize; **Adaptive Application Layer** (touch->pointer/scroll, Android IME->Wayland text-input / XTEST, app discovery metadata/icons, orientation hints); **Audio stream** (PipeWire/Pulse -> Opus); **Host Notification D-Bus bridge**; **System/Session APIs** exposing `KairoCore` over `kairo-protocol`; **Platform Adapters** for `dnf` & Windows (`DXGI`/WGC, Win32 services/packages); **GitHub Actions CI** for `cargo test`, `kairo-agent` Linux tarballs, and Android APKs. | Implement incrementally per Part 6. |

---

## 3. Architectural Alignment with Revised Kairo Vision

```
┌────────────────────────────────────────────────────────────────────────────┐
│ Android Device (Snapdragon 662 / 4 GB RAM)                                 │
│  ┌──────────────────────────────┐   ┌───────────────────────────────────┐  │
│  │ Kairo OS (Jetpack Compose)   │   │ Kairo Mobile Connectivity Layer   │  │
│  │ • Pixel Launcher / Drawer    │   │ • Saved VPS Profiles (Android     │  │
│  │ • Multitasking Surface Cards │   │   Keystore-encrypted credentials) │  │
│  │ • Native Files / Settings    │   │ • Direct WSS/TLS or Reverse Tunnel│  │
│  │ • Host Notification Mirror   │   │ • SSH Bootstrapper (opt. initial  │  │
│  └──────────────┬───────────────┘   │   agent install only, zero infra) │  │
│                 │                   └─────────────────┬─────────────────┘  │
│  ┌──────────────▼─────────────────────────────────────▼─────────────────┐  │
│  │ Kairo Client Core (Rust via UniFFI + Android MediaCodec / AudioTrack)│  │
│  │ • Shared kairo-protocol + kairo-transport (no codec drift)           │  │
│  │ • Hardware H.264 MediaCodec -> SurfaceView/SurfaceControl (0-copy)   │  │
│  │ • Adaptive Input: Touch/IME/Gestures -> Kairo Input + Surface Resize │  │
│  └──────────────────────────────────┬───────────────────────────────────┘  │
└─────────────────────────────────────┼──────────────────────────────────────┘
                                      │ WSS (TLS) or Reverse Tunnel (e2e)
┌─────────────────────────────────────▼──────────────────────────────────────┐
│ Remote Host / VPS (Native OS Preserved — Linux First, Windows Ready)       │
│  ┌──────────────────────────────────────────────────────────────────────┐  │
│  │ kairo-agent (Session / Surface Coordinator / Auth / Rate-Limiter)    │  │
│  └───┬────────────────────┬───────────────────────┬─────────────────────┘  │
│      │                    │                       │                        │
│  ┌───▼────────────┐  ┌────▼──────────────┐  ┌─────▼─────────────────────┐  │
│  │ Kairo Core     │  │ Platform Adapters │  │ Kairo Graphics & Adaptive │  │
│  │ • Host &       │  │ (kairo-bridge)    │  │ • Headless Wayland +      │  │
│  │   Managed FS   │  │ • Linux: systemd/ │  │   XWayland per-app/desktop│  │
│  │ • Config/Dots  │  │   openrc, apt/    │  │ • VAAPI/NVENC/x264/openh2 │ │
│  │ • Pkg/Service  │  │   pacman (+dnf)   │  │   64 -> NAL stream        │  │
│  │   Supervisor   │  │ • D-Bus Notif &   │  │ • Viewport/DPI/Orientation│  │
│  │ • Audit & Auth │  │   PipeWire Audio  │  │ • Wayland text-input/IME  │  │
│  └────────────────┘  │ • Future: Windows │  │ • App discovery + icons   │  │
│                      └───────────────────┘  └───────────────────────────┘  │
└────────────────────────────────────────────────────────────────────────────┘
```

### How Existing Subsystems Map

1. **Kairo Mobile -> `kairo-transport` + New Android Connectivity Layer:**
   - Keep `kairo-transport`'s 20-byte framing and `ReverseTunnelClient` so VPS machines behind NAT still work with zero mandatory relay costs (user-hosted relay or direct TLS WebSocket / WireGuard / Tailscale / SSH local port forward).
   - Provide an optional one-time **SSH bootstrapper** inside Kairo Mobile (e.g., `russh` in Rust FFI) solely to install/start `kairo-agent` on a fresh VPS and retrieve its enrollment token — eliminating fake `BootScreen` animations and broken curl-only onboarding.
2. **Kairo OS -> Native Android Shell Replacing `kairo-web` Chrome:**
   - The Pixel-inspired launcher, app drawer, dynamic wallpaper colors, notifications, multitasking cards, file manager, and settings live **natively on Android** (reusing Material 3 + Lawnchair/Launcher3 UI patterns), backed by live RPCs to `kairo-agent`. Every app opened from the launcher is a **real remote host application** (plus native Android views over real remote APIs like Files, Terminal PTY, System/Service Settings, and Notifications).
3. **Kairo Core -> Unified System Control Plane:**
   - Expose existing `KairoCore` capabilities (`fs`, `packages`, `services`, `config`, `dots`, `userspace`, `audit`) through additive `kairo-protocol` opcodes so mobile clients and `kairo-cli` share identical semantics and audit logs.
4. **Platform Adapters -> Extended `kairo-bridge` + `kairo-discovery`:**
   - Keep `ServiceOps`/`PackageOps`/`ProcessOps` traits; add `DisplayBackend`, `InputInjector`, `AudioBackend`, `NotificationBackend`, and `AppCatalog` traits inside a clean adapter boundary so Linux (`Wayland/XWayland`, `D-Bus`, `PipeWire`, `apt`/`pacman`/`dnf`) can later sit cleanly alongside a Windows adapter (`DXGI`/`WGC`, Win32 `SendInput`, WASAPI, `winget`/SCM).
5. **Kairo Graphics + Adaptive Application Layer -> Replacing `raw_rgba` X11 Polling:**
   - Replace uncompressed `raw_rgba` polling with an **encoded video surface pipeline** (hardware NVENC/VAAPI where available, fast CPU `openh264`/`x264` ultrafast zero-latency baseline fallback where headless VPS has no GPU) wrapped into existing `SurfaceFrame` (`codec = "h264-annexb"`, NAL packets, `damage_rects` optional/dirty hint, `latest-wins` queue already in `session.rs`).
   - Add per-surface **negotiated geometry (`width`, `height`, `scale_dpi`, `orientation`)**: when the phone rotates or resizes a split/pip card, the client sends a resize event -> remote compositor resizes the app window/output rather than shrinking a fixed `1920x1080` desktop.
   - Adapt Android touch/gestures into remote pointer/drag/wheel events and route Android keyboard/IME commits via Unicode/text-input protocol messages rather than raw X11 scan codes alone.

---

## 4. Minimum Changes Required to Transition Existing Code

These surgical edits prepare the Rust backend without breaking existing tests or deleting `kairo-web`/`kairo-desktop`:

1. **Fix Security & Wiring Drift in `apps/kairo-agent` & `crates/kairo-core`:**
   - Remove plaintext `auth_token` logging in [`server.rs:116`](apps/kairo-agent/src/server.rs#L112-L119); wire `rustls` TLS acceptance when `tls_cert`+`tls_key` are configured (keep plain WS fallback only when explicitly unbound/loopback/tunneled).
   - Route `session.rs` file opcodes (`Read/Write/List/Watch/Delete`) through `self.core.fs()` (`ExecutionTarget::Host`) instead of legacy `apps/kairo-agent/src/fs.rs`, immediately closing the symlink escape gap while keeping `FilesystemHandler` temporarily for backward test compatibility.
   - Tighten `crates/kairo-core/src/auth.rs` so `OperationLevel::Read` verifies authenticated session actor identity, and issue scoped session tokens with expiry/revocation.
   - Update [`ServiceSupervisor`](crates/kairo-core/src/runtime.rs) to spawn services in a new process group (`setsid`/`setpgid`) and terminate the process group (`-pid`).
2. **Make `kairo-discovery` & `kairo-protocol` Transition-Ready (Additive Only):**
   - Fix `os_info.rs:75` stale `native_adapter_available` flag and extend `SystemProfile` (`discovery.proto`) with compositor (`wayland`/`x11`), GPU encoders (`vaapi`/`nvenc`/`software`), audio (`pipewire`/`pulse`), and D-Bus availability.
   - Add backward-compatible opcodes/messages to `proto/kairo/v1/` (without breaking `version = 1` handshake):
     - `TextCommitEvent` / `TouchEvent` / `ClipboardSync` in `app.proto`.
     - `ResizeSurfaceRequest` carrying `scale_dpi` and `orientation`.
     - Encoded frame metadata (`keyframe`, `codec`, `pts_us`) on `SurfaceFrame` (keeping `"raw_rgba"` valid for legacy tests).
     - `Core*` opcodes exposing `KairoCore` packages/services/config/dots/audit to `Kairo OS` Settings.
     - App icon bytes/hash in `AppEntry` (`app.proto`) for the Pixel Launcher drawer.
3. **Introduce `VideoEncoder` & Dynamic Surface Sizing in `apps/kairo-agent/src/gui/`:**
   - Extract frame capture (`CaptureSource`) from frame encoding (`FrameEncoder`: `RawRgbaEncoder` for tests + `H264Encoder` via FFmpeg/x264/OpenH264 CLI or crate).
   - Add a **Wayland headless compositor backend** (e.g., headless `wlroots`/`cage`/`labwc` or `gamescope`/`sway` scoped *per-app output*, with `Xvfb` + lightweight WM fallback when Wayland isn't available) so each app runs in a phone-aspect-ratio resizable window with proper DPI scaling (`GDK_SCALE`, `QT_SCALE_FACTOR`, Wayland fractional scale) instead of fixed `1920x1080`.
   - Scope GUI surfaces per `Session` (or tracked ownership) in `AppManager` and populate `surface_id` deterministically on launch.
4. **Decouple Workspace Builds & Fix Installer (`scripts/install.sh` + CI):**
   - Exclude `apps/kairo-desktop` from default workspace checks when the Tauri sidecar binary isn't present (or check `kairo-agent` + workspace crates explicitly in CI) so Linux and GitHub Actions build cleanly.
   - Update `scripts/install.sh` to support both rootless user (`~/.local/bin` + `systemctl --user`) and root (`systemd`) installs once GitHub Actions publishes `kairo-agent-x86_64-unknown-linux-gnu.tar.gz` and `aarch64-unknown-linux-gnu.tar.gz`.
5. **Freeze Fake Flows in `apps/kairo-web`:**
   - Do not delete `apps/kairo-web` yet, but freeze new desktop-shell features; sync `packages/kairo-runtime` opcodes only if web debug client remains needed during early agent bring-up.

---

## 5. Practical Mobile Application Foundation (Android / SD 662 / 4 GB RAM)

### 5.1 Evaluation of AOSP & Lawnchair Components

| Source / Component | License | Practical to Reuse? | Assessment for Kairo OS (SD 662 / 4 GB RAM) |
|---|---|---|---|
| **Lawnchair Workspace / Launcher3 fork** | Apache-2.0 | **Patterns & UI specs only (Selective)** | Lawnchair (`LawnchairLauncher/lawnchair`) is a heavy full AOSP `Launcher3` Android Gradle/Soong build coupled to `Quickstep` (`com.android.launcher3`, system Recents permissions, hidden AOSP APIs, icon-pack loaders). Forking all of Lawnchair adds huge build weight and breaks unprivileged APK builds on GitHub Actions. **Recommended:** Extract/mirror Lawnchair's UX patterns (At-a-Glance header, search dock, themed icons, folder sheets, grid metrics) in clean **Jetpack Compose + Material 3**, and optionally import only lightweight standalone icon-pack/Monet helper logic (Apache-2.0). |
| **AOSP `Launcher3` / `ROLE_HOME`** | Apache-2.0 | **Role Intent only** | Declare `CATEGORY_HOME` optionally so users *can* set Kairo OS as their Android launcher if desired, while functioning primarily as a **normal unprivileged app** (no root, no `privileged_app` signature needed). |
| **AOSP `MediaCodec` + `SurfaceView`** | Android SDK | **Yes — Mandatory Core** | Snapdragon 662 (Adreno 610 + Qualcomm Venus hardware video block) decodes 1080p H.264/HEVC in hardware with minimal CPU/RAM (<30 MB). Render NAL frames straight to `SurfaceView`/`SurfaceHolder` with zero CPU pixel copies (unlike WebView `<canvas>`). |
| **AOSP `InputConnection` / `SoftwareKeyboardController`** | Android SDK | **Yes — Mandatory Core** | Captures Android IME composition, predictive text, backspace, and hardware keyboard events, translating them to Kairo `TextCommitEvent` / `KeyEvent` instead of broken scan-code heuristics. |
| **Material 3 + `material-color-utilities`** | Apache-2.0 | **Yes — Core UI** | Provides authentic Android 14/15 Pixel look (`dynamicLightColorScheme` / `dynamicDarkColorScheme` on Android 12+, fallback seed palette on older/custom ROMs) at negligible RAM cost. |
| **AOSP `WindowManager` Jetpack (`androidx.window`)** | Apache-2.0 | **Yes — Adaptive Layout** | Gives display insets, IME height, fold/tablet/landscape breakpoints so remote app surfaces automatically compute exact pixel size & DPI. |

### 5.2 Recommended Android Client Stack (Built & Tested Without a Laptop)

- **UI & Shell (`apps/kairo-android`):** Kotlin + Jetpack Compose (Material 3 Dynamic Color) + Navigation + `SurfaceView` for remote surfaces. Zero WebView/Chromium overhead (saves ~250–400 MB RAM vs Tauri/PWA on a 4 GB SD 662 phone).
- **Shared Core (`crates/kairo-client-ffi`):** Small Rust library wrapping `kairo-protocol` + `kairo-transport` + `russh` (optional SSH bootstrap) exposed via **UniFFI** (Kotlin bindings) and compiled with `cargo-ndk` for `arm64-v8a` (SD 662) + `x86_64` (CI/emulator).
  - Guarantees **zero protocol drift** between `kairo-agent` and Android.
  - Keeps WebSocket I/O, framing, keepalive, reconnect backoff, and `latest-wins` NAL buffering in native Rust outside JVM GC pauses.
- **Memory & Thermal Guardrails for Snapdragon 662 (4 GB RAM):**
  - Target 720p–1080p scaled remote surfaces @ 30–60 fps adaptive bitrate (1–4 Mbps H.264 High/Constrained Baseline).
  - **1 active foreground stream + paused snapshot thumbnails** for background remote apps in the Kairo OS app switcher (never decode 5 background video streams simultaneously).
  - Cap decoded/pending NAL queue depth to `2` frames (`latest-wins` drop policy, mirroring `session.rs`).
- **Phone-Only Development & Zero-Cost Infrastructure Workflow:**
  - All Rust + Android APK builds run automatically in **GitHub Actions** (`ubuntu-latest`, free tier):
    1. `rust-ci.yml`: `cargo fmt --check`, `cargo clippy -D warnings`, `cargo test --workspace --exclude kairo-desktop`.
    2. `release-agent.yml`: static/glibc `kairo-agent` binaries for `x86_64` & `aarch64` Linux attached to GitHub Releases.
    3. `android-ci.yml`: builds `kairo-client-ffi` via `cargo-ndk` + Gradle `assembleDebug` (signed debug/nightly APK artifact downloadable directly on the phone) and tagged `assembleRelease` APK.
  - Connectivity incurs **$0 mandatory cloud cost**: direct TLS/WS to user's VPS, SSH local tunnel, Tailscale/WireGuard mesh, or optional self-hosted `kairo-relay` (`crates/kairo-transport` tunnel).

---

## 6. Incremental Migration Plan (Supersedes `MASTER_ROADMAP.md` M10–M20)

Each phase is small, shippable, and tested on real Linux VPS/Debian servers + Android APK artifacts before advancing.

| Phase | Goal | Key Deliverables | Exit Gate |
|---|---|---|---|
| **Phase 0: Baseline Hygiene & CI** | Clean builds, security fixes, automated builds on GitHub Actions. | Fix `server.rs:116` token log; wire `session.rs` to `core.fs()`; guard `auth.rs` `Read` checks; fix `ServiceSupervisor` process-group stop; add `rust-ci.yml` + `agent-release.yml` (producing `kairo-agent` tarballs for `install.sh`); mark old roadmap superseded. | Existing Rust tests pass in GH Actions; `install.sh` installs a real CI-built `kairo-agent` cleanly on Debian/Ubuntu VPS. |
| **Phase 1: Core RPC & Discovery Alignment** | Expose full real-OS APIs & accurate host capabilities over `kairo-protocol`. | Additive `proto/kairo/v1` messages (Core packages/services/config/dots/audit, app icons, compositor/encoder capabilities, resize w/ DPI & orientation, IME `TextCommitEvent`); fix `os_info.rs:75`; add `dnf` adapter in `kairo-bridge`. | Integration tests verify remote client can list/manage real host files, packages, services, and `SystemProfile` capabilities over WS. |
| **Phase 2: Encoded Graphics & Adaptive Linux Backend** | Replace `raw_rgba` bottleneck with adaptive, mobile-sized H.264 streams. | `FrameEncoder` trait (`H264` NAL stream + legacy `raw_rgba` fallback); per-surface headless Wayland compositor backend (`cage`/`wlroots`/XWayland) with `Xvfb` fallback; dynamic output resize/DPI (`GDK_SCALE`/`QT_SCALE_FACTOR`); Android-ready Unicode/touch->pointer/scroll injection. | Live Linux VPS test streams real GUI app (`xterm`/Firefox) at phone portrait dimensions in H.264 < 3 Mbps with resize & Unicode input working. |
| **Phase 3: Kairo Mobile Foundation (Android APK)** | Connect from Snapdragon 662 phone to real VPS with hardware video decode. | `crates/kairo-client-ffi` (UniFFI + `cargo-ndk`); `apps/kairo-android` Kotlin/Compose app; Android Keystore saved machines + token/optional SSH agent bootstrap; `MediaCodec` H.264 `SurfaceView` renderer + touch/IME input loop; `android-ci.yml` APK builds. | Phone installs CI APK, connects to VPS, authenticates, opens PTY terminal + 1 hardware-decoded remote GUI app smoothly within <250 MB client RAM. |
| **Phase 4: Kairo OS Pixel Shell & Native Integrations** | Turn the mobile app into a cohesive Pixel-inspired OS over the real VPS. | Compose Material 3 Dynamic Color shell (Lawnchair-inspired launcher/app drawer with real remote `.desktop` apps & icons, multitasking card switcher pausing inactive streams, native remote Files browser, Host Settings/Services view); Host D-Bus notification mirror -> Android notifications; clipboard sync; PipeWire/Pulse -> Opus audio playback. | Full daily-driver phone test: launch/switch multiple remote Linux apps, edit/transfer host files, receive host notifications, hear remote audio, zero fake/simulated views. |
| **Phase 5: Hardening & Windows Adapter Readiness** | Production TLS, isolation polish, and cross-OS adapter verification. | Native TLS termination in `kairo-agent` (`tls_cert`/`tls_key`) + scoped expiring tokens; `kairo-bridge` + `DisplayBackend`/`InputInjector` Windows native implementation plan/prototype (`DXGI`/WGC, `SendInput`, Win32 SCM/winget); performance/memory soak benchmark on SD 662 + 4 GB RAM. | TLS end-to-end verified; memory/battery target met on SD 662; Linux & Windows compile/adapter contracts cleanly separated. |

---

## 7. Open Decisions Before Phase 0 Implementation

1. **Primary Encoder Dependency on Linux VPS:** Prefer bundling/calling system `ffmpeg`/`x264` (zero Rust C-sys build headaches on GitHub Actions, easy install via `apt`/`dnf`) vs linking `openh264`/`x264-rs` into `kairo-agent`? *(Recommendation: runtime `ffmpeg`/VAAPI/NVENC pipeline with `openh264` fallback or clean subprocess pipe first for fast Phase 2 delivery.)*
2. **Legacy `apps/kairo-web` & `apps/kairo-desktop`:** Confirm keeping them frozen on disk (excluded from default CI fail gates) until Phase 4 Android parity, rather than archiving/removing them now.
3. **Android Min/Target SDK:** Confirm targeting `minSdk = 29` (Android 10, covers virtually all SD 662 devices, guaranteed `MediaCodec` + modern Keystore) and `targetSdk = 35`.

*Waiting for your approval before implementing Phase 0.*
