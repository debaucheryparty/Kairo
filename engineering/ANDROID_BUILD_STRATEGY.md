# Android Build Strategy & Tooling (`apps/kairo-android` + `crates/kairo-client-ffi`)

**Status:** Phase 0 architecture & build plan (implementation begins after Phase 1 UniFFI CI spike).  
**Target Constraints:**
- Development and testing conducted entirely via an **Android smartphone** and remote servers (no laptop).
- Primary target device class: **Snapdragon 662 / Adreno 610 / 4 GB RAM** (`arm64-v8a`).
- **$0 mandatory infrastructure cost** — all builds, lints, and APK generation run on free-tier **GitHub Actions** (`ubuntu-latest`).
- **Low-storage build hosts** (such as InstaBox sandboxes) never install the full Android SDK/NDK locally; CI owns Android builds.

---

## 1. Approved Mobile Stack

| Layer | Choice | Notes |
|---|---|---|
| **UI & OS Shell** | **Kotlin + Jetpack Compose + Material 3** | Dynamic Color (`dynamicLightColorScheme` / `dynamicDarkColorScheme`), selective Lawnchair / AOSP Launcher3 UX patterns (without pulling heavy AOSP `Quickstep` privileged APIs or full Launcher3 Soong builds). |
| **Native Video Render** | **Android `MediaCodec` + `SurfaceView`** | Hardware H.264 decode (`OMX.qcom` / MediaTek / C2) direct to `Surface` with zero CPU pixel copies and zero WebView overhead. |
| **Stream Buffering** | **Codec-aware queue + keyframe (IDR) recovery** | Never blindly drop dependent P/B-frames on backlog; keep GOP/reference dependency intact and request an IDR keyframe on stall/packet loss or attach. |
| **Shared Wire/Transport Core** | **Rust (`kairo-protocol` + `kairo-transport`) via UniFFI** | Prevents protocol/codec drift and keeps framing, TLS, reconnect backoff, and reverse-tunnel I/O out of the JVM GC. |
| **SDK Targets** | `minSdk = 29` (Android 10), `targetSdk = 35` | Covers Snapdragon 662 fleet, guarantees Scoped Storage, Android Keystore hardware-backed keys, and `MediaCodec` async callbacks. |

---

## 2. Required Tooling (CI-Hosted)

| Tool | Purpose | Where Installed |
|---|---|---|
| **OpenJDK 17** (`actions/setup-java@v4`, Temurin) | Gradle + Android Gradle Plugin execution | GitHub Actions (`ubuntu-latest`) |
| **Android SDK Command-Line Tools** (`android-actions/setup-android@v3`) | `platforms;android-35`, `build-tools;35.0.0`, `platform-tools` | GitHub Actions (`ubuntu-latest`) |
| **Android NDK r27 LTS** (`27.x`) | Cross-compiling Rust `cdylib` (`libkairo_client_ffi.so`) for Android ABIs | GitHub Actions (`ubuntu-latest`) |
| **Rust `aarch64-linux-android` (+ optional `x86_64-linux-android`)** | Target triples for Snapdragon 662 (`arm64-v8a`) and CI emulators | GitHub Actions via `dtolnay/rust-toolchain@stable` |
| **`cargo-ndk`** (`cargo install cargo-ndk --locked` or binary cache) | Bridges Cargo + Android NDK clang linker and outputs `jniLibs/<abi>/` | GitHub Actions (`ubuntu-latest`) |
| **`uniffi-bindgen`** (pinned crate version matching `uniffi`) | Generates Kotlin bindings from `kairo-client-ffi` UDL/proc-macros | GitHub Actions (`ubuntu-latest`) |
| **`protobuf-compiler` (`protoc`)** | Required by `kairo-protocol/build.rs` (`prost-build`) | GitHub Actions (`ubuntu-latest`) |

---

## 3. Two-Stage CI Validation Plan

### Stage A — Phase 1 Gate: UniFFI + Android Cross-Compile Spike
*Mandatory before writing extensive Android FFI bindings.*
1. Add a minimal `crates/kairo-client-ffi` crate depending on `kairo-common` and `kairo-protocol` (with a trivial round-trip function via `uniffi`).
2. Add a lightweight `.github/workflows/android-ndk-check.yml` job on `ubuntu-latest`:
   - Install `protobuf-compiler`, NDK r27, `cargo-ndk`, and target `aarch64-linux-android`.
   - Run `cargo ndk -t arm64-v8a build -p kairo-client-ffi` and generate Kotlin bindings with `uniffi-bindgen`.
   - Verify exit `0` and inspect `.so` + generated `.kt` size/warnings before scaling FFI surface.

### Stage B — Phase 3+: Automated APK Builds (`android-ci.yml`)
1. Trigger on `push` to `main` (touching `apps/kairo-android/**` or `crates/kairo-client-ffi/**`), PRs, and `v*-android` / `workflow_dispatch`.
2. Build `libkairo_client_ffi.so` for `arm64-v8a` (primary SD 662 ABI; keep single-ABI builds fast/small for debug APKs) into `apps/kairo-android/app/src/main/jniLibs/arm64-v8a/`.
3. Run Gradle `./gradlew :app:testDebugUnitTest :app:assembleDebug` and upload `kairo-mobile-debug.apk` as a downloadable GitHub Actions artifact so the project owner installs directly from the smartphone browser.
4. For release tags, sign `assembleRelease` using GitHub Actions repository secrets (`ANDROID_KEYSTORE_BASE64`, `ANDROID_KEY_ALIAS`, `ANDROID_STORE_PASSWORD`, `ANDROID_KEY_PASSWORD`) — never stored in git.

---

## 4. Snapdragon 662 / 4 GB RAM Guardrails

- **No WebView / Chromium runtime** inside `kairo-android` (saves ~250–400 MB RAM).
- **Single live decoded video surface** in foreground; switching apps pauses background stream and retains last keyframe/snapshot thumbnail for the multitasking switcher.
- **Codec-aware buffering:** drop only expired complete GOPs or trigger IDR recovery via control plane — never drop arbitrary P-frames mid-GOP (which causes macroblock corruption in `MediaCodec`).
- **Scoped APK ABI splits** (`arm64-v8a` first) keep APK download size low over mobile data.
