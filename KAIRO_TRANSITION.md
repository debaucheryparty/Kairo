# Kairo Transition Report

**Status:** Proposal — awaiting approval. No production code was changed to produce this report.
**Date:** 2026-12-13
**Verified baselines**
- Committed baseline: `main` @ `08f9030` ("switch Kairo OS to iOS-style Compose shell…").
- Working tree: 20 modified files (+982/−38) plus 7 new paths (~3,000 lines) from the last interrupted worker swarm. **This tree does not compile** (see §1.2).
- Verification host: instabox machine `yiu` (`m_agrc4mlmmpipcigxpbrigtdhda`), 4 vCPU / 8 GB, Debian 13, Rust 1.99, protoc 3.21.

**Evidence rule:** `[V]` = verified from repository files or a command run during this audit.
`[P]` = architectural proposal, not yet implemented or tested. Nothing in `[P]` has been built.

---

## 0. Verdict

1. **The backend is further along than the docs claim, and the docs are wrong about it.** Agent, protocol, transport, discovery, adapters, managed userspace, PTY, file API and an H.264 surface pipeline are real and tested. `engineering/IMPLEMENTATION_STATUS.md` still calls the Android client "PLANNED"; it is 18,643 lines of working Kotlin `[V]`.
2. **The current breakage is process, not architecture.** The previous swarm extended the protobuf schema and wrote new catalog/adapter modules, then stopped mid-wiring. `kairo-agent` now fails with 10 missing-field errors and `cargo fmt` fails `[V]`.
3. **Option 3 is the only one that satisfies the constraints, and most of its substrate already exists.** A local iOS-styled shell over real remote apps, with zero-pixel presentation wherever the app exposes a non-pixel interface. Pixel transport cannot be eliminated for apps that only draw pixels; it can be reduced from "video" to lossless damage tiles (§3.1).

---

## 1. Verified state of the repository

### 1.1 Inventory `[V]`

| Path | Size | Verified role | State |
|---|---|---|---|
| `crates/kairo-common` | 32 LOC | IDs, errors, workspace lints (`unsafe_code`/`unwrap_used` denied) | Clean |
| `crates/kairo-protocol` | 519 LOC + 13 protos | 20-byte framed protobuf, opcodes 1–153 (150–153 = OS image) | Clean |
| `crates/kairo-transport` | 636 LOC | TLS WebSocket + reverse-tunnel client (`ReverseTunnelClient`) | Tested |
| `crates/kairo-discovery` | 1,855 LOC | Host probe: OS, hardware, packages, init, display, isolation | Tested |
| `crates/kairo-bridge` | 4,207 LOC | `PlatformAdapter` traits; apt/pacman/dnf/desktop ownership; systemd/openrc; Windows module | Tested |
| `crates/kairo-core` | 10,515 LOC | `ManagedUserspace`, checksummed state, traversal-safe FS API, packages, services, config, dots, audit, `os_image` (2,214 LOC) | Tested |
| `crates/kairo-client-ffi` | 3,758 LOC | UniFFI client: connect/TLS, SSH bootstrap (`russh`), apps, surfaces, FS, PTY, packages, services, OS image | Tested |
| `apps/kairo-agent` | 19,140 LOC | WS/tunnel server, sessions, PTY, FS, app manager, X11 + Wayland backends, H.264 encoder, notifications, media | **Working tree broken** |
| `apps/kairo-cli` | 881 LOC | Headless operator CLI | Tested |
| `apps/kairo-android` | 41 Kotlin files, 18,643 LOC | `app` (shell) + `kairo-core` (FFI, repo, Keystore, video decode) | CI-built |
| `apps/kairo-web`, `packages/kairo-runtime` | — | React desktop-in-browser + hand-rolled TS codec | Frozen |
| `apps/kairo-desktop` | 98 LOC | Tauri wrapper | Frozen, excluded from workspace |
| `apps/kairo-android/kairo-os` | 11 Kotlin files | Old AOSP/Lawnchair-era activities | **Orphaned** — not in `settings.gradle.kts` `[V]` |
| `third_party/lawnchair`, `patches/*.patch`, `scripts/fetch-lawnchair.sh`, `kairo-core/build.lawnchair.gradle` | 256 MB | Abandoned AOSP launcher build | **Unused by the shipping APK** `[V]` |

### 1.2 Build and test truth `[V]`

| Tree | Command | Result |
|---|---|---|
| `08f9030` (clean clone) | `cargo test --locked --workspace --no-fail-fast` | **304 passed, 0 failed, 2 ignored**, 44 test binaries |
| Working tree | `cargo test` | **fails**: `could not compile kairo-agent (lib) due to 10 previous errors` |
| Working tree | `cargo fmt --all -- --check` | **fails** (`app_adapter.rs`, 10+ diffs) |

The 10 errors are all unfilled struct fields introduced by the protobuf additions: `LaunchAppResponse{adapter_profile, applied_viewport, geometry_revision, launch_id, launch_mode, native_screen_id}`, `RemoteSurface{launch_id, geometry_revision}`, `ConfigureSurfaceResponse`, `SurfaceFrame{geometry_revision}`, `SurfaceLifecycleEvent`, `InstallPackagesResponse{app_results}`, `LinuxApp{app_kind, adapter_profile, …}`, plus one type-annotation error at `app_adapter.rs:43`.

**Consequence:** the last known-good artefact is `08f9030`. Everything below treats that commit as the baseline to preserve, and treats the working tree as unfinished work to reconcile — not as a foundation.

### 1.3 Pieces of the revised vision that already exist `[V]`

- **iOS-style local shell:** `MainActivity` hosts a Compose `NavHost` with onboarding, home, switcher, surface, terminal, files, control-centre and system routes; `IosShellTheme.kt` provides squircles, wallpaper, grouped cards and a frosted dock.
- **Remote-app-only launcher:** no `LauncherApps`, `queryIntentActivities` or `getInstalledApplications` call exists anywhere in the Android sources. The grid is fed exclusively by the agent's app list.
- **Launch-mode plumbing:** `AppLaunchMode{NATIVE_TERMINAL, NATIVE_FILES, NATIVE_BROWSER, NATIVE_UI, MOBILE_SURFACE_STREAM}` and `MobileViewport{width_dp, height_dp, scale_milli}` already exist in `app.proto`; `KairoRepository.launchApp` sends `mobileViewportMode` (default `true`) plus a viewport.
- **Adaptive rules engine (new, unwired):** `app_adapter.rs` (262 LOC) resolves launch mode, adapter profile and a 400×800 dp mobile viewport, launches Chromium-family apps with a mobile UA, and can run GTK apps through `broadwayd` (`GDK_BACKEND=broadway`) for WebView rendering. `app_catalog.rs` (213 LOC) classifies apps as `Home` / `Library` / `Hidden`, hiding distro utilities. **Neither module is referenced from `session.rs`** `[V]`.
- **OTA OS image backend (new):** `crates/kairo-core/src/os_image/` (2,214 LOC) with schema, SHA-256 content-addressed store, resolver and default bundle; opcodes 150–153; FFI methods `get_os_image/check_os_image_update/apply_os_image_update`; Android `OsImageStore.kt` + repository wiring + unit test. **No agent handler exists** (`grep GetOsImage apps/kairo-agent` → empty), so OTA is not end-to-end `[V]`.
- **Video pipeline:** `gui/encoder.rs` drives `ffmpeg`/x264 with GOP-aware buffering, IDR recovery and a latest-wins queue; Android has `H264StreamDecoder`, `AnnexB`, `DecoderSyncPolicy` and `RemoteSurfaceScreen`.
- **Security work from the old report is done:** TLS acceptor wired (`server.rs`), token expiry/revocation (`TokenManager`), `OperationLevel::Read` now requires an authenticated actor, `session.rs` read/write go through `core.fs()`, `auth_token` is no longer logged `[V]`.

### 1.4 Verified defects against the new vision `[V]`

| # | Defect | Evidence |
|---|---|---|
| D1 | Working tree does not compile; `fmt` fails | §1.2 |
| D2 | New catalog/adapter modules are dead code | no references outside their own files |
| D3 | Phone launches still get a desktop surface | `x11.rs:432` starts `Xvfb` at `1920x1080x24`; `x11.rs:683-689` only resizes when `width≥1920 || height≥1080` and then clamps **up** to `max(1920) × max(1080)`, so a 412 dp portrait request becomes 1920 px wide |
| D4 | Default transport is raw pixels | damage frames are `codec:"raw_rgba"`, uncompressed BGRA→RGBA; a 1920×1080 frame is ≈8.3 MB, 412×915 is ≈1.5 MB |
| D5 | Wayland backend is fixed 1280×720 | `wayland.rs:19-20`, no viewport negotiation |
| D6 | OTA OS image has no agent RPC handler | §1.3 |
| D7 | `apps/kairo-android/kairo-os` is dead weight in the tree | not in Gradle settings |
| D8 | `third_party/lawnchair` (256 MB) + patch + fetch script are unused | no Gradle reference |
| D9 | Engineering docs contradict the code | `IMPLEMENTATION_STATUS.md`: Android "PLANNED"; `MASTER_ROADMAP` describes a Pixel/Material-3 shell, not the iOS shell that shipped |
| D10 | No Android instrumented tests | `apps/kairo-android/**/src/test` only; no `androidTest` |

---

## 2. Component classification

| Bucket | Components | Disposition |
|---|---|---|
| **Reusable as-is** | `kairo-common`, `kairo-protocol` (framing + protos), `kairo-transport` (TLS WS + reverse tunnel), `kairo-discovery`, `kairo-bridge` traits + apt/pacman/dnf/desktop ownership, `kairo-core` userspace/FS/packages/services/config/dots/audit/state, `kairo-cli`, agent PTY + sessions + file API + rate limiter, `kairo-client-ffi`, Android Keystore profile store + Cloud clients + SnapshotCache + unit tests | Keep; preserve every existing test |
| **Reusable with adaptation** | `gui/x11.rs` damage loop (replace payload, keep capture), `gui/encoder.rs` (keep as opt-in tier), `gui/wayland.rs` (needs geometry negotiation), `RemoteSurfaceScreen` + decoder (needs a tile path), `os_image` (needs an agent handler + client UI), `app_catalog`/`app_adapter` (need wiring) | Extend, do not rewrite |
| **Incompatible with the decision** | AOSP/Lawnchair launcher fork (`third_party/lawnchair`, `build.lawnchair.gradle`, fetch/patch scripts), `apps/kairo-android/kairo-os` (assumes Lawnchair hosts the shell) | Do not build, do not delete yet; isolate from the build |
| **Obsolete / frozen** | `apps/kairo-web` (fake boot animation, IndexedDB fallbacks, iframe "browser"), `packages/kairo-runtime` (drifted codec), `apps/kairo-desktop`, `engineering/KAIRO_OS.md` (sway/wayvnc/noVNC), `MASTER_ROADMAP` Phases 0–5 / M10–M20, `KAIRO_ARCHITECTURE_CORRECTION.md` §2–§7 (Pixel/Lawnchair plan) | Mark superseded; keep on disk |
| **Missing** | Session-root HOME isolation (§3.2); lossless tile transport (§3.1); agent OS-image handler; Android instrumented test; notification bridge to the host; audio; real resize in X11/Wayland; a green CI gate on the current tree | Build in small steps (§6) |

---

## 3. How the existing agent, protocol and graphics fit

### 3.1 The streaming question (the honest answer)

Every remote GUI app must send *something* over the network. A VPS renders with its own CPU/GPU, but the result can only reach the phone as pixels or as drawing commands. There is no third option, and no way to run an Android app "on the VPS" — the two machines share no address space.

So "no video" is achievable; "no pixel-ish transport for pixel apps" is not. What we can do is stop using a *video codec* as the default and stop shipping desktop-sized frames.

| Tier | Mechanism | What crosses the wire | Exists today |
|---|---|---|---|
| **G0 — Native / web views** | Native Compose views over real APIs: PTY terminal, file browser/SAF, packages, services, metrics, settings. Host-served web UI in a mobile-UA `WebView`. GTK apps via **Broadway**, which sends HTML5 canvas updates to a `WebView` (no framebuffer protocol, no video codec). | text / HTML / JSON / canvas ops | Terminal, files, system, FFI: `[V]`; Broadway: written, unwired `[V]`; WebView route: **missing** |
| **G1 — Lossless damage tiles** `[P]` | Keep the existing X11 damage loop; replace `raw_rgba` with per-rect zlib/zstd tiles (`codec:"tiles"`), composited on the phone into a `Bitmap`. Sharp text, no codec, idle ≈ 0 bytes. | changed rectangles, compressed | damage detection `[V]`, tile codec `[P]` |
| **G2 — X11 protocol forwarding** `[P]` | Forward the X11 wire protocol into an on-device X server; apps draw with primitives. Closest to "native feel". | drawing commands | none; needs a client X server (licence + size cost) |
| **G3 — H.264** | Existing encoder/decoder, used only for motion-heavy apps. | video | `[V]` |

Recommendation: **G0 for everything that has a non-pixel interface, G1 as the default for GUI apps, G3 opt-in per app, G2 deferred.** G2 is the only route that removes pixels entirely for GUI apps, but the mature Android X servers are copyleft (Termux:X11 GPL-3.0, Xpra GPL-2.0), which conflicts with a closed APK; a permissive implementation is a large project and should not gate the migration.

This also answers "why does it feel like a video": because it *is* the worst case — full 1920×1080 raw frames, (D3, D4). Fixing the geometry and the payload removes the video feel without changing the architecture.

### 3.2 "A separate folder for our OS" `[P]`

The user's instinct is already half-built. `ManagedUserspace` gives a private root with `config/ packages/ services/ state/ logs/ cache/ tmp/` and a checksummed manifest `[V]`. Proposal: add two directories and use them when launching apps —

```
~/.kairo/os/
├── home/            HOME for every app launched by Kairo
├── applications/    XDG_DATA_DIRS entry; Kairo-owned .desktop files
├── config/          XDG_CONFIG_HOME
├── cache/           XDG_CACHE_HOME
├── tmp/             TMPDIR
└── run/             XDG_RUNTIME_DIR (per session)
```

Apps are spawned with those env vars (`AppCommand.environment` already exists) `[V]`. Effect: the host keeps its OS, packages and services untouched; everything an app writes lands inside one folder that can be snapshotted, reset or deleted. This is the practical reading of "don't give the OS full storage" — no VM image, no 40 GB iOS filesystem, a few hundred MB of per-user state.

### 3.3 Protocol and adapters

`kairo-protocol` needs no new transport: the virtual-stream layer already carries opaque binary (it carries H.264 today), so tiles and X11 bytes fit without a second channel. `kairo-bridge` gains nothing new for this phase; the adapter work is inside the agent's launch path. Windows stays a separate trait implementation and is not pretended to exist.

---

## 4. Minimum changes to transition (surgical, ordered)

Each item is small and independently testable. None deletes an existing implementation.

1. **Restore green.** Either finish the 10 missing protobuf fields (mechanical) or `git stash` the swarm changes and re-land them as one reviewable commit. Gate: `cargo fmt --check`, `clippy -D warnings`, `cargo test --workspace` green, matching `08f9030`'s 304 tests.
2. **Isolate what is not built.** Remove `kairo-os`, `build.lawnchair.gradle`, `third_party/lawnchair`, the patch and the fetch script from the build path (leave files). Gate: `./gradlew :app:assembleDebug` needs no Lawnchair checkout.
3. **Wire the catalog.** Call `AppCatalog` from the `ListApps` handler; return `Home`/`Library` scopes. Gate: a Debian VPS with 40 installed `.desktop` files yields ~4 core apps on Home and no `systemd-*`/`htop` noise.
4. **Honour the viewport.** Pass `MobileViewport` into `X11Backend`/`WaylandBackend`; size the virtual screen to `width_dp × scale` and stop the `max(1920)` clamp. Gate: a 412×915 dp request yields a 1080×2400 virtual screen and a portrait window.
5. **Session root (§3.2).** Add `home`/`applications` to the layout and export the env vars on launch. Gate: an app launched from Kairo writes config only under `~/.kairo/os/`.
6. **Tile transport (§3.1 G1).** Add `codec:"tiles"` next to `raw_rgba`/`h264`; compress each damage rect (zlib level 1) and composite on Android. Gate: text app over LTE stays legible at <1 Mbps average; H.264 still selectable.
7. **Agent OS-image handler.** Implement opcodes 150–153 in `session.rs` over the existing `os_image` store. Gate: theme/layout change lands without reinstalling the APK.
8. **WebView tier.** Add the missing browser route so host-served web UI opens natively with a mobile UA. Gate: a remote `code-server`/Gitea opens full-screen, no desktop layout.
9. **Docs truth pass.** Update `README`, `IMPLEMENTATION_STATUS`, `MASTER_ROADMAP` (supersede Phases 0–5), add an ADR for option 3. Gate: no doc claims a component is "planned" when it is shipped.

---

## 5. Mobile application foundation

**Decision: one normal APK, no custom ROM, no AOSP fork.** Verified reasons: no laptop, free-tier CI only, Play Protect sensitivity, and a 4 GB target device. A custom Android build would need a >100 GB AOSP checkout, signing keys and a laptop-class build host — every constraint is violated.

| Layer | Choice | Why |
|---|---|---|
| App container | Single `:app` + `:kairo-core` Gradle modules, `minSdk 29`, `targetSdk 35`, three ABIs | Already shipping `[V]` |
| Shell | Jetpack Compose, iOS-style visual language, original iconography | Already implemented `[V]`; no Apple assets, no SF Pro (Apple licence), no Apple wallpapers |
| Launcher role | Optional `CATEGORY_HOME` intent filter | Present `[V]`; user choice, not a requirement |
| Native OS surface | PTY, `DocumentsProvider` + SAF, `MediaCodec`, `InputConnection`, `androidx.window` | Real Android APIs, no reimplementation |
| Lawnchair / AOSP `Launcher3` | **Do not fork.** Take patterns only (grid metrics, folder sheet, search ordering) | Fork costs a 256 MB vendor tree, a ~12-minute CI build and privileged `Quickstep`/`SystemUI` APIs for a shell we already have `[V]` |
| AOSP `DocumentsUI` | Borrow interaction patterns; keep our own `DocumentsProvider` | Avoids a second UI toolkit |
| Remote apps | G0/G1/G3 tiers of §3.1 | No simulated apps anywhere |

Memory budget for SD 662: one foreground surface (~40–80 MB decoded), thumbnails instead of live background surfaces, tile buffers capped at 2 frames. The existing latest-wins queue and `DecoderSyncPolicy` already encode that policy `[V]`.

---

## 6. Migration plan (supersedes `MASTER_ROADMAP.md` Phases 0–5 and M10–M20)

Small steps, each shippable from a phone, each gated by a command that can run in GitHub Actions.

| Step | Scope | Exit gate |
|---|---|---|
| **T0 — Green again** | §4.1; freeze new agent features until green | CI: fmt, clippy, 304+ tests, APK builds |
| **T1 — Tree hygiene** | §4.2, §4.9; supersede old roadmap text | APK builds without Lawnchair; docs match code |
| **T2 — Real mobile launch** | §4.3, §4.4 | 40-entry host shows a clean Home; phone gets a portrait surface |
| **T3 — Kairo folder** | §4.5 | App state confined to `~/.kairo/os/`; reset = delete one folder |
| **T4 — No-video default** | §4.6 | Text app usable over mobile data; H.264 only when asked |
| **T5 — Live OS image** | §4.7 | Theme/layout update without APK reinstall |
| **T6 — Native tiers + hardening** | §4.8, notification bridge, audio spike, instrumented test on the real phone | Daily-driver pass: launch, switch, files, terminal, one GUI app, zero fake views |

Explicitly **not** in this plan: custom ROM, iOS `.ipsw`/iDam/`iDroid`-style emulation, 40 GB on-device images, retained H.264 as the default path, Lawnchair fork, Windows/macOS promises.

---

## 7. Risks and open decisions

1. **Licence risk:** GPL-3.0 X server (Termux:X11) / GPL-2.0 (Xpra) cannot be linked into a closed APK. Either keep G1+H.264 or fund a permissive X11 path.
2. **Apple IP:** an iOS *look* is fine; Apple assets, SF Pro and Apple icons are not licensable for this. All artwork must be original.
3. **Swarm discipline:** the last parallel swarm left a red tree. Workers must own disjoint files and land behind a green gate; T0 exists because of this.
4. **Bandwidth/latency reality:** tile transport is excellent for text and lists, poor for video; per-app adapter profiles must pick the tier, not the user.
5. **Security posture:** TLS, token expiry and scoped FS are in `[V]`, but the agent is still not approved for public exposure; an audit is required before recommending open-internet binding.
6. **Verification gap:** no physical SD 662 run is recorded. Until T6, all performance claims are unproven.

---

## 8. Evidence log

```
host      yiu (instabox m_agrc4mlmmpipcigxpbrigtdhda), Debian 13, 4 vCPU, 8 GB
baseline  git clone https://github.com/debaucheryparty/Kairo @ 08f9030
          cargo test --locked --workspace --no-fail-fast
          → 44 test binaries, 304 passed, 0 failed, 2 ignored (exit 0)
worktree  rsync of /data/home/Downloads/Kairo (20 modified + 7 new paths)
          cargo test → exit 101, "kairo-agent (lib) … 10 previous errors"
          cargo fmt --all -- --check → exit 1
code      x11.rs:432 Xvfb 1920x1080x24; x11.rs:683-689 resize clamp;
          x11.rs:578 codec "raw_rgba"; wayland.rs:19 1280x720;
          proto/kairo/v1/app.proto AppLaunchMode/MobileViewport;
          crates/kairo-core/src/os_image/* (2,214 LOC);
          no GetOsImage handler in apps/kairo-agent.
```

**Nothing below the report was executed.** Awaiting approval before T0.
