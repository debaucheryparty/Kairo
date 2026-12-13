# Kairo Test Matrix

This document separates **what exists in the source tree** from **what was actually executed**.
Only real runs are recorded in the historical sections; declared test counts below are static
source counts, not claims that every test passed today.

Platforms referenced:

- **Windows** dev host (historical): Windows 11, PowerShell 5.1, rustc/cargo 1.96.0, Node 24.20.0.
- **Linux** verification host (historical): InstaBox machine `m_agq3cscsuugpmq6rcmyfurqrlq`
  (Debian 13 trixie, kernel 6.18.60-instabox, x86_64, 4 vCPU, 8 GiB, rustc 1.99.0,
  Node 22.23.3, pnpm, docker, passwordless sudo).
- **Linux CI**: `.github/workflows/rust-ci.yml` on `ubuntu-latest`.
- **Android CI**: `.github/workflows/android-ci.yml` on `ubuntu-latest` (JVM tests + APK build).
- **Physical hardware**: Snapdragon 662 / 4 GB Android phone, driven manually by
  [`scripts/android-soak.sh`](../scripts/android-soak.sh) — see
  [`PHASE_5_SOAK.md`](PHASE_5_SOAK.md).

---

## Current test inventory (verified from source, 2026-12-12)

Counts were produced from the working tree on **2026-12-12** (base commit `0f4c510` plus
uncommitted Phase 5 work) with:

```bash
# Rust integration suites and per-file declared test functions
for f in $(find apps/kairo-agent/tests apps/kairo-cli/tests crates/*/tests -name '*.rs'); do
  printf '%s %s\n' "$(grep -cE '^\s*#\[(tokio::)?test\]' "$f")" "$f"
done

# Rust unit tests inside src/ files that contain #[cfg(test)]
grep -rE '^\s*#\[(tokio::)?test\]' apps/kairo-agent/src crates/*/src

# Android JVM unit tests
grep -rE '^\s*@Test' apps/kairo-android --include='*.kt' --include='*Test.kt'
```

Counts are **declared test functions** (`#[test]`, `#[tokio::test]`, `@Test`). Ignored tests are
included and called out. Test files added after this snapshot are not listed; re-run the commands
above when the tree changes.

### Rust integration test files (workspace members)

| Test file | Declared tests | Runs on Linux CI |
|---|---|---|
| `apps/kairo-agent/tests/audit_test.rs` | 3 | yes |
| `apps/kairo-agent/tests/bridge_e2e_test.rs` | 1 | yes |
| `apps/kairo-agent/tests/discovery_test.rs` | 6 | yes |
| `apps/kairo-agent/tests/filesystem_test.rs` | 2 | yes |
| `apps/kairo-agent/tests/handshake_test.rs` | 3 | yes |
| `apps/kairo-agent/tests/isolation_e2e_test.rs` | 8 | yes |
| `apps/kairo-agent/tests/logging_test.rs` | 1 | yes |
| `apps/kairo-agent/tests/media_and_notification_test.rs` | 37 | yes (Unix branches included) |
| `apps/kairo-agent/tests/metrics_test.rs` | 1 | yes |
| `apps/kairo-agent/tests/process_test.rs` | 1 | yes |
| `apps/kairo-agent/tests/remote_surface_test.rs` | 4 | yes |
| `apps/kairo-agent/tests/security_core_test.rs` | 4 | yes (one `#[cfg(unix)]` test) |
| `apps/kairo-agent/tests/system_test.rs` | 1 | yes |
| `apps/kairo-agent/tests/terminal_test.rs` | 2 | yes |
| `apps/kairo-agent/tests/wayland_e2e_test.rs` | 6 | yes on Linux; 1 test `#[ignore]` (needs headless Sway/grim/wtype/XWayland/FFmpeg) |
| `apps/kairo-cli/tests/cli_test.rs` | 4 | yes |
| `crates/kairo-bridge/tests/bridge_test.rs` | 11 | yes |
| `crates/kairo-bridge/tests/windows_native_test.rs` | 8 | partial: 6 run on Linux; 2 `#[cfg(windows)]`, 1 `#[ignore]` (interactive desktop) |
| `crates/kairo-client-ffi/tests/ffi_e2e_test.rs` | 1 | yes |
| `crates/kairo-client-ffi/tests/jitter_soak_test.rs` | 1 | yes |
| `crates/kairo-core/tests/config_test.rs` | 6 | yes (one `#[cfg(unix)]` test) |
| `crates/kairo-core/tests/core_test.rs` | 9 | yes (platform-specific branch) |
| `crates/kairo-core/tests/dots_test.rs` | 10 | yes (one `#[cfg(unix)]` test) |
| `crates/kairo-core/tests/package_test.rs` | 8 | yes (Unix branches) |
| `crates/kairo-core/tests/runtime_test.rs` | 6 | yes (Windows/Unix branches) |
| `crates/kairo-core/tests/userspace_test.rs` | 7 | yes |
| **Total** | **26 files / 151 tests** | 149 compile on Linux CI (148 run, 1 ignored compositor test); 2 Windows-only (1 of those ignored as interactive) |

### Rust unit tests (`src/`)

| Crate | Files containing `#[cfg(test)]` | Declared tests | Runs on Linux CI |
|---|---|---|---|
| `apps/kairo-agent` | 15 | 40 | yes |
| `apps/kairo-cli` | 0 | 0 | n/a |
| `crates/kairo-bridge` | 5 | 45 | yes |
| `crates/kairo-client-ffi` | 2 | 4 | yes |
| `crates/kairo-common` | 0 | 0 | n/a |
| `crates/kairo-core` | 2 | 12 | yes |
| `crates/kairo-discovery` | 9 | 37 | yes |
| `crates/kairo-protocol` | 1 | 7 | yes |
| `crates/kairo-transport` | 2 | 3 | yes |
| **Total** | **36 files** | **148 tests** | all |

### Android JVM unit tests

There are no `src/androidTest` instrumentation sources in `apps/kairo-android` today. The only
Android tests are JVM unit tests, run by `android-ci.yml`:

| Test file | `@Test` methods | Gradle task |
|---|---|---|
| `apps/kairo-android/app/src/test/java/dev/kairo/mobile/AnnexBParserTest.kt` | 7 | `:app:testDebugUnitTest` |
| `apps/kairo-android/app/src/test/java/dev/kairo/mobile/HostProfileModelTest.kt` | 10 | `:app:testDebugUnitTest` |
| `apps/kairo-android/kairo-core/src/test/java/dev/kairo/mobile/core/FrameBudgetSoakTest.kt` | 2 | `:kairo-core:testDebugUnitTest` |
| `apps/kairo-android/kairo-core/src/test/java/dev/kairo/mobile/core/SnapshotCacheTest.kt` | 3 | `:kairo-core:testDebugUnitTest` |
| `apps/kairo-android/kairo-core/src/test/java/dev/kairo/mobile/video/AnnexBScannerTest.kt` | 2 | `:kairo-core:testDebugUnitTest` |
| `apps/kairo-android/kairo-core/src/test/java/dev/kairo/mobile/video/DecoderSyncPolicyTest.kt` | 4 | `:kairo-core:testDebugUnitTest` |
| **Total** | **6 files / 28 tests** | JVM only (not a device test) |

The Kairo OS launcher module is upstream Lawnchair plus the Kairo overlay; its tests are not
imported by `apps/kairo-android/settings.gradle.kts` (`:kairo-core`, `:app` only).

### TypeScript

`packages/` and the frozen `apps/kairo-web` / `apps/kairo-desktop` have **no `*.test.*` / `*.spec.*`
files**. `package.json` exposes only `typecheck` and `lint`; there is no JS test runner configured.

---

## Where tests execute

| Gate | Command / job | Environment | Status |
|---|---|---|---|
| Rust format | `cargo fmt --all -- --check` (`rust-ci` → Format check) | Linux CI | configured |
| Rust lints | `cargo clippy --workspace --all-targets -- -D warnings` | Linux CI | configured |
| Rust compile | `cargo check --workspace` | Linux CI | configured |
| Rust tests | `cargo test --workspace --no-fail-fast` | Linux CI (installs `protobuf-compiler`, `xvfb`, `xterm`, X11 utilities, `xfonts-base`, `ffmpeg`) | configured |
| UniFFI / NDK cross-compile | `android-ndk-check.yml` + `cargo ndk` build in `android-ci` | Linux CI | configured |
| Android JVM tests | `gradle :kairo-core:testDebugUnitTest :app:testDebugUnitTest :app:assembleDebug` | Linux CI | configured |
| Kairo OS release APK | `assembleLawnWithQuickstepGithubRelease`, manifest + `apksigner` v2/v3 checks | Linux CI | configured |
| Kairo OS hardware soak | `./scripts/android-soak.sh` on a physical SD 662 / 4 GB device | physical hardware | **manual — not CI** |

The soak harness is intentionally not scheduled in GitHub Actions. Headless CI has no Snapdragon
662, no thermal sensors, and no hardware `MediaCodec`; its PASS/FAIL has no meaning there. Physical
soak evidence must be produced by running the harness on hardware and attaching
`soak-results/<timestamp>/summary.txt`.

---

## Historical executed verification (preserved)

These are real runs from the preserved `M0–M9` foundation; they are not re-runs of the current
tree. New Phase 3–5 test files listed in the inventory above were added after these runs.

| Command | Date | Platform | Result | Evidence |
|---|---|---|---|---|
| `cargo check --workspace` | 2026-11-11 | Windows | PASS (2 unused-import warnings, fixed) | session logs |
| `cargo test --workspace --no-fail-fast` (baseline, pre-fmt) | 2026-11-11 | Windows | 1 failure: stale exact-count assertion in `filesystem_test` (session now creates the managed root); all other suites pass | test-run3.log |
| `cargo test -p kairo-core` / `-test filesystem_test` (post-fix) | 2026-11-11 | Windows | PASS 6/6 · 2/2 | core_test updated to current bridge runner API |
| `cargo fmt --all` | 2026-11-11 | Windows | applied (pre-existing debt) | commit history |
| `cargo test --workspace` (post-fmt baseline) | 2026-11-11 | Windows | PASS: 104 tests, 0 failed | test-run4.log |
| `cargo clippy --workspace --all-targets -- -D warnings` (baseline) | 2026-11-11 | Windows | PASS after removing 2 leftover imports | clippy2.log |
| `cargo test --workspace` (after M2 fs hardening) | 2026-11-11 | Windows | PASS: 106 tests, 0 failed | test-run5.log |
| `cargo test --workspace` (after M3 userspace) | 2026-11-11 | Windows | PASS: 113 tests, 0 failed | test-run6.log |
| `cargo clippy --workspace --all-targets -- -D warnings` (after M3) | 2026-11-11 | Windows | **PASS (exit 0)** | clippy3.log |
| `cargo check --workspace` | 2026-11-11 | Linux | PASS (after installing `protobuf-compiler` + webkit2gtk dev packages + building the agent sidecar into `apps/kairo-desktop/src-tauri/binaries/` per tauri.conf.json externalBin — gitignored, so a clean checkout needs this prep step; M10 work) | /tmp/kairo-check.log on box |
| `cargo fmt --all -- --check` | 2026-11-11 | Linux | PASS (gates 3–7) | /tmp/kairo-fmt.log |
| `cargo clippy -D warnings` | 2026-11-11 | Linux | PASS (gate 4 found 4 rustc-1.99-only lint errors, fixed in 6c74259; gate 7 re-confirmed after M3) | /tmp/kairo-clippy.log |
| `cargo test --workspace` (gates 3–6) | 2026-11-11 | Linux | verification found and fixed 4 real defects: apt-lock false positive (109754d), Xvfb display race (caf03ed), windows-only traversal expectation (6c74259), parallel tests sharing one display (5dd6c19) | /tmp/kairo-test.log |
| `cargo test --workspace` (gate 7, after M3) | 2026-11-11 | Linux | **PASS: 115 tests, 0 failed** | /tmp/kairo-test.log |
| `cargo test --workspace` (after M6 packages, gate 8) | 2026-11-11 | Windows | **PASS: 120 tests, 0 failed** (HTTP test run with `KAIRO_TEST_HTTP=1`) | test-run7.log |
| `cargo test --workspace` (after M6, gate 8, `KAIRO_TEST_HTTP=1`) | 2026-11-11 | Linux | **PASS: 123 tests, 0 failed**; fmt + clippy `-D warnings` PASS; real HTTP artifact acquisition verified against a local server on the box | /tmp/kairo-test.log on box |
| `cargo test --workspace` (after M7 runtime, gate 9d, `KAIRO_TEST_HTTP=1`) | 2026-11-11 | Windows | **PASS: 126 tests, 0 failed** | test-run8.log |
| `cargo test --workspace` (after M7, gate 9d, `KAIRO_TEST_HTTP=1`) | 2026-11-11 | Linux | **PASS: 129 tests, 0 failed**; fmt + clippy `-D warnings` PASS; SIGTERM-based graceful stop exercised on the box | /tmp/kairo-test.log on box |
| `cargo test --workspace` (after M4 config engine + protocol cap, gate 10, `KAIRO_TEST_HTTP=1`) | 2026-11-12 | Windows | **PASS: 133 tests, 0 failed** | test-run9.log |
| `cargo test --workspace` (gate 10, `KAIRO_TEST_HTTP=1`) | 2026-11-12 | Linux | **PASS: 137 tests, 0 failed**; fmt + clippy `-D warnings` PASS | /tmp/kairo-test.log on box |
| `cargo test --workspace` (after M9 CLI, gate 12, `KAIRO_TEST_HTTP=1`) | 2026-11-12 | Windows | **PASS: 146 tests, 0 failed** (incl. 4 end-to-end CLI tests driving the real binary) | test-run11.log |
| `cargo test --workspace` (gate 12, `KAIRO_TEST_HTTP=1`) | 2026-11-12 | Linux | **PASS: 151 tests, 0 failed**; fmt + clippy `-D warnings` PASS | /tmp/kairo-test.log on box |
| `cargo test --workspace` (after M5 dots, gate 11, `KAIRO_TEST_HTTP=1`) | 2026-11-12 | Windows | **PASS: 142 tests, 0 failed** | test-run10.log |
| `cargo test --workspace` (gate 11, `KAIRO_TEST_HTTP=1`) | 2026-11-12 | Linux | **PASS: 147 tests, 0 failed**; clippy `-D warnings` PASS; fmt initially found rustfmt drift from hand-built code — fixed in 07f09d3, fmt re-verified PASS on the box | /tmp/kairo-test.log on box |
| `cargo test --workspace --no-fail-fast` (after M8 observability, gate 13, `KAIRO_TEST_HTTP=1`) | 2026-11-12 | Windows | **PASS: 149 tests, 0 failed** (incl. new logging e2e test + session classification test) | /tmp/kairo-m8-http.log |
| `cargo test --workspace` + fmt + clippy `-D warnings` (gate 13, `KAIRO_TEST_HTTP=1`) | 2026-11-12 | Linux | **PASS: 154 tests, 0 failed**; fmt + clippy PASS; run after `cargo clean` because the box disk filled at 99% from accumulated artifacts — doubles as a fresh-build verification | /tmp/{t,f,c}.log on box |
| live smoke: agent started with `--log-dir` + `--log-json`, real WS client connects then closes | 2026-11-12 | Windows | JSON lines written to `kairo-agent.log.2026-11-12`; the session's handshake-failure line carries `span.session_id`; the session-end line carries `"classification":"transport"` | manual run, output inspected inline |

### Historical suite counts (2026-11-11 Windows baseline, 104 tests)

Superseded by the current inventory above; kept for traceability only.

| Suite | Result |
|---|---|
| kairo-agent unit (lib) | 14 passed |
| kairo-agent tests/audit_test | 3 passed |
| kairo-agent tests/bridge_e2e_test | 1 passed |
| kairo-agent tests/discovery_test | 6 passed |
| kairo-agent tests/filesystem_test | 2 passed (after fix) |
| kairo-agent tests/handshake_test | 3 passed |
| kairo-agent tests/media_and_notification_test | 3 passed |
| kairo-agent tests/metrics_test | 1 passed |
| kairo-agent tests/process_test | 1 passed |
| kairo-agent tests/remote_surface_test | 3 passed |
| kairo-agent tests/system_test | 1 passed |
| kairo-agent tests/terminal_test | 2 passed |
| kairo-bridge tests/bridge_test | 11 passed |
| kairo-common unit | 5 passed |
| kairo-core tests/core_test | 8 passed (6 original + 2 boundary tests) |
| kairo-core tests/userspace_test | 7 passed (M3) |
| kairo-discovery unit | 35 passed |
| kairo-transport unit | 5 passed |
| kairo-protocol unit | 3 passed |

---

## Linux environment prerequisites (historical; M10 installer inputs)

- `protobuf-compiler` (kairo-protocol build.rs needs `protoc`)
- Tauri desktop crate: `libwebkit2gtk-4.1-dev build-essential libxdo-dev libssl-dev
  libayatana-appindicator3-dev librsvg2-dev libgtk-3-dev`
- Agent sidecar prep: build `kairo-agent`, copy to
  `apps/kairo-desktop/src-tauri/binaries/kairo-backend-<target>` per `tauri.conf.json` externalBin
- Remote GUI: `xvfb xterm x11-utils x11-xserver-utils xfonts-base` (xterm without bitmap fonts
  does not draw → no damage frames)
- Current `rust-ci.yml` installs only the subset it needs: `protobuf-compiler`, `xvfb`, `xterm`,
  X11 utilities, `xfonts-base`, `ffmpeg`.

---

## Known gaps (current)

1. **No physical-device soak result is recorded yet.** The harness and protocol exist
   ([`PHASE_5_SOAK.md`](PHASE_5_SOAK.md)); a PASS requires running it on an SD 662 / 4 GB phone
   and attaching `summary.txt`.
2. **No Android instrumentation tests.** `apps/kairo-android` has JVM unit tests only; no
   `androidTest` suite drives Compose, `MediaCodec`, `SurfaceView`, or Keystore on a device.
3. **Windows-gated tests are not exercised by CI.** `crates/kairo-bridge/tests/windows_native_test.rs`
   has 2 `#[cfg(windows)]` tests and 1 interactive `#[ignore]` test; the only current Rust CI
   runner is `ubuntu-latest`. `.github/workflows/desktop-release.yml` builds the frozen desktop app
   on tags but is not a test gate.
4. **Compositor-dependent coverage is opt-in.** `wayland_e2e_test.rs` runs on Linux, but its full
   Sway/grim/wtype/XWayland/FFmpeg test is `#[ignore]`; CI does not install that stack.
5. **No TypeScript test runner.** `kairo-web` and `kairo-desktop` are frozen and only have
   typecheck/lint; `packages/` has no test files.
6. **Soak results are hardware-specific.** A pass on another phone, emulator, or desktop does not
   satisfy the SD 662 gate.
