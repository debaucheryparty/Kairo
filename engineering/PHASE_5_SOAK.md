# Phase 5 — Snapdragon 662 / 4 GB Hardware Soak Protocol

**Scope:** Phase 5 roadmap item 4 — *“SD 662 memory/thermal soak benchmark and release APK
signing pipeline.”* This document defines the physical-device soak gate for Kairo OS
(`dev.kairo.os`) and documents the harness at [`scripts/android-soak.sh`](../scripts/android-soak.sh).

**Related:** [`MASTER_ROADMAP.md`](MASTER_ROADMAP.md) · [`TEST_MATRIX.md`](TEST_MATRIX.md) ·
[`ANDROID_BUILD_STRATEGY.md`](ANDROID_BUILD_STRATEGY.md) ·
[`../apps/kairo-android/signing/README.md`](../apps/kairo-android/signing/README.md)

---

## 1. Honest scope note

The soak is a **physical-hardware measurement**. It cannot be replaced by headless CI:

- GitHub Actions (`android-ci.yml`) builds the Rust FFI libraries, Kairo Core unit tests,
  the legacy debug APK, and the signed Kairo OS release APK. It does **not** run a device.
- `scripts/android-soak.sh` is deliberately not wired into CI. Running it requires a connected,
  authorized Android device (`adb get-state` = `device`), and its results only mean something on
  that device.
- No soak numbers are claimed in this repository until someone runs the harness on hardware and
  attaches the generated `summary.txt` / `samples.csv`. This document defines the protocol and
  thresholds, not a measured result.

Target hardware: **Qualcomm Snapdragon 662 (SM6115 / `bengal`) with 4 GB RAM**, e.g. moto g30,
Redmi Note 10, POCO M3. Other devices can run the harness, but their numbers do not satisfy the
SD 662 gate.

---

## 2. Pass/fail thresholds

| Gate | Threshold | Enforced by |
|---|---|---|
| PSS p95 | **≤ 250 MB** (fail if > 250 MB) | harness exit 1 |
| Crashes | **0** FATAL EXCEPTION / `am_crash` entries for `dev.kairo.os` | harness exit 1 |
| ANRs | **0** `ANR in dev.kairo.os` / `am_anr` entries | harness exit 1 |
| Thermal | **never reaches status ≥ 3 (`SEVERE`)** during the run | harness exit 1 |
| Liveness | Kairo OS process is still running at the end of the soak | harness exit 1 |
| Artifact | APK package is `dev.kairo.os`; installed `versionCode` matches the verified APK | harness exit 2 |
| Signing | Signer cert SHA-256 matches the expected fingerprint (default: community keystore) | harness exit 2 |

Thermal status encoding used by Android’s `ThermalService`:

| Value | Meaning |
|---|---|
| 0 | `NONE` |
| 1 | `LIGHT` |
| 2 | `MODERATE` |
| 3 | `SEVERE` — **fail at or above this** |
| 4 | `CRITICAL` |
| 5 | `EMERGENCY` |
| 6 | `SHUTDOWN` |

PSS p95 uses a nearest-rank calculation over all parseable samples. Frame stats (janky frames,
50th/90th/95th/99th percentiles) are recorded for diagnosis but are **not** currently part of the
pass/fail gate.

---

## 3. Artifact and signing verification

Kairo OS is the patched Lawnchair launcher, not the legacy `dev.kairo.mobile` app:

- application ID: `dev.kairo.os` (from
  [`patches/lawnchair-kairo-os.patch`](../apps/kairo-android/patches/lawnchair-kairo-os.patch))
- launcher activity component: `dev.kairo.os/dev.kairo.os.KairoGatewayActivity` (`LAUNCHER` entry)
- home launcher component: `dev.kairo.os/app.lawnchair.LawnchairLauncher` (`HOME` role)
- release artifact in CI: `kairo-os-release-apk`, built from
  `third_party/lawnchair/build/outputs/apk/**/release/KairoOS*.apk` by
  [`.github/workflows/android-ci.yml`](../.github/workflows/android-ci.yml)

The harness verifies, before sampling:

1. **Package name** — must equal `KAIRO_PACKAGE` (default `dev.kairo.os`).
2. **Version** — reads `versionName` / `versionCode` with `aapt2`/`aapt` from the local release
   APK, reads the installed values from `dumpsys package dev.kairo.os`, and fails on a
   `versionCode` mismatch. A soak must exercise the verified artifact, not a stale install.
3. **Signing fingerprint** — `apksigner verify --print-certs` (fallback:
   `keytool -printcert -jarfile`) compared with `KAIRO_EXPECTED_CERT_SHA256`. The default is the
   public **community** keystore fingerprint:

   ```
   97:65:0C:0D:68:AD:1D:C3:87:85:0A:B3:1D:DD:C0:D6:17:1F:4C:8A:33:F8:CE:F5:0A:E5:F9:12:0C:E8:A6:5D
   ```

   Override the variable when CI signed with private repository secrets
   (`KAIRO_KEYSTORE_BASE64` and friends). `SOAK_SKIP_SIGNING_CHECK=1` records the fingerprint
   but does not enforce it; use only for local research builds.

If no local release APK exists, the harness pulls the installed `base.apk` from the device and
verifies that instead. When neither the APK nor `apksigner`/`keytool` is available, the run
fails unless `SOAK_ALLOW_UNVERIFIED_APK=1` is set. The certificate is public in this repository;
it is an upgrade-compatibility key, **not** proof of publisher identity.

---

## 4. Running the soak

### 4.1 Prerequisites

- Linux or macOS host with Android **platform-tools** (`adb`) on `PATH`.
- Android SDK build-tools (`aapt2`, `apksigner`) or a JDK (`keytool`). Set `ANDROID_HOME` if the
  tools are not on `PATH`.
- USB debugging authorized on the phone; `adb devices` shows `device`, not `unauthorized`.
- Kairo OS release APK built (CI artifact or local `assembleLawnWithQuickstepGithubRelease`)
  and installed on the phone.
- Phone at **80–100 % battery**, screen on, unlocked, and not charging (charging changes thermal
  behavior). Disable vendor “battery saver” and “app freeze” features that would kill the
  launcher during the run.

### 4.2 Default run

```bash
# 30 minutes, one sample every 60 s
./scripts/android-soak.sh
```

### 4.3 Phase 5 gate run (recommended)

```bash
SOAK_MINUTES=60 \
SAMPLE_INTERVAL_SEC=30 \
SOAK_SERIAL=1234567890 \
./scripts/android-soak.sh
```

The harness auto-discovers the newest `third_party/lawnchair/build/outputs/apk/**/release/KairoOS*.apk`
(override with `KAIRO_APK=/path/to/KairoOS.<version>.release.apk` when several builds coexist).

For a full load soak, open a live remote host: launch Kairo OS, connect a saved VPS profile, and
open a **GUI surface** (and optionally a terminal) before starting the harness run. The harness
does not script UI actions; a launcher-only idle run measures shell overhead, while a live surface
exercises the H.264 decoder, transport, and renderer. Record which workload was used in the handoff
notes.

### 4.4 Enforcing the target device

The harness records model, SoC, and RAM and prints a warning when the device is not SD 662/4 GB.
To make that fatal:

```bash
SOAK_REQUIRE_TARGET_DEVICE=1 ./scripts/android-soak.sh
```

SoC matching uses `KAIRO_TARGET_SOC` (default `662|sm6115|bengal`) against `ro.soc.model`,
`ro.board.platform`, and `ro.hardware`.

### 4.5 Configuration

| Variable | Default | Meaning |
|---|---|---|
| `KAIRO_PACKAGE` | `dev.kairo.os` | package under test |
| `SOAK_MINUTES` | `30` | total run length |
| `SAMPLE_INTERVAL_SEC` | `60` | seconds between samples |
| `SOAK_SERIAL` | `ANDROID_SERIAL` | adb device serial |
| `SOAK_OUTPUT_DIR` | `soak-results/<timestamp>` | result directory |
| `KAIRO_APK` | newest release APK | artifact to verify |
| `KAIRO_EXPECTED_CERT_SHA256` | community fingerprint | expected signer |
| `PSS_P95_LIMIT_MB` | `250` | PSS gate |
| `SEVERE_THERMAL_STATUS` | `3` | lowest failing thermal status |
| `SOAK_ALLOW_UNVERIFIED_APK` | `0` | allow missing verification tooling |
| `SOAK_SKIP_SIGNING_CHECK` | `0` | record but do not enforce the cert |
| `SOAK_RESET_GFXINFO` | `1` | reset frame stats before sampling |
| `SOAK_REQUIRE_TARGET_DEVICE` | `0` | fail on non-SD 662 / non-4 GB devices |

---

## 5. What is sampled

Every interval the harness runs `adb shell` commands and appends one CSV row:

| Signal | Source | Notes |
|---|---|---|
| PSS / RSS | `dumpsys meminfo dev.kairo.os` | `TOTAL` row or `TOTAL PSS:` summary, KB → MB |
| Frames / jank / percentiles | `dumpsys gfxinfo dev.kairo.os` | reset at start; 50/90/95/99th percentile |
| Thermal status | `dumpsys thermalservice` | `Thermal Status: N` |
| Thermal zone max | `dumpsys thermalservice` `mValue=` | fallback `/sys/class/thermal/thermal_zone*/temp` (milli-°C) |
| Battery | `dumpsys battery` | level % and temperature (tenths °C) |
| H.264 decoders available | `dumpsys media.codec` + `dumpsys media.player` | vendor `c2.*`/`OMX.*` AVC decoder components, software codecs filtered out |
| H.264 decoders actually used | `logcat` (`MediaCodec`, `CCodec`, `Codec2Client`) | component names seen allocating/selecting since start |
| Crashes / ANRs | `logcat` (`AndroidRuntime`, `ActivityManager`, `libc`) | filtered to `dev.kairo.os` |
| Process | `pidof dev.kairo.os` | missing PID = process death → fail |

“Active decoder” means observed in logcat during this soak, not a kernel/codec counter. Open a
live remote surface to make it meaningful. `dumpsys media.player` can be empty on newer Android
builds; the harness tolerates that and relies on `dumpsys media.codec` plus logcat.

### Output files

```
soak-results/<timestamp>/
├── samples.csv                 # one row per sample (26 columns)
├── events.log                  # filtered logcat: crashes, ANRs, codec selection
├── summary.txt                 # device, artifact, p95, thermal, counters, PASS/FAIL
├── artifact-verification.txt   # APK path, package, version, signer SHA-256
└── environment.txt             # device props, RAM, start time, thresholds
```

`summary.txt` is the artifact to attach to a Phase 5 handoff. Keep `samples.csv` for trend
analysis and `events.log` for crash attribution.

Exit codes: **0** = pass, **1** = soak failure (PSS/crash/ANR/thermal/death), **2** = harness or
artifact-verification failure.

---

## 6. Interpreting a result

- **Pass** requires all gates in §2 and a clean artifact check. A 60-minute pass at 30 s sampling
  on an SD 662 is the Phase 5 evidence; a 30-minute pass is a smoke result.
- **PSS creep** — compare `pss_min_mb`, `pss_avg_mb`, and `pss_max_mb`; a rising slope with a
  passing p95 still indicates a leak worth investigating.
- **Thermal** — `max_thermal_zone_c` is informational; the gate is the Android thermal status.
  Sustained `MODERATE` (2) is acceptable, `SEVERE` (3) is not.
- **Decoder** — if `h264_hw_decoders_active` is empty, either no remote surface was opened or the
  stream fell back to a software decoder; both need explaining before claiming hardware decode.
- **False positives** — the harness filters crashes to `dev.kairo.os`; a vendor launcher restart
  triggered by its own battery manager still shows up as process death and is a legitimate
  failure for this gate. Fix the device configuration, do not ignore it.

### Known limitations

1. The harness samples; it does not drive UI interactions or inject input.
2. Jank/frame percentiles are recorded but not gated.
3. Thermal thresholds are Android’s status enum, not device-specific temperature curves.
4. Battery drain is only observed as level/temperature, not measured in mAh.
5. Results are valid for the exact device, build, and workload used; they are not portable claims.
