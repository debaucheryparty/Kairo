# Kairo Master Roadmap

**Product Vision:** Kairo is a mobile-first, Pixel-inspired universal graphical computing environment that operates real remote operating systems (Linux first, cross-platform architecture) without replacing or re-imaging the host OS.

**Client Foundation:** Kotlin + Jetpack Compose + Material 3 (with selective Lawnchair / AOSP Launcher3 UX patterns) backed by preserved Rust core/protocol/transport/adapter crates (`crates/*`, `apps/kairo-agent`, `apps/kairo-cli`).

> **Superseded Roadmap Notice:** The previous browser-first (`apps/kairo-web`) and desktop-first (`apps/kairo-desktop` / `sway` + `wayvnc` + `noVNC`) roadmap (`M13–M20` and desktop-scoped `M10` items from 2026-11-20) is **SUPERSEDED** by **ADR-0016**. Completed platform foundations **`M0–M9` are preserved** intact. Existing web and desktop clients are **frozen without deletion**.

---

## Preserved Foundation (`M0–M9` — Complete)

| Milestone | Scope Preserved |
|---|---|
| `M0–M1` | Engineering documentation system, clean Rust workspace baselines |
| `M2` | Managed FS hardening (traversal/symlink containment, atomic writes), audit log |
| `M3` | Persistent `ManagedUserspace` layout + SHA-256 checksummed `state.rs` envelopes |
| `M4` | Declarative versioned `ConfigDocument` engine w/ drift detection & rollback |
| `M5` | Kairo Dots (profiles, `{{var}}` templates, backup/restore, git export/import) |
| `M6` | Transactional managed packages (HTTP/local, SHA-256, zip-slip defense, receipts, rollback) |
| `M7` | Real process `ServiceSupervisor` w/ restart policies, log capture, autostart |
| `M8` | Structured daily-rotated logging (`--log-dir`, `--log-json`), 14-day retention, `session_id` spans |
| `M9` | Headless `kairo` CLI over userspace, config, packages, services, and dots |

---

## Active Migration Plan (`Phases 0–5`)

| Phase | Goal | Mandatory Scope & Exit Gate |
|---|---|---|
| **Phase 0** *(Current)* | **Baseline Preservation & Workspace/CI Hygiene** | 1. Preserve pre-pivot implementation (`backup/pre-mobile-pivot` branch + `pre-mobile-pivot-v0` tag at `21e7d19`).<br>2. Update vision, architecture, roadmap, and security docs; mark browser/desktop roadmap superseded.<br>3. Decouple frozen `apps/kairo-desktop/src-tauri` from root Cargo workspace so `cargo check/test --workspace` passes without Tauri WebKit/sidecar setup.<br>4. Add lightweight GitHub Actions CI (`.github/workflows/rust-ci.yml`) for Rust backend verification.<br>5. Document Android APK build strategy ([`ANDROID_BUILD_STRATEGY.md`](ANDROID_BUILD_STRATEGY.md)) and mandatory Phase 1 security blockers ([`SECURITY_REVIEW.md`](SECURITY_REVIEW.md)). |
| **Phase 1** | **Mandatory Security Blockers, Core RPC & UniFFI CI Validation** | **Hard Gate (no public agent exposure until closed):**<br>1. Remove plaintext `auth_token` logging in `apps/kairo-agent/src/server.rs:116` (`SEC-06`).<br>2. Wire `rustls` TLS listener in `server.rs` using `tls_cert`/`tls_key`.<br>3. Add token expiry & revocation (`SEC-07`) and authenticate `OperationLevel::Read` in `crates/kairo-core/src/auth.rs` (`SEC-03`).<br>4. Route `session.rs` file opcodes through `KairoCore::fs()` (`ExecutionTarget::Host`) instead of legacy `apps/kairo-agent/src/fs.rs` (closing symlink escape gaps).<br>5. Bound socket/command output sizes (`SEC-08`) & move `ServiceSupervisor` teardown to process groups (`setsid`/`setpgid`).<br>6. Expose `KairoCore` APIs & updated `SystemProfile` (`os_info.rs:75` + capability fields) over additive `kairo-protocol` opcodes.<br>7. **UniFFI CI Spike:** Validate minimal `kairo-client-ffi` + `cargo-ndk` (`arm64-v8a`) + `uniffi-bindgen` cross-compile in GitHub Actions *before* extensive FFI implementation. |
| **Phase 2** | **Improved X11/Xvfb Graphics & Adaptive Input** | Improve existing `apps/kairo-agent/src/gui/x11.rs` before attempting a Wayland replacement:<br>1. Replace `raw_rgba` pixel dumps with real encoded H.264 stream (`FrameEncoder` abstraction + codec-aware wire metadata).<br>2. Implement **codec-aware buffering & keyframe (IDR) recovery** rather than blindly dropping dependent P/B-frames.<br>3. Add dynamic per-surface resize, DPI scaling (`GDK_SCALE`/`QT_SCALE_FACTOR`), orientation adaptation, clipboard sync, and Android IME Unicode + touch->pointer/scroll injection.<br>4. Deterministic `surface_id` tracking per session in `AppManager`. |
| **Phase 3** | **Kairo Mobile Foundation (`apps/kairo-android`)** | 1. Kotlin + Jetpack Compose + Material 3 app validated on Snapdragon 662 / 4 GB RAM via GitHub Actions APK builds (`android-ci.yml`).<br>2. Rust FFI client (`kairo-client-ffi`: `kairo-protocol` + `kairo-transport` + TLS + reverse tunnel).<br>3. Saved VPS profiles encrypted via Android Keystore.<br>4. **Real, secure SSH onboarding:** explicit user confirmation before host changes, strict SSH host key/fingerprint verification, real remote `kairo-agent` installation & token retrieval (no fake boot UI).<br>5. Hardware `MediaCodec` + `SurfaceView` renderer with codec-aware GOP buffering & keyframe recovery + PTY terminal + 1 live GUI surface. |
| **Phase 4** | **Kairo OS Pixel Shell & Native Integrations** | 1. Pixel-inspired Compose + Material 3 Dynamic Color shell using selective Lawnchair / AOSP Launcher3 UX patterns (real remote app drawer w/ `.desktop` icons, multitasking card switcher pausing inactive streams at last keyframe, native remote Files & Host Settings/Services views).<br>2. Host D-Bus (`org.freedesktop.Notifications`) notification forwarding.<br>3. Bidirectional clipboard sync and PipeWire/Pulse -> Opus remote audio playback (`AudioTrack`). |
| **Phase 5** | **Wayland Path, Isolation Tiers & Cross-Platform Adapters** | 1. Add headless Wayland compositor backend (`wlroots`/XWayland) behind `DisplayProvider` after X11 encoded streaming is proven.<br>2. Isolation tiers (rootless podman / systemd user scope per `ADR-0014`).<br>3. Windows native adapter design/prototype (`DXGI`/WGC, `SendInput`, Win32 SCM/packages) behind `kairo-bridge` traits (`ADR-0015`).<br>4. SD 662 memory/thermal soak benchmark and release APK signing pipeline. |

---

## Superseded Roadmap Items (`2026-11-20` Archive)

The following items from the prior roadmap are **superseded** and will not be pursued:
- **M10 (desktop sidecar bundling) & M20 (web/desktop OS installer):** Replaced by `kairo-agent` Linux CI tarballs + explicit permission SSH onboarding in Phase 3.
- **M13–M15 (`sway` + `wayvnc` + `noVNC` browser desktop):** Replaced by X11/Xvfb encoded H.264 first (Phase 2) and native Android `MediaCodec` (Phase 3), with Wayland deferred to Phase 5.
- **M18–M19 (`apps/kairo-web` WebCodecs & React desktop shell completion):** `apps/kairo-web` and `apps/kairo-desktop` remain frozen on disk without new feature investment.

---

## Hard Non-Negotiables

1. **No simulated OS or fake apps:** Every app, terminal, file, service, and notification is backed by the real remote host.
2. **Host OS remains intact:** Never re-image or replace the host distribution.
3. **Mobile hardware realism:** Design for Snapdragon 662 (4 GB RAM), phone-only workflows, and zero mandatory server/cloud relay costs.
4. **No premature public exposure:** Agent stays unexposed to untrusted networks until every Phase 1 security blocker is verified closed.
