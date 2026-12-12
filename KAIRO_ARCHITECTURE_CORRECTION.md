# Kairo Architecture Correction & Foundation Report

**Date:** 2026-12-11
**Branch:** `feat/kairo-mobile-platform` ([PR #1](https://github.com/debaucheryparty/Kairo/pull/1))
**HEAD:** `ed621a4`
**Status:** Verified Research & Correction Plan — Awaiting User Approval for Phase A (No Production Code Modified)

---

## 1. Current Repository Status

### Thread Recovery, Host Environment & Working Tree
- Conflicting background CI watcher (`task-1322`) stopped; zero subagents active.
- Current execution host (`instabox-app` Linux x86_64) verified clean with native Linux test prerequisites available (`/usr/bin/Xvfb`, `/usr/bin/xterm`, `/usr/bin/ffmpeg`, `cargo 1.99.0`, `libprotoc 3.21.12`, `gh`). Disk free: `/` **8.3 GB** (45% used), `/data` **1.8 GB** (91% used — tight workspace budget; avoid multi-GB local clones/targets on `/data`). Remote alias `yiu` is not reachable from this container (`ssh: Could not resolve hostname yiu`).
- Git history preserved (`33f8484` Phase 2 → `cf2451e` Phase 3 → `a0b5f59` Phase 4 → `2b32058` Phase 5 → `ed621a4` CI follow-up).
- Uncommitted working-tree edits preserved untouched:
  - [`KairoRepository.kt`](file:///data/home/Downloads/Kairo/apps/kairo-android/app/src/main/java/dev/kairo/mobile/core/KairoRepository.kt) (`-1` line)
  - [`FilesScreen.kt`](file:///data/home/Downloads/Kairo/apps/kairo-android/app/src/main/java/dev/kairo/mobile/ui/files/FilesScreen.kt) (`+7/-7` lines)

### Verified Workspace Inventory & Build/Test State
| Component | Path | Verified State |
|---|---|---|
| Rust Core / Agent / Bridge / FFI | [`crates/`](file:///data/home/Downloads/Kairo/crates), [`apps/kairo-agent/`](file:///data/home/Downloads/Kairo/apps/kairo-agent), [`apps/kairo-cli/`](file:///data/home/Downloads/Kairo/apps/kairo-cli) | Prior remote check on Rust codebase (`2b32058`, Rust files unchanged in `ed621a4`): `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --locked --workspace --no-fail-fast` (**218 passed, 0 failed**), `uniffi-bindgen` Kotlin generation PASS. |
| GitHub Actions — Rust CI | [`.github/workflows/rust-ci.yml`](file:///data/home/Downloads/Kairo/.github/workflows/rust-ci.yml) | Run `48744149838` on `ed621a4`: **PASS** (1m40s). |
| GitHub Actions — Android NDK & UniFFI | [`.github/workflows/android-ndk-check.yml`](file:///data/home/Downloads/Kairo/.github/workflows/android-ndk-check.yml) | Run `48744149914` on `ed621a4`: **PASS** (1m23s). |
| GitHub Actions — Android APK & Unit Tests | [`.github/workflows/android-ci.yml`](file:///data/home/Downloads/Kairo/.github/workflows/android-ci.yml) | Run `48744141850` on `ed621a4`: `:app:compileDebugKotlin` **PASS**; **FAILED** at `:app:compileDebugUnitTestKotlin` in [`AnnexBParserTest.kt#L63`](file:///data/home/Downloads/Kairo/apps/kairo-android/app/src/test/java/dev/kairo/mobile/AnnexBParserTest.kt#L63) (`Int` vs `Byte` mismatch; no debug APK artifact produced yet). |
| Android Client | [`apps/kairo-android/`](file:///data/home/Downloads/Kairo/apps/kairo-android) | **8,496 Kotlin lines** across 15 `.kt` files (8,652 lines total incl. manifests/Gradle). Uses JDK 17, Gradle 8.10.2, AGP 8.7.2, Kotlin 2.0.21, `compileSdk 35`, `minSdk 29`. |
| Legacy Clients | [`apps/kairo-web/`](file:///data/home/Downloads/Kairo/apps/kairo-web), [`apps/kairo-desktop/`](file:///data/home/Downloads/Kairo/apps/kairo-desktop), [`packages/kairo-runtime/`](file:///data/home/Downloads/Kairo/packages/kairo-runtime) | Preserved intact; frozen per transition plan. |

---

## 2. Architectural Misunderstandings

1. **Conflating Gateway App with Kairo OS:** Phase 4 (`a0b5f59`) merged host onboarding/connection and the entire operating environment into one Compose `NavHost` inside [`MainActivity.kt`](file:///data/home/Downloads/Kairo/apps/kairo-android/app/src/main/java/dev/kairo/mobile/MainActivity.kt), instead of separating **Kairo App** (minimal gateway) from **Kairo OS** (the full shell).
2. **Recreating Pixel Visually in Compose Instead of Reusing AOSP/Pixel Code:** Over 4,190 lines of bespoke Compose UI ([`HomeScreen.kt`](file:///data/home/Downloads/Kairo/apps/kairo-android/app/src/main/java/dev/kairo/mobile/ui/home/HomeScreen.kt) 1,619L, [`SystemScreen.kt`](file:///data/home/Downloads/Kairo/apps/kairo-android/app/src/main/java/dev/kairo/mobile/ui/system/SystemScreen.kt) 1,241L, [`FilesScreen.kt`](file:///data/home/Downloads/Kairo/apps/kairo-android/app/src/main/java/dev/kairo/mobile/ui/files/FilesScreen.kt) 758L, [`TerminalScreen.kt`](file:///data/home/Downloads/Kairo/apps/kairo-android/app/src/main/java/dev/kairo/mobile/ui/terminal/TerminalScreen.kt) 576L) manually imitate Pixel grids, file lists, and terminal boxes instead of adapting real AOSP `Launcher3`/Lawnchair, `DocumentsProvider`/`DocumentsUI`, and `libvterm`-backed terminal engines.
3. **Misconception About "Pixel" Source Availability:** Inspection of `PixelOS-AOSP` and `PixelExperience` proves Google's Pixel Launcher (`NexusLauncherRelease.apk`), `SystemUIGoogle`, and Google Smartspace are **closed-source, obfuscated, presigned proprietary APKs** packaged via `vendor_pixelstyle` / `vendor_gms`, NOT open-source codebases. Authentic Pixel UX in open source comes from **AOSP `Launcher3` + `platform/frameworks/libs/systemui` + Lawnchair** (`Apache-2.0`), which share the exact upstream Google launcher engine, physics, workspace/folder/widget code, `iconloaderlib`, and `monet` engine.

---

## 3. Recommended Pixel-Derived Foundation

Adopt a **dual-surface Android APK architecture** compiled from real AOSP/upstream modules wired to **Kairo Core (Rust)** over UniFFI (`crates/kairo-client-ffi`):

1. **Kairo App (Gateway Activity):** Minimal, lightweight host manager (add/edit/remove machines, Keystore storage, verified SSH provisioning, connect/disconnect, "Enter Kairo OS" / "Exit Kairo OS").
2. **Kairo OS (Shell Module — Normal APK, No Root):**
   - **Launcher / Home / App Drawer / Widgets / Themes / Search:** **`LawnchairLauncher/lawnchair`** (`16-dev` recommended; `15-dev` lighter alternative — built directly atop AOSP `Launcher3` + `platform_frameworks_libs_systemui`). Augment `LauncherModel`/`AllApps` with `KairoRemoteAppsSource` so remote Linux/Windows desktop apps sit natively alongside pinned workspace icons, widgets, At a Glance/Smartspace, and Monet theming.
   - **Multitasking / Seamless Remote Surfaces:** **Kairo Surface Compositor** inside Kairo OS Activity (single-Activity multi-window/tabbed canvas modeled on FreeRDP's Android RAIL `[MS-RDPERP]` canvas + `RecentsView`-style task switcher), backed by our existing hardware `MediaCodec` + `SurfaceView` pipeline ([`H264StreamDecoder.kt`](file:///data/home/Downloads/Kairo/apps/kairo-android/app/src/main/java/dev/kairo/mobile/video/H264StreamDecoder.kt)), plus optional freeform local-app launch bounds (`farmerbb/Taskbar` pattern, `Apache-2.0`).
   - **Terminal:** **`connectbot/termlib`** (`Apache-2.0` + MIT `libvterm` JNI) or **`termux/termux-app` (`terminal-emulator` + `terminal-view`)** (`Apache-2.0` exception) wired directly to Kairo PTY streams (`PtyOpen`/`PtyData`/`PtyResize`).
   - **Files:** Standard Android **`KairoDocumentsProvider`** (`android.provider.DocumentsProvider`, rootless) + **AOSP `DocumentsUI`-derived file browser** wired to `KairoRepository` (`FsListDirectory`/`FsReadFile`/`FsWriteFile`/`FsDelete`/`FsWatch`).
   - **Settings / Quick Settings / Notifications:** In-shell AOSP `SettingsLib`-patterned (`Apache-2.0`) Control Center & Notification Drawer bridging `KairoSystem`/`KairoPackages`/`KairoServices`/`KairoDpi` + remote desktop notifications (`NotificationEvent`), plus standard Android Intents to local system settings where appropriate.

---

## 4. Repository URLs and Licenses

| Repository | URL | Branch / Ref | License | Role in Kairo |
|---|---|---|---|---|
| **Lawnchair** (AOSP Launcher3 + Pixel features) | `https://github.com/LawnchairLauncher/lawnchair` | `16-dev` (or `15-dev`) | `Apache-2.0` (AOSP/Lawnchair code; Lawnchair brand/logo assets ARR — replace with Kairo branding) | **Primary Kairo OS Shell / Launcher foundation** |
| **Lawnchair AOSP `libs/systemui` fork** (submodule) | `https://github.com/LawnchairLauncher/platform_frameworks_libs_systemui` | `16-dev` (or `15-dev`) | `Apache-2.0` | `iconloaderlib`, `monet`, `animationlib`, `searchuilib`, `msdllib`, `viewcapturelib`, `displaylib`, `mechanics` |
| **AOSP `Launcher3`** (upstream reference) | `https://android.googlesource.com/platform/packages/apps/Launcher3` | `android16-release` | `Apache-2.0` | Reference for upstream `Launcher3` diffs |
| **ConnectBot `termlib`** | `https://github.com/connectbot/termlib` | `main` | `Apache-2.0` (JNI over MIT `libvterm`) | Real VT100/xterm-256color terminal engine & Compose surface (`:lib` module) |
| **Termux Terminal Modules** (alt.) | `https://github.com/termux/termux-app` (`terminal-emulator`, `terminal-view`) | `master` | Explicit **`Apache-2.0`** license for those two sub-modules (`LICENSE.md`; main app is `GPLv3`) | Mature touch/keyboard/selection terminal fallback |
| **AOSP `DocumentsUI`** | `https://android.googlesource.com/platform/packages/modules/DocumentsUI` | `android15-release` / `android16-release` | `Apache-2.0` | Reference/UI source for Material You file browser + Android `DocumentsProvider` integration |
| **AOSP `SettingsLib`** | `https://android.googlesource.com/platform/frameworks/base/+/refs/heads/main/packages/SettingsLib` | `android16-release` | `Apache-2.0` | Pixel Settings preference widgets, two-target switches, Material3 Expressive components |
| **FreeRDP (Android RAIL)** | `https://github.com/FreeRDP/FreeRDP` | `master` (3.27+) | `Apache-2.0` | Proven architectural pattern for single-Activity multi-window seamless remote surfaces (`android_rail.c`) |
| **Farmerbb `Taskbar`** | `https://github.com/farmerbb/Taskbar` | `master` | `Apache-2.0` | Rootless Android freeform window bounds & taskbar reference |
| **Selkies** | `https://github.com/selkies-project/selkies` | `main` | `MPL-2.0` | Rust capture/OpenH264 (`crates/selkies`, `crates/pixelflux`) reference (`PIXELFLUX_ENABLE_GPL=0`) |
| **PixelOS-AOSP / PixelExperience** | `https://github.com/PixelOS-AOSP` / `https://github.com/PixelExperience` | `seventeen` / `fourteen` (PE archived Apr 2024; Launcher3 archived Jul 2025) | `Apache-2.0` (framework) / **Proprietary** (`NexusLauncherRelease.apk`) | Investigated & ruled out for direct Launcher source (uses prebuilt proprietary APKs) |
| **Xpra** | `https://github.com/Xpra-org/xpra` | `master` | **`GPL-2.0-or-later`** | **Conceptual protocol reference only — DO NOT link or copy code** (GPL incompatibility) |
| **LiteKite / siren-ocean `SystemUI`** | `https://github.com/LiteKite/Android-SystemUI` | `master` | `Apache-2.0` | Gradle SystemUI study only; requires system UID/platform keys, not viable for normal APK |

---

## 5. Exact Reusable Source Components

### `LawnchairLauncher/lawnchair` (`16-dev`)
- **Workspace, Grid, Folders, Drag & Drop, Widgets:**
  - `src/com/android/launcher3/Launcher.java`, `Workspace.java`, `CellLayout.java`, `DeviceProfile.java`, `DropTarget.java`
  - `src/com/android/launcher3/folder/`, `src/com/android/launcher3/widget/`, `src/com/android/launcher3/dragndrop/`, `modules/widgetpicker/`
- **App Drawer, Data Model & Icon Loading:**
  - `src/com/android/launcher3/allapps/` (`AllAppsContainerView.java`, `AlphabeticalAppsList.java`, `AllAppsGridAdapter.java`)
  - `src/com/android/launcher3/model/` (`LoaderTask.java`, `LauncherModel.java`, `BgDataModel.java`, `data/AppInfo.java`)
- **Lawnchair Pixel Experience Extensions:**
  - `lawnchair/src/app/lawnchair/LawnchairLauncher.kt`, `LawnchairApp.kt`
  - `lawnchair/src/app/lawnchair/smartspace/` (At a Glance / Smartspace targets & weather/status cards)
  - `lawnchair/src/app/lawnchair/search/adapter/SearchTargetFactory.kt` (unified Pixel-style device + remote app/file search)
  - `lawnchair/src/app/lawnchair/theme/` & `platform_frameworks_libs_systemui` (`monet/`, `iconloaderlib/`, `animationlib/`, `searchuilib/`, `msdllib/`, `displaylib/`, `mechanics/`)
- **Overview / Recents Engine & Mandatory Gradle Subprojects (verified in `settings.gradle` & `build.gradle`):**
  - `quickstep/src/com/android/quickstep/views/RecentsView.java` & `TaskView.java` (UI card stack, decoupled from privileged `ActivityManagerWrapper` system-task APIs)
  - Gradle helper modules required by `16-dev` `settings.gradle`: `systemUI/` (`shared`, `plugin`, `plugin_core`, `common`, `log`, `animation`, `unfold`, `utils`), `compatLib/`, `hidden-api/`, `androidx-lib/`, `flags/`, `wmshell/`, `dagger/`, `concurrent/`, `compose/`, `baseline-profile/`
- **Precompiled Build Shims (`prebuilts/libs/`, verified in `16-dev/build.gradle` & `wmshell/build.gradle`):**
  - `framework-16.jar` (20.88 MB), `SystemUI-core-16.jar` (12.84 MB), `WindowManager-Shell-16.jar` (3.00 MB), `SystemUI-statsd-16.jar` (13 KB) — **36.73 MB total** (`compileOnly` stubs at build time; NOT shipped inside APK). Legacy `framework-10..15.jar`, `seeder.jar` (38.4 MB), and `QuickstepResLib.jar` (24.5 MB) are not referenced by `16-dev` Gradle scripts and can be omitted via sparse checkout.

### Terminal, Files & Surface Subsystems
- **Terminal:** `connectbot/termlib` (`lib/` JNI `libvterm` C++/Kotlin module + Compose `Terminal` surface) **or** `termux/termux-app` (`terminal-emulator/src/main/java/com/termux/terminal/`, `terminal-view/src/main/java/com/termux/view/TerminalView.java`).
- **Files:** Standard Android `DocumentsProvider` subclass (`KairoDocumentsProvider`) + AOSP `DocumentsUI` (`src/com/android/documentsui/dirlist/`, `inspector/`, `files/`).
- **Remote Surface & RAIL Pattern:** Existing [`H264StreamDecoder.kt`](file:///data/home/Downloads/Kairo/apps/kairo-android/app/src/main/java/dev/kairo/mobile/video/H264StreamDecoder.kt) + [`RemoteSurfaceScreen.kt`](file:///data/home/Downloads/Kairo/apps/kairo-android/app/src/main/java/dev/kairo/mobile/ui/surface/RemoteSurfaceScreen.kt) touch/IME pipeline, structured using FreeRDP `client/Android/Studio/freeRDPCore/src/main/cpp/android_rail.c` multi-window coordinate dispatch.

---

## 6. Required Modifications and Adapters

1. **Dual-Entry Gateway + OS Shell Integration:**
   - Lawnchair's `AndroidManifest-common.xml` declares `android:name="app.lawnchair.LawnchairApp"` as the `Application` class and builds via Gradle 9 / AGP 9 (`16-dev`: JDK 21, AGP 9.5.3; `15-dev`: JDK 17, AGP 9.0.1). Merge or subclass `LawnchairApp` into `KairoApplication` holding a shared `KairoRepository` singleton, keep Kairo App's slim `GatewayActivity` as `MAIN/LAUNCHER`, and launch `KairoLauncherActivity` (subclassed `LawnchairLauncher`, optionally toggled as `ROLE_HOME`) upon machine connection.
2. **Inject Remote Applications into `LauncherModel` / `AllApps`:**
   - Extend `BgDataModel` / `AlphabeticalAppsList` via a `KairoRemoteAppsSource` observing `KairoRepository.apps`.
   - Map remote desktop entries (`AppEntry` + PNG icon bytes) into synthetic `KairoAppInfo` items alongside (or toggled with) local Android apps; launching a `KairoAppInfo` triggers `AppLaunch` and opens `KairoSurfaceActivity` bound to `surface_id` instead of calling `LauncherApps.startMainActivity()`.
   - Remove hardcoded Launcher3/Lawnchair `LauncherApps`-only assumptions in `BaseActivity`, `ItemClickHandler`, and `AppInfo` persistence so pinned remote apps survive across reconnects in Launcher3's `favorites` SQLite DB (`LauncherProvider`).
3. **Decouple `RecentsView` / Overview from Privileged `Quickstep` System APIs:**
   - AOSP `Launcher3` binds `RecentsView` to `SystemUiProxy` (`ISystemUiProxy` Binder) and `ActivityManagerWrapper` (privileged). Strip/stub `ISystemUiProxy` calls and feed Kairo's active remote `SurfaceSession` list + open local Kairo activities into the Overview card carousel.
4. **Replace Privileged `SystemUI` / Quick Settings Hooks with In-OS Shade:**
   - Replace `StatusBarManagerService` calls with an in-Kairo-OS top gesture / pull-down Quick Settings & Notification panel backed by `NotificationListenerService` (optional local notifications) + `KairoNotificationEvent` stream + `KairoSystemInfo` / `KairoPackageAction` / `KairoServiceAction`.
5. **Adapt `SearchTargetFactory`:**
   - Register Kairo providers for remote apps, remote filesystem search (`FsListDirectory` / indexed queries), and quick remote host actions inside Lawnchair's Pixel-style universal search drawer.
6. **Adapt `DocumentsUI` / Android SAF:**
   - Expose [`KairoRepository`](file:///data/home/Downloads/Kairo/apps/kairo-android/app/src/main/java/dev/kairo/mobile/core/KairoRepository.kt) over a rootless `KairoDocumentsProvider` (`openDocument`, `queryChildDocuments`, `createDocument`, `deleteDocument`), letting both Kairo's file browser and stock Pixel Files app edit/open remote files transparently.
7. **Re-brand & Strip Unneeded Lawnchair Modules:**
   - Replace ARR Lawnchair trademarked icons/names with Kairo OS identity; disable Lawnchair Telemetry/Backup-to-cloud/Feed bridge (`lawnfeed`) bloat to protect Redmi 9 Power RAM & APK size.

---

## 7. Normal APK Feasibility (Redmi 9 Power, Stock Android, No Root)

| Component | Normal APK (No Root)? | Technical Boundary & Solution |
|---|---|---|
| **Launcher / Home / App Drawer / Widgets / Monet** | **YES** | Standard `android.intent.category.HOME` (`ROLE_HOME`), `AppWidgetHost`, `LauncherApps`, `WallpaperColors`. Identical mechanism used by Lawnchair on Play Store. |
| **Kairo Settings (Remote Host Control)** | **YES** | Configures remote Linux/Windows hosts via `kairo-core` WebSocket; no Android `WRITE_SECURE_SETTINGS` needed. Local settings open via standard `Settings.ACTION_*` Intents. |
| **Remote Terminal (`termlib`/`terminal-view`)** | **YES** | Pure NDK/JNI `libvterm` + `PtyData` over TLS WebSocket. Zero privileged Android permissions. |
| **Remote Files (`DocumentsProvider` + `DocumentsUI` UI)** | **YES** (provider + in-app browser) | Normal APK cannot hold `signature`-level `MANAGE_DOCUMENTS` to impersonate the OS-wide SAF picker, **but** an unprivileged `DocumentsProvider` integrates into Android/Pixel Files natively, and Kairo OS renders the `DocumentsUI`-derived browser directly. |
| **Kairo OS Notifications & Media Controls** | **YES** (scoped) | Remote desktop notifications stream over Kairo protocol; local Android notifications/media require user-granted `NotificationListenerService` permission (no root). |
| **Multitasking / Remote App Windows** | **YES** (inside Kairo OS) / **PARTIAL** (system-wide) | **Inside Kairo OS:** Full multi-window canvas + `RecentsView` switcher across remote surfaces works 100% rootlessly. **System-wide Android:** `Quickstep` swipe-up gesture integration over *other* Android apps requires root/QuickSwitch; freeform local Android apps require Android Developer Options ("Enable freeform windows") or `Taskbar`-style launch bounds. |
| **Replace Android OS Status Bar / `SystemUI` / `SurfaceFlinger`** | **NO** | Requires `sharedUserId="android.uid.systemui"`, platform signing keys, and `/system_ext/priv-app`. Kairo OS renders its own in-environment status/quick-settings bar while entering Kairo OS fullscreen (`WindowInsetsControllerCompat`). |

---

## 8. Remote System Integration (Kairo Core → Kairo OS)

`KairoCore` (Rust + UniFFI) remains the single source of truth across Linux (X11/Wayland) and Windows hosts:

- **App Discovery & Icons:** [`apps/kairo-agent/src/app_manager.rs`](file:///data/home/Downloads/Kairo/apps/kairo-agent/src/app_manager.rs) parses Linux `.desktop` + XDG icon themes / Windows Start Menu shortcuts + EXE/ICO → PNG (`crates/kairo-bridge/src/windows/`) → `AppInfo` stream → Lawnchair `AllApps` & `Workspace`.
- **Graphics & Adaptive Compositor:** `apps/kairo-agent/src/gui/` (`x11.rs`, `wayland.rs`, `encoder.rs`) captures app/session surfaces and streams H.264 Annex-B (`IDR` + `P` frames, CPU-only `x264`/`openh264` or VA-API) → `H264StreamDecoder.kt` (`MediaCodec` Adreno 610 hardware decoder) → Kairo Window Surface.
- **Input & IME:** Touch coordinates, multi-touch/scroll gestures, DPI resize (`GuiResize`), and Android `InputConnection` key/IME commit events dispatch over ordered control channels into `x11.rs` / `wayland.rs` / Windows input adapters.
- **Filesystem:** `crates/kairo-core/src/fs.rs` (`FsService` scoped roots + `AuthContext`) serves `KairoDocumentsProvider` and `DocumentsUI` browser.
- **PTY Terminal:** [`apps/kairo-agent/src/pty.rs`](file:///data/home/Downloads/Kairo/apps/kairo-agent/src/pty.rs) (`portable-pty`) serves `termlib` / `terminal-view` with live ANSI resize (`PtyResize`).
- **System / Packages / Services / Notifications:** [`crates/kairo-bridge/`](file:///data/home/Downloads/Kairo/crates/kairo-bridge) (`apt`/`dnf`/Windows package & `systemd`/`sc` adapters) and [`apps/kairo-agent/src/notification.rs`](file:///data/home/Downloads/Kairo/apps/kairo-agent/src/notification.rs) drive Kairo Settings, Quick Settings toggles, and notification shade.

---

## 9. Automatic Application Adaptation

How newly installed Linux/Windows apps work automatically inside Kairo OS without per-app manual coding:

1. **Zero-Touch Discovery:** `AppManager` rescans XDG `/usr/share/applications` + `~/.local/share/applications` (or Windows Start Menu) on `AppList` / package install completion and pushes updated `AppEntry` metadata + PNG icon to Kairo OS's `LauncherModel`, appearing immediately in the Pixel App Drawer and Universal Search.
2. **Dynamic Viewport & DPI Negotiation:** When launching an app on Redmi 9 Power (1080×2340, portrait or landscape), Kairo OS computes safe-area pixel dimensions minus shell bars and sends `GuiResize(width, height, dpi)` *before/during* surface startup so GTK/Qt/Electron/Win32 apps reflow to phone-native proportions (or readable scaled desktop DPI when fixed-size).
3. **Seamless Surface + Fallback Scaling:** Individual app windows (or Xvfb/Wayland nested compositors) map into Kairo OS window surfaces (`SurfaceView`). When an app does not adapt to narrow mobile widths (e.g., legacy desktop dialogs), Kairo automatically enables **fit-width / pinch-pan virtual canvas + floating mouse trackpad fallback** so original functionality is never broken.
4. **Touch, Gesture & Android IME:** Single-tap → left-click, long-press → right-click context menu, two-finger/drag → smooth scroll wheel, Android soft-keyboard (`InputMethodManager`) toggle → real X11/Wayland/Win32 UTF-8 text & shortcut injection, plus orientation lock/reflow on device rotation.

---

## 10. Download and Build Requirements

> [!IMPORTANT]
> Per policy, **no large downloads have been executed**. User approval is requested before cloning upstream sources.

### Verified Gradle Toolchain Compatibility
| Codebase | JDK | Gradle | AGP | Kotlin | `compileSdk` |
|---|---|---|---|---|---|
| Current [`apps/kairo-android/`](file:///data/home/Downloads/Kairo/apps/kairo-android) | 17 | 8.10.2 | 8.7.2 | 2.0.21 | 35 |
| **Lawnchair `16-dev` (Recommended — Android 16 Pixel base)** | **21** | **9.9.4** | **9.5.3** | **2.4.21** | **37 (`minorApiLevel = 2`)** |
| Lawnchair `15-dev` (Lighter JDK 17 option) | 17 | 9.3.0 | 9.0.1 | 2.3.0 | 36 (`minorApiLevel = 1`) |

All three target **`minSdk 26`–`29`**, so the resulting APK runs natively on Redmi 9 Power (Android 10+ / API 29+). Upgrading GitHub Actions `android-ci.yml` to JDK 21 + Gradle 9.9.4 (or using `15-dev` with JDK 17 + Gradle 9.3.0) allows compiling the adapted Lawnchair `kairo-os-shell` and the slim `Kairo App` gateway together in a single APK on `ubuntu-latest`.

### Recommended Sparse Download Strategy (Zero Full AOSP / Zero Legacy JARs)
Do **not** clone full AOSP (~150+ GB) or full Lawnchair history (~905 MB with ~250 MB of legacy Android 10–15 JARs). Use `git clone --depth 1 --filter=blob:none --sparse`:

1. **Lawnchair (`16-dev`) — Primary Shell**
   - **URL:** `https://github.com/LawnchairLauncher/lawnchair.git`
   - **Branch:** `16-dev`
   - **Required Sparse Paths (verified against `settings.gradle` & `build.gradle`):**
     - Build files: `build.gradle`, `settings.gradle`, `gradle/`, `gradlew`, `gradle.properties`, `compose_compiler_config.conf`, `proguard.flags`, `proguard.pro`, `AndroidManifest-common.xml`, `AndroidManifest.xml`, `LICENSE.txt`
     - Launcher & Quickstep: `src/`, `src_flags/`, `src_plugins/`, `src_shortcuts_overrides/`, `quickstep/`, `lawnchair/`, `protos/`, `res/`, `github/`, `compose/`, `aconfig/`
     - Included subprojects: `systemUI/`, `compatLib/`, `hidden-api/`, `androidx-lib/`, `flags/`, `wmshell/`, `dagger/`, `concurrent/`, `modules/`, `baseline-profile/`
     - Active 16 JAR stubs only: `prebuilts/libs/framework-16.jar`, `prebuilts/libs/SystemUI-core-16.jar`, `prebuilts/libs/SystemUI-statsd-16.jar`, `prebuilts/libs/WindowManager-Shell-16.jar`, `prebuilts/libs/README.md` (excludes `framework-10..15.jar`, `seeder.jar`, `QuickstepResLib.jar`)
   - **Approx. Download / Extracted Size:** **~80–110 MB** (vs ~905 MB full repo)
   - **Destination:** `third_party/lawnchair` (or separate Gradle workspace `apps/kairo-os-shell` wired via `:kairo-core-android`)
   - **Reason:** Provides authentic AOSP Android 16 `Launcher3` + Pixel Lawnchair shell & required internal Gradle subprojects.
2. **Lawnchair AOSP `libs/systemui` Submodule**
   - **URL:** `https://github.com/LawnchairLauncher/platform_frameworks_libs_systemui.git` (verified in `16-dev/.gitmodules`)
   - **Branch:** `16-dev` (pinned commit from Lawnchair submodule)
   - **Required Paths:** `iconloaderlib/`, `searchuilib/`, `animationlib/`, `msdllib/`, `contextualeducationlib/`, `viewcapturelib/`, `displaylib/`, `mechanics/`
   - **Approx. Size:** **~10–15 MB** (`--depth 1`)
   - **Destination:** `third_party/lawnchair/platform_frameworks_libs_systemui`
   - **Reason:** Mandatory Gradle modules required directly by `16-dev/settings.gradle`.
3. **Terminal Library — `connectbot/termlib` (Stage 3)**
   - **URL:** `https://github.com/connectbot/termlib.git`
   - **Branch:** `main`
   - **Required Paths:** `lib/` (`libvterm` C++ JNI + Compose `Terminal`), `LICENSE`
   - **Approx. Size:** **< 5 MB**
   - **Destination:** `third_party/termlib`
   - **Reason:** Replaces manual Compose terminal box with real VT100/xterm-256color `libvterm` engine.
4. **`AOSP DocumentsUI` (Stage 3 Reference / Selective UI Port)**
   - **URL:** `https://android.googlesource.com/platform/packages/modules/DocumentsUI`
   - **Branch:** `android15-release` or `android16-release`
   - **Approx. Size:** **~15–20 MB** (`--depth 1`)
   - **Reason:** Source reference/UI components for the `DocumentsProvider`-backed Kairo file manager.

### Build & Target Device Constraints (Redmi 9 Power)
- **Target Device:** Snapdragon 662, Adreno 610, 4 GB RAM, 64 GB storage, no laptop.
- **Build Strategy ($0 budget):** All Rust NDK cross-compilation (`aarch64-linux-android` + `armv7-linux-androideabi`), UniFFI generation, and Android Gradle/APK builds run exclusively on **GitHub Actions (`ubuntu-latest`)**; `/data` on the dev container currently has **1.8 GB free**, so large Rust/Android artifacts must target CI rather than `/data`.
- **APK Footprint Target:** Keep `arm64-v8a` primary ABI for Redmi 9 Power debug artifacts when testing locally, strip unneeded Lawnchair icons/feeds, and cap H.264 decode buffers to Adreno 610-friendly 1080p30/60 single-pipeline allocation to keep RSS well under Android's low-memory threshold on 4 GB RAM.

---

## 11. Existing Code Migration Plan

**Nothing is deleted immediately.** Existing work is classified cleanly:

| Existing Path | Classification | Rationale & Action |
|---|---|---|
| `crates/*`, `apps/kairo-agent/*`, `apps/kairo-cli/*` | **RETAIN** | Verified Rust backend (218 tests passing), UniFFI bridge, security fixes, Wayland/X11/Windows/bridge adapters. Extend only for multi-surface ACLs, persistence, and desktop metadata completeness. |
| [`apps/kairo-web/`](file:///data/home/Downloads/Kairo/apps/kairo-web), [`packages/kairo-runtime/`](file:///data/home/Downloads/Kairo/packages/kairo-runtime), [`apps/kairo-desktop/`](file:///data/home/Downloads/Kairo/apps/kairo-desktop) | **FREEZE** | Preserve untouched per architectural policy. |
| [`HostProfile.kt`](file:///data/home/Downloads/Kairo/apps/kairo-android/app/src/main/java/dev/kairo/mobile/data/HostProfile.kt), [`KeystoreProfileStore.kt`](file:///data/home/Downloads/Kairo/apps/kairo-android/app/src/main/java/dev/kairo/mobile/security/KeystoreProfileStore.kt), [`KairoRepository.kt`](file:///data/home/Downloads/Kairo/apps/kairo-android/app/src/main/java/dev/kairo/mobile/core/KairoRepository.kt) | **RETAIN / ADAPT** | Core Android Gateway + FFI session/data client shared by both **Kairo App** and **Kairo OS** (`:kairo-core-android` library module). |
| [`H264StreamDecoder.kt`](file:///data/home/Downloads/Kairo/apps/kairo-android/app/src/main/java/dev/kairo/mobile/video/H264StreamDecoder.kt), [`HostProfileModelTest.kt`](file:///data/home/Downloads/Kairo/apps/kairo-android/app/src/test/java/dev/kairo/mobile/HostProfileModelTest.kt), [`AnnexBParserTest.kt`](file:///data/home/Downloads/Kairo/apps/kairo-android/app/src/test/java/dev/kairo/mobile/AnnexBParserTest.kt) | **RETAIN / FIX** | Hardware MediaCodec Annex-B decoder & tests; fix line 63 `Int`/`Byte` test compile bug in Stage 0. |
| [`OnboardingScreen.kt`](file:///data/home/Downloads/Kairo/apps/kairo-android/app/src/main/java/dev/kairo/mobile/ui/onboarding/OnboardingScreen.kt), [`MainActivity.kt`](file:///data/home/Downloads/Kairo/apps/kairo-android/app/src/main/java/dev/kairo/mobile/MainActivity.kt), [`KairoTheme.kt`](file:///data/home/Downloads/Kairo/apps/kairo-android/app/src/main/java/dev/kairo/mobile/ui/theme/KairoTheme.kt) | **ADAPT** | Slim `MainActivity` + `OnboardingScreen` strictly into the **Kairo App Gateway** (saved machines, SSH trust/provision, connect/disconnect, Enter/Exit Kairo OS Activity). |
| [`RemoteSurfaceScreen.kt`](file:///data/home/Downloads/Kairo/apps/kairo-android/app/src/main/java/dev/kairo/mobile/ui/surface/RemoteSurfaceScreen.kt) | **ADAPT** | Evolve `SurfaceView` + touch/IME/DPI bridge into Kairo OS's multi-surface Adaptive Application Container. |
| [`HomeScreen.kt`](file:///data/home/Downloads/Kairo/apps/kairo-android/app/src/main/java/dev/kairo/mobile/ui/home/HomeScreen.kt) (1,619L) | **REPLACE** | Replace bespoke Compose grid/drawer/search with adapted `LawnchairLauncher/lawnchair` (AOSP `Launcher3`) shell module. Keep as fallback reference until Lawnchair shell boots. |
| [`TerminalScreen.kt`](file:///data/home/Downloads/Kairo/apps/kairo-android/app/src/main/java/dev/kairo/mobile/ui/terminal/TerminalScreen.kt) (576L) | **REPLACE** | Replace bespoke Compose text terminal with `connectbot/termlib` (`libvterm`) or `termux/terminal-view` bound to `KairoRepository` PTY stream. |
| [`FilesScreen.kt`](file:///data/home/Downloads/Kairo/apps/kairo-android/app/src/main/java/dev/kairo/mobile/ui/files/FilesScreen.kt) (758L) | **REPLACE** | Replace bespoke Compose file list (preserving existing uncommitted diff until migrated) with `KairoDocumentsProvider` + `DocumentsUI`-derived browser. |
| [`SystemScreen.kt`](file:///data/home/Downloads/Kairo/apps/kairo-android/app/src/main/java/dev/kairo/mobile/ui/system/SystemScreen.kt) (1,241L) | **REPLACE** | Replace bespoke settings tab with `SettingsLib`-patterned Kairo Host Control Panel & Quick Settings/Notification drawer inside Kairo OS. |

---

## 12. Security Status

### Verified Fixes in Current Codebase
- **`SEC-06` (Token Leakage):** Fixed in [`server.rs#L233`](file:///data/home/Downloads/Kairo/apps/kairo-agent/src/server.rs#L233) — logs `auth_configured` boolean only, never raw bootstrap tokens.
- **`SEC-12` (TLS / Public Bind Policy):** Fixed in [`server.rs`](file:///data/home/Downloads/Kairo/apps/kairo-agent/src/server.rs) (`validate_transport_policy`, `build_tls_acceptor`) + client TLS pinning ([`tls.rs`](file:///data/home/Downloads/Kairo/crates/kairo-client-ffi/src/tls.rs)).
- **`SEC-07` (Token Expiry & Revocation):** Partially fixed in [`apps/kairo-agent/src/auth.rs`](file:///data/home/Downloads/Kairo/apps/kairo-agent/src/auth.rs) (`TokenManager::issue`, `revoke`, `validate` with constant-time compare and bounded TTL).
- **`SEC-03` (RBAC Auth Enforcement):** Fixed in [`crates/kairo-core/src/auth.rs`](file:///data/home/Downloads/Kairo/crates/kairo-core/src/auth.rs) — `OperationLevel::Read` rejects `!auth.authenticated || actor_id.trim().is_empty()`.
- **`SEC-13` (Unified Scoped Filesystem):** Fixed for main FS opcodes in [`session.rs`](file:///data/home/Downloads/Kairo/apps/kairo-agent/src/session.rs) — `FsListDirectory`, `FsReadFile`, `FsWriteFile`, `FsDelete`, `FsWatch` route through `self.core.fs()`.
- **`SEC-08` (Bounded WS & Process Group Cleanup):** Fixed via [`hardened_ws_config`](file:///data/home/Downloads/Kairo/apps/kairo-agent/src/server.rs#L146) (`MAX_MESSAGE_LEN`) and [`crates/kairo-core/src/runtime.rs#L528`](file:///data/home/Downloads/Kairo/crates/kairo-core/src/runtime.rs#L528) (`command.process_group(0)` + `signal_kill_group`).
- **`SEC-14` (SSH Host Key Verification):** Fixed in [`ssh.rs`](file:///data/home/Downloads/Kairo/crates/kairo-client-ffi/src/ssh.rs) (TOFU/known-hosts verification & user confirmation flow).

### Remaining Blockers (Public Exposure Strictly Prohibited Until Resolved)
1. **Surface Ownership & Session Isolation (High):** `AppManager` in [`server.rs#L193`](file:///data/home/Downloads/Kairo/apps/kairo-agent/src/server.rs#L193) is shared globally across all connections without per-actor/per-session ownership checks on `surface_id` (`GuiInput`, `GuiResize`, `GuiClose`, `AppClose`).
2. **Host Process Isolation (High):** OS-level session/app sandboxing (rootless `systemd-run --user` scope / namespace or `podman` isolation) is not yet enforced in `AppManager` / `PtyManager` — remote apps run directly in the agent user's OS session.
3. **Persistent Token Revocation (Medium):** `TokenManager::revoked_ids` ([`apps/kairo-agent/src/auth.rs`](file:///data/home/Downloads/Kairo/apps/kairo-agent/src/auth.rs)) is stored purely in memory and clears on agent restart.
4. **Legacy FS Module Cleanup (Low):** [`apps/kairo-agent/src/fs.rs`](file:///data/home/Downloads/Kairo/apps/kairo-agent/src/fs.rs) remains imported in [`session.rs#L50`](file:///data/home/Downloads/Kairo/apps/kairo-agent/src/session.rs#L50); audit `watch_resolved` or remove legacy `fs.rs` fallback cleanly.

---

## 13. Technical Blockers

1. **Android Unit Test Build Failure (`ed621a4`):** [`AnnexBParserTest.kt#L63`](file:///data/home/Downloads/Kairo/apps/kairo-android/app/src/test/java/dev/kairo/mobile/AnnexBParserTest.kt#L63) prevents `:app:compileDebugUnitTestKotlin` from completing, blocking CI debug APK artifacts.
2. **AOSP `Launcher3` / Lawnchair Toolchain & Hidden API Coupling:** Lawnchair `16-dev` compiles against `framework-16.jar` / `SystemUI-core-16.jar` / `WindowManager-Shell-16.jar` / `SystemUI-statsd-16.jar` (36.7 MB `compileOnly` stubs) and requires **JDK 21 + Gradle 9.9.4 + AGP 9.5.3 + `compileSdk 37.2`** (or **`15-dev`**: JDK 17 + Gradle 9.3.0 + AGP 9.0.1 + `compileSdk 36.1`), whereas our current `apps/kairo-android` uses JDK 17 + Gradle 8.10.2 + AGP 8.7.2 + `compileSdk 35`. The Gateway/Core Android modules and Lawnchair shell must align on the upgraded Gradle 9 wrapper inside an isolated module layout (`:kairo-core-android` + `:kairo-os-shell`).
3. **Rootless Single-Activity Windowing:** Android does not allow an unprivileged APK to spawn independent OS-level floating windows for remote X11/Wayland apps without `SYSTEM_ALERT_WINDOW` overlays. Kairo OS must present multi-window / tabbed remote app surfaces inside its own Kairo OS shell Activity (matching FreeRDP Android RAIL), with Android `DocumentsProvider` and `ROLE_HOME` bridging native OS integration cleanly.
4. **Upstream Lawnchair Legal/Asset Hygiene:** Must strip Lawnchair proprietary/ARR logo & branding assets, telemetry, and non-Kairo search/feed plugins during integration.

---

## 14. Incremental Roadmap (Gated on Approval)

- **Stage 0 — Stabilize CI & Split Gateway Module (No New Screens):**
  Fix [`AnnexBParserTest.kt#L63`](file:///data/home/Downloads/Kairo/apps/kairo-android/app/src/test/java/dev/kairo/mobile/AnnexBParserTest.kt#L63) so Android CI builds green APKs; refactor `apps/kairo-android` into `:kairo-core-android` (Repo, Keystore, MediaCodec, UniFFI) + `:app` (**Kairo App Gateway** only: machine list, onboarding, connect/disconnect, Enter/Exit Kairo OS).
- **Stage 1 / Phase A PoC — Acquire & Compile Pixel/AOSP Foundation + Remote App Launch:**
  With user approval, run sparse shallow checkout of `LawnchairLauncher/lawnchair` (`16-dev`, or `15-dev` if chosen) + `platform_frameworks_libs_systemui` (~90–125 MB total); upgrade Android CI to Gradle 9 + JDK 21 (`16-dev`), rebrand and stub Quickstep/SystemUI proxy hooks, wire **Kairo App Gateway → KairoLauncherActivity → `KairoRemoteAppsSource`** so real Linux desktop apps (verified against live `kairo-agent` + `Xvfb`/`xterm`) appear in Launcher3/Lawnchair and launch into Kairo's `SurfaceView` + `MediaCodec` window with real host execution, verified via green CI APK artifact.
- **Stage 2 — Adaptive Multi-Surface Compositor & `RecentsView`:**
  Plug `GuiResize` dynamic DPI/orientation adaptation, pinch/pan fallback, touch/IME dispatch, workspace pinning, `SearchTargetFactory` remote app search, and `RecentsView`-style active session switching into the Kairo OS shell.
- **Stage 3 — Real Terminal & Real Files (`termlib` + `DocumentsProvider`):**
  Integrate `connectbot/termlib` (`libvterm`) bound to `PtyOpen`/`PtyData`, and implement `KairoDocumentsProvider` + `DocumentsUI`-derived browser bound to `KairoCore` FS; deprecate/remove `TerminalScreen.kt` and `FilesScreen.kt`.
- **Stage 4 — Settings, Quick Settings & Security Hardening Gate:**
  Build `SettingsLib`-patterned remote host control center + Quick Settings/Notification drawer; close remaining security blockers (`surface_id` session ACLs, persistent token revocation store, host process scope isolation, remove legacy `fs.rs`) before any external/public exposure.
