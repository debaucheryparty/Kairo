#!/usr/bin/env bash
#
# Kairo OS Android hardware soak harness (Phase 5).
#
# Runs a time-boxed soak of Kairo OS (default package: dev.kairo.os) on a
# connected physical Android device such as a Snapdragon 662 / 4 GB RAM phone.
# It records PSS, frame stats, thermal status, battery, H.264 hardware decoder
# usage, and FATAL/ANR events into a CSV plus a human-readable summary.
#
# Usage:
#   ./scripts/android-soak.sh
#   SOAK_MINUTES=60 SAMPLE_INTERVAL_SEC=30 ./scripts/android-soak.sh
#   SOAK_SERIAL=1234567890 KAIRO_APK=third_party/lawnchair/.../KairoOS.apk \
#     ./scripts/android-soak.sh
#
# Configuration (environment variables):
#   KAIRO_PACKAGE              Android package under test (default: dev.kairo.os)
#   SOAK_MINUTES               Total soak duration in minutes (default: 30)
#   SAMPLE_INTERVAL_SEC        Seconds between samples (default: 60)
#   SOAK_SERIAL                adb serial; defaults to ANDROID_SERIAL if set
#   SOAK_OUTPUT_DIR            Result directory (default: soak-results/<timestamp>)
#   KAIRO_APK                  Release APK to verify (default: newest
#                              third_party/lawnchair/build/outputs/apk/**/release/*.apk,
#                              else the installed base.apk is pulled from the device)
#   KAIRO_EXPECTED_CERT_SHA256 Expected signer cert SHA-256 (default: the public
#                              community keystore fingerprint from
#                              apps/kairo-android/signing/README.md; override for
#                              private release keystores)
#   KAIRO_TARGET_SOC           SoC match for SOAK_REQUIRE_TARGET_DEVICE=1
#                              (default: 662|sm6115|bengal)
#   SOAK_REQUIRE_TARGET_DEVICE 1 = fail on a device that is not SD 662 / ~4 GB
#   SOAK_ALLOW_UNVERIFIED_APK  1 = warn instead of failing when apksigner/keytool
#                              and the APK are unavailable (signing unverified)
#   SOAK_SKIP_SIGNING_CHECK    1 = record but do not enforce the cert fingerprint
#   SOAK_RESET_GFXINFO         1 = run `dumpsys gfxinfo <pkg> reset` before the soak
#   PSS_P95_LIMIT_MB           PASS/FAIL p95 PSS ceiling (default: 250)
#   SEVERE_THERMAL_STATUS      Lowest thermal status treated as failure
#                              (0 NONE, 1 LIGHT, 2 MODERATE, 3 SEVERE, 4 CRITICAL,
#                              5 EMERGENCY, 6 SHUTDOWN; default: 3)
#
# Exit codes:
#   0  soak passed
#   1  soak failed (p95 PSS, crash/ANR, severe thermal, or process death)
#   2  harness/setup/artifact verification failure
#
# This is a physical-hardware harness. It is intentionally NOT run in headless
# CI: CI builds and signs the APK; the soak evidence comes from running this
# script on a real SD 662 device.

set -euo pipefail

SCRIPT_DIR=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
REPO_ROOT=$(CDPATH= cd -- "${SCRIPT_DIR}/.." && pwd)

KAIRO_PACKAGE=${KAIRO_PACKAGE:-dev.kairo.os}
SOAK_MINUTES=${SOAK_MINUTES:-30}
SAMPLE_INTERVAL_SEC=${SAMPLE_INTERVAL_SEC:-60}
PSS_P95_LIMIT_MB=${PSS_P95_LIMIT_MB:-250}
SEVERE_THERMAL_STATUS=${SEVERE_THERMAL_STATUS:-3}
SOAK_SERIAL=${SOAK_SERIAL:-${ANDROID_SERIAL:-}}
SOAK_OUTPUT_DIR=${SOAK_OUTPUT_DIR:-}
KAIRO_APK=${KAIRO_APK:-}
KAIRO_TARGET_SOC=${KAIRO_TARGET_SOC:-662|sm6115|bengal}
KAIRO_EXPECTED_CERT_SHA256=${KAIRO_EXPECTED_CERT_SHA256:-97:65:0C:0D:68:AD:1D:C3:87:85:0A:B3:1D:DD:C0:D6:17:1F:4C:8A:33:F8:CE:F5:0A:E5:F9:12:0C:E8:A6:5D}
SOAK_REQUIRE_TARGET_DEVICE=${SOAK_REQUIRE_TARGET_DEVICE:-0}
SOAK_ALLOW_UNVERIFIED_APK=${SOAK_ALLOW_UNVERIFIED_APK:-0}
SOAK_SKIP_SIGNING_CHECK=${SOAK_SKIP_SIGNING_CHECK:-0}
SOAK_RESET_GFXINFO=${SOAK_RESET_GFXINFO:-1}

usage() {
    awk 'NR > 1 && /^#/ { sub(/^# ?/, ""); print; next } NR > 1 { exit }' "$0"
}

case "${1:-}" in
    -h|--help)
        usage
        exit 0
        ;;
    "")
        ;;
    *)
        echo "unknown argument: $1 (use --help)" >&2
        exit 2
        ;;
esac

die() {
    echo "android-soak: ERROR: $*" >&2
    exit 2
}

log() {
    printf '[%s] %s\n' "$(date '+%Y-%m-%d %H:%M:%S')" "$*"
}

require_uint() {
    name=$1
    value=$2
    case "${value}" in
        ''|*[!0-9]*)
            die "${name} must be a non-negative integer (got: ${value})"
            ;;
    esac
}

require_uint SOAK_MINUTES "${SOAK_MINUTES}"
require_uint SAMPLE_INTERVAL_SEC "${SAMPLE_INTERVAL_SEC}"
require_uint SEVERE_THERMAL_STATUS "${SEVERE_THERMAL_STATUS}"
[ "${SOAK_MINUTES}" -gt 0 ] || die "SOAK_MINUTES must be greater than 0"
[ "${SAMPLE_INTERVAL_SEC}" -gt 0 ] || die "SAMPLE_INTERVAL_SEC must be greater than 0"

if [ -z "${SOAK_OUTPUT_DIR}" ]; then
    SOAK_OUTPUT_DIR="${REPO_ROOT}/soak-results/$(date '+%Y%m%d-%H%M%S')"
fi

mkdir -p "${SOAK_OUTPUT_DIR}"
CSV_FILE="${SOAK_OUTPUT_DIR}/samples.csv"
EVENTS_FILE="${SOAK_OUTPUT_DIR}/events.log"
SUMMARY_FILE="${SOAK_OUTPUT_DIR}/summary.txt"
VERIFY_FILE="${SOAK_OUTPUT_DIR}/artifact-verification.txt"
ENV_FILE="${SOAK_OUTPUT_DIR}/environment.txt"

: > "${EVENTS_FILE}"
: > "${VERIFY_FILE}"
: > "${ENV_FILE}"

FAIL_REASONS=""
SOAK_START=0
SAMPLE_COUNT=0
MISSING_PSS_SAMPLES=0
APP_DIED=0
LOGCAT_PID=""
LAST_CODEC_NAMES=""
LAST_CODEC_AVAILABLE="NA"

fail_soak() {
    reason=$1
    case "|${FAIL_REASONS}|" in
        *"|${reason}|"*) return 0 ;;
    esac
    FAIL_REASONS="${FAIL_REASONS}${FAIL_REASONS:+|}${reason}"
}

cleanup() {
    if [ -n "${LOGCAT_PID}" ] && kill -0 "${LOGCAT_PID}" 2>/dev/null; then
        kill "${LOGCAT_PID}" 2>/dev/null || true
        wait "${LOGCAT_PID}" 2>/dev/null || true
    fi
}

trap cleanup EXIT
trap 'exit 130' INT TERM

adb_cmd() {
    if [ -n "${SOAK_SERIAL}" ]; then
        adb -s "${SOAK_SERIAL}" "$@"
    else
        adb "$@"
    fi
}

device_prop() {
    adb_cmd shell getprop "$1" 2>/dev/null | tr -d '\r' | head -n 1 || true
}

csv_safe() {
    printf '%s' "${1:-}" | tr -d '\r\n' | sed 's/,/;/g'
}

thermal_label() {
    case "$1" in
        0) echo "NONE" ;;
        1) echo "LIGHT" ;;
        2) echo "MODERATE" ;;
        3) echo "SEVERE" ;;
        4) echo "CRITICAL" ;;
        5) echo "EMERGENCY" ;;
        6) echo "SHUTDOWN" ;;
        *) echo "UNKNOWN" ;;
    esac
}

find_build_tool() {
    tool=$1
    if command -v "${tool}" >/dev/null 2>&1; then
        command -v "${tool}"
        return 0
    fi
    sdk_root=${ANDROID_HOME:-${ANDROID_SDK_ROOT:-}}
    if [ -n "${sdk_root}" ] && [ -d "${sdk_root}/build-tools" ]; then
        found=$(find "${sdk_root}/build-tools" -type f -name "${tool}" 2>/dev/null | sort | tail -n 1 || true)
        if [ -n "${found}" ]; then
            printf '%s\n' "${found}"
            return 0
        fi
    fi
    return 1
}

normalize_cert() {
    printf '%s' "$1" | tr -d ':' | tr -d '[:space:]' | tr 'a-f' 'A-F'
}

find_apk() {
    if [ -n "${KAIRO_APK}" ]; then
        [ -f "${KAIRO_APK}" ] || return 1
        printf '%s\n' "${KAIRO_APK}"
        return 0
    fi
    apk_root="${REPO_ROOT}/third_party/lawnchair/build/outputs/apk"
    [ -d "${apk_root}" ] || return 1
    best=""
    while IFS= read -r candidate; do
        [ -n "${candidate}" ] || continue
        if [ -z "${best}" ] || [ "${candidate}" -nt "${best}" ]; then
            best="${candidate}"
        fi
    done <<EOF
$(find "${apk_root}" -type f -name '*.apk' -path '*/release/*' 2>/dev/null || true)
EOF
    [ -n "${best}" ] || return 1
    printf '%s\n' "${best}"
}

# ---------------------------------------------------------------- preflight --

log "Kairo OS soak: pkg=${KAIRO_PACKAGE} duration=${SOAK_MINUTES}m interval=${SAMPLE_INTERVAL_SEC}s"
log "Results directory: ${SOAK_OUTPUT_DIR}"

command -v adb >/dev/null 2>&1 || die "adb not found on PATH (install Android platform-tools)"
command -v awk >/dev/null 2>&1 || die "awk not found"
command -v grep >/dev/null 2>&1 || die "grep not found"

adb_start=$(adb_cmd start-server 2>&1 || true)
log "adb start-server: $(printf '%s' "${adb_start}" | tr '\n' ' ')"

device_state=$(adb_cmd get-state 2>/dev/null | tr -d '\r' || true)
if [ "${device_state}" != "device" ]; then
    adb_cmd devices -l >&2 || true
    die "no usable Android device (adb get-state='${device_state}'). Authorize USB debugging first."
fi

serial=$(adb_cmd get-serialno 2>/dev/null | tr -d '\r' || true)
model=$(device_prop ro.product.model)
manufacturer=$(device_prop ro.product.manufacturer)
device_name=$(device_prop ro.product.device)
soc_model=$(device_prop ro.soc.model)
board_platform=$(device_prop ro.board.platform)
hardware=$(device_prop ro.hardware)
android_release=$(device_prop ro.build.version.release)
android_sdk=$(device_prop ro.build.version.sdk)
build_id=$(device_prop ro.build.display.id)
security_patch=$(device_prop ro.build.version.security_patch)
mem_total_kb=$(adb_cmd shell 'grep MemTotal /proc/meminfo' 2>/dev/null | tr -d '\r' | awk '{print $2}' || true)
[ -n "${mem_total_kb}" ] || mem_total_kb=0
mem_total_gib=$(awk -v kb="${mem_total_kb}" 'BEGIN { if (kb > 0) printf "%.2f", kb / 1048576; else print "0" }')

battery_level_start=$(adb_cmd shell dumpsys battery 2>/dev/null | tr -d '\r' \
    | sed -n 's/^[[:space:]]*level: *\([0-9][0-9]*\).*/\1/p' | head -n 1 || true)
[ -n "${battery_level_start}" ] || battery_level_start="NA"

{
    echo "serial=${serial}"
    echo "package=${KAIRO_PACKAGE}"
    echo "manufacturer=${manufacturer}"
    echo "model=${model}"
    echo "device=${device_name}"
    echo "soc_model=${soc_model}"
    echo "board_platform=${board_platform}"
    echo "hardware=${hardware}"
    echo "android_release=${android_release}"
    echo "android_sdk=${android_sdk}"
    echo "build_id=${build_id}"
    echo "security_patch=${security_patch}"
    echo "mem_total_kb=${mem_total_kb}"
    echo "mem_total_gib=${mem_total_gib}"
    echo "battery_level_start=${battery_level_start}"
    echo "soak_minutes=${SOAK_MINUTES}"
    echo "sample_interval_sec=${SAMPLE_INTERVAL_SEC}"
    echo "pss_p95_limit_mb=${PSS_P95_LIMIT_MB}"
    echo "severe_thermal_status=${SEVERE_THERMAL_STATUS}"
    echo "started_at=$(date '+%Y-%m-%dT%H:%M:%S%z')"
} >> "${ENV_FILE}"

log "Device: ${manufacturer} ${model} (${device_name}), SoC: ${soc_model:-${board_platform:-unknown}}, RAM: ${mem_total_gib} GiB, Android ${android_release} (SDK ${android_sdk})"

is_sd662=0
combined_soc="${soc_model} ${board_platform} ${hardware}"
if printf '%s' "${combined_soc}" | grep -Eiq "${KAIRO_TARGET_SOC}"; then
    is_sd662=1
fi
ram_is_4gb=0
if [ "${mem_total_kb}" -ge 3500000 ] && [ "${mem_total_kb}" -le 4400000 ]; then
    ram_is_4gb=1
fi

if [ "${is_sd662}" -eq 0 ] || [ "${ram_is_4gb}" -eq 0 ]; then
    log "WARNING: device does not look like the SD 662 / 4 GB target (soc_match=${is_sd662}, ram_4gb=${ram_is_4gb})"
    if [ "${SOAK_REQUIRE_TARGET_DEVICE}" = "1" ]; then
        die "SOAK_REQUIRE_TARGET_DEVICE=1 but device is not SD 662 / ~4 GB RAM"
    fi
fi

# ------------------------------------------------------- artifact verification --

expected_cert_norm=$(normalize_cert "${KAIRO_EXPECTED_CERT_SHA256}")
apk_path=""
if apk_path=$(find_apk); then
    log "Verifying APK: ${apk_path}"
else
    apk_path=""
fi

if [ -z "${apk_path}" ]; then
    log "No local release APK found; pulling the installed base APK from the device"
    installed_path=$(adb_cmd shell pm path "${KAIRO_PACKAGE}" 2>/dev/null | tr -d '\r' | sed -n 's/^package://p' | head -n 1 || true)
    if [ -n "${installed_path}" ]; then
        pulled_apk="${SOAK_OUTPUT_DIR}/installed-base.apk"
        if adb_cmd pull "${installed_path}" "${pulled_apk}" >/dev/null 2>&1; then
            apk_path="${pulled_apk}"
        fi
        if [ -z "${apk_path}" ]; then
            log "WARNING: could not pull installed APK from ${installed_path}"
        fi
    fi
fi

aapt_tool=""
if aapt_tool=$(find_build_tool aapt2); then
    :
elif aapt_tool=$(find_build_tool aapt); then
    :
else
    aapt_tool=""
fi

apk_package=""
apk_version_code=""
apk_version_name=""
apk_cert_sha256=""
apk_verify_status="unverified"

if [ -n "${apk_path}" ]; then
    if [ -n "${aapt_tool}" ]; then
        badging=$("${aapt_tool}" dump badging "${apk_path}" 2>/dev/null || true)
        apk_package=$(printf '%s\n' "${badging}" | sed -n "s/^package: name='\([^']*\)'.*/\1/p" | head -n 1 || true)
        apk_version_code=$(printf '%s\n' "${badging}" | sed -n "s/^package:.* versionCode='\([0-9][0-9]*\)'.*/\1/p" | head -n 1 || true)
        apk_version_name=$(printf '%s\n' "${badging}" | sed -n "s/^package:.* versionName='\([^']*\)'.*/\1/p" | head -n 1 || true)
    else
        log "WARNING: neither aapt2 nor aapt found; APK package/version not read from the artifact"
    fi

    apksigner_tool=""
    if apksigner_tool=$(find_build_tool apksigner); then
        apk_cert_sha256=$("${apksigner_tool}" verify --print-certs "${apk_path}" 2>/dev/null \
            | sed -n 's/^Signer #1 certificate SHA-256 digest: //p' | head -n 1 || true)
        apk_verify_status="apksigner"
    elif command -v keytool >/dev/null 2>&1; then
        apk_cert_sha256=$(keytool -printcert -jarfile "${apk_path}" 2>/dev/null \
            | sed -n 's/^[[:space:]]*SHA256: //p' | head -n 1 || true)
        apk_verify_status="keytool"
    else
        log "WARNING: neither apksigner nor keytool found; signing fingerprint not verified"
    fi
fi

pkg_dump=$(adb_cmd shell dumpsys package "${KAIRO_PACKAGE}" 2>/dev/null | tr -d '\r' || true)
installed_version_code=$(printf '%s\n' "${pkg_dump}" | sed -n 's/^[[:space:]]*versionCode=\([0-9][0-9]*\).*/\1/p' | head -n 1 || true)
installed_version_name=$(printf '%s\n' "${pkg_dump}" | sed -n 's/^[[:space:]]*versionName=\(.*\)/\1/p' | head -n 1 || true)

{
    echo "apk_path=${apk_path:-unavailable}"
    echo "aapt_tool=${aapt_tool:-unavailable}"
    echo "apk_package=${apk_package:-unknown}"
    echo "apk_version_code=${apk_version_code:-unknown}"
    echo "apk_version_name=${apk_version_name:-unknown}"
    echo "apk_cert_sha256=${apk_cert_sha256:-unavailable}"
    echo "apk_verify_status=${apk_verify_status}"
    echo "expected_cert_sha256=${KAIRO_EXPECTED_CERT_SHA256}"
    echo "installed_version_code=${installed_version_code:-unknown}"
    echo "installed_version_name=${installed_version_name:-unknown}"
} >> "${VERIFY_FILE}"

if [ -n "${apk_package}" ] && [ "${apk_package}" != "${KAIRO_PACKAGE}" ]; then
    die "APK package '${apk_package}' does not match KAIRO_PACKAGE='${KAIRO_PACKAGE}'"
fi

if [ -n "${apk_version_code}" ] && [ -n "${installed_version_code}" ] && [ "${apk_version_code}" != "${installed_version_code}" ]; then
    die "installed versionCode=${installed_version_code} differs from APK versionCode=${apk_version_code}; reinstall the verified APK"
fi

if [ -n "${apk_cert_sha256}" ]; then
    actual_cert_norm=$(normalize_cert "${apk_cert_sha256}")
    if [ "${SOAK_SKIP_SIGNING_CHECK}" = "1" ]; then
        log "Signing check skipped by SOAK_SKIP_SIGNING_CHECK=1; signer SHA-256: ${apk_cert_sha256}"
    elif [ "${actual_cert_norm}" != "${expected_cert_norm}" ]; then
        die "signer certificate mismatch: got ${apk_cert_sha256}, expected ${KAIRO_EXPECTED_CERT_SHA256}"
    else
        log "Signing verified: $(printf '%s' "${apk_cert_sha256}" | head -c 23)... (${apk_verify_status})"
    fi
else
    if [ "${SOAK_SKIP_SIGNING_CHECK}" = "1" ]; then
        log "Signing check skipped by SOAK_SKIP_SIGNING_CHECK=1 (no signer fingerprint available)"
    elif [ "${SOAK_ALLOW_UNVERIFIED_APK}" = "1" ]; then
        log "WARNING: APK signing fingerprint unverified (SOAK_ALLOW_UNVERIFIED_APK=1)"
    else
        die "APK signing fingerprint could not be verified (set SOAK_ALLOW_UNVERIFIED_APK=1 to override)"
    fi
fi

if [ -n "${apk_version_name}" ]; then
    log "APK version: ${apk_version_name} (${apk_version_code:-unknown}); installed: ${installed_version_name:-unknown} (${installed_version_code:-unknown})"
fi

# ------------------------------------------------------------------ launch --

if [ "${SOAK_RESET_GFXINFO}" = "1" ]; then
    adb_cmd shell dumpsys gfxinfo "${KAIRO_PACKAGE}" reset >/dev/null 2>&1 || true
    log "Reset gfxinfo frame stats"
fi

adb_cmd logcat -c >/dev/null 2>&1 || true

# Capture only the tags that matter: crashes/ANRs (main/system/crash/events) and MediaCodec selection.
adb_cmd logcat -b main,system,crash,events -v threadtime -s AndroidRuntime:E ActivityManager:W am_crash:I am_anr:I MediaCodec:V CCodec:V Codec2Client:V libc:F \
    >> "${EVENTS_FILE}" 2>/dev/null &
LOGCAT_PID=$!
sleep 1
if ! kill -0 "${LOGCAT_PID}" 2>/dev/null; then
    log "WARNING: logcat listener exited immediately; crash/ANR detection may be incomplete"
fi
log "Logcat listener started (pid ${LOGCAT_PID})"

launch_component=$(adb_cmd shell cmd package resolve-activity --brief "${KAIRO_PACKAGE}" 2>/dev/null \
    | tr -d '\r' | tail -n 1 || true)
if [ -n "${launch_component}" ] && [ "${launch_component}" != "No activity found" ]; then
    log "Launching ${launch_component}"
    adb_cmd shell am start -W -n "${launch_component}" >/dev/null 2>&1 || true
else
    log "Resolving launcher activity failed; falling back to monkey"
    adb_cmd shell monkey -p "${KAIRO_PACKAGE}" -c android.intent.category.LAUNCHER 1 >/dev/null 2>&1 || true
fi

pid=""
for _ in 1 2 3 4 5 6 7 8 9 10; do
    pid=$(adb_cmd shell pidof "${KAIRO_PACKAGE}" 2>/dev/null | tr -d '\r' | awk '{print $1}' || true)
    [ -n "${pid}" ] && break
    sleep 2
done

if [ -z "${pid}" ]; then
    die "Kairo OS (${KAIRO_PACKAGE}) did not start; check that the release APK is installed"
fi

log "Kairo OS pid=${pid}"

CSV_HEADER="timestamp,elapsed_sec,pid,pss_mb,pss_kb,rss_kb,frames_total,janky_frames,janky_pct,p50_ms,p90_ms,p95_ms,p99_ms,thermal_status,thermal_label,thermal_zone_max_c,battery_level,battery_temp_c,h264_hw_decoders_available,h264_hw_decoders_available_names,h264_decoders_active,h264_decoders_active_names,fatal_exceptions,am_crash_events,anr_events,proc_alive"
printf '%s\n' "${CSV_HEADER}" > "${CSV_FILE}"

# ------------------------------------------------------------ sample helpers --

read_meminfo_kb() {
    awk '
        /TOTAL PSS:/ {
            line = $0
            if (match(line, /TOTAL PSS:[[:space:]]*[0-9,]+/)) {
                v = substr(line, RSTART, RLENGTH)
                gsub(/[^0-9]/, "", v)
                if (v != "") pss = v
            }
        }
        /TOTAL RSS:/ {
            line = $0
            if (match(line, /TOTAL RSS:[[:space:]]*[0-9,]+/)) {
                v = substr(line, RSTART, RLENGTH)
                gsub(/[^0-9]/, "", v)
                if (v != "") rss = v
            }
        }
        /^[[:space:]]*TOTAL:?[[:space:]]+[0-9]/ {
            if (pss == "") { v = $2; gsub(/[^0-9]/, "", v); pss = v }
            if (rss == "") { v = $6; gsub(/[^0-9]/, "", v); rss = v }
        }
        END {
            if (pss == "") pss = "NA"
            if (rss == "") rss = "NA"
            print pss, rss
        }
    '
}

count_fatal_for_pkg() {
    awk -v pkg="${KAIRO_PACKAGE}" '
        /FATAL EXCEPTION/ { pending = 3; next }
        pending > 0 {
            if (index($0, "Process: " pkg) > 0) { count++; pending = 0 }
            else { pending-- }
        }
        END { print count + 0 }
    ' "${EVENTS_FILE}" 2>/dev/null || echo 0
}

count_am_crash_for_pkg() {
    awk -v pkg="${KAIRO_PACKAGE}" '
        /am_crash/ && index($0, pkg) > 0 { count++ }
        END { print count + 0 }
    ' "${EVENTS_FILE}" 2>/dev/null || echo 0
}

count_anr_for_pkg() {
    awk -v pkg="${KAIRO_PACKAGE}" '
        (/ANR in / || /am_anr/ || /Application Not Responding/) && index($0, pkg) > 0 { count++ }
        END { print count + 0 }
    ' "${EVENTS_FILE}" 2>/dev/null || echo 0
}

decode_names_from_events() {
    grep -Eio '(c2|omx)\.[a-z0-9_.-]*avc[a-z0-9_.-]*' "${EVENTS_FILE}" 2>/dev/null \
        | tr 'A-Z' 'a-z' \
        | grep -Ev 'c2\.android|omx\.google|software' \
        | sort -u \
        | paste -sd ';' - 2>/dev/null || true
}

sample_once() {
    local elapsed="$1"
    local now pid pss_kb pss_mb rss_kb meminfo mem_stats
    local frames_total janky_frames janky_pct p50 p90 p95 p99
    local thermal_status thermal_zone_max battery_level battery_temp battery_temp_raw
    local codec_dump player_dump codec_names codec_available_count
    local active_codec_names active_codec_count
    local fatal_count am_crash_count anr_count proc_alive

    now=$(date '+%Y-%m-%dT%H:%M:%S%z')
    pid=$(adb_cmd shell pidof "${KAIRO_PACKAGE}" 2>/dev/null | tr -d '\r' | awk '{print $1}' || true)
    proc_alive=0
    [ -n "${pid}" ] && proc_alive=1

    meminfo=$(adb_cmd shell dumpsys meminfo "${KAIRO_PACKAGE}" 2>/dev/null | tr -d '\r' || true)
    mem_stats=$(printf '%s\n' "${meminfo}" | read_meminfo_kb)
    pss_kb=${mem_stats%% *}
    rss_kb=${mem_stats##* }
    if [ -n "${pss_kb}" ] && [ "${pss_kb}" != "NA" ]; then
        pss_mb=$(awk -v kb="${pss_kb}" 'BEGIN { printf "%.1f", kb / 1024 }')
    else
        pss_kb="NA"
        pss_mb="NA"
        MISSING_PSS_SAMPLES=$((MISSING_PSS_SAMPLES + 1))
    fi
    [ -n "${rss_kb}" ] || rss_kb="NA"

    local gfx
    gfx=$(adb_cmd shell dumpsys gfxinfo "${KAIRO_PACKAGE}" 2>/dev/null | tr -d '\r' || true)
    frames_total=$(printf '%s\n' "${gfx}" | sed -n 's/^Total frames rendered: *\([0-9][0-9]*\).*/\1/p' | head -n 1 || true)
    janky_frames=$(printf '%s\n' "${gfx}" | sed -n 's/^Janky frames: *\([0-9][0-9]*\).*/\1/p' | head -n 1 || true)
    janky_pct=$(printf '%s\n' "${gfx}" | sed -n 's/^Janky frames:.*(\([0-9.][0-9.]*\)%).*/\1/p' | head -n 1 || true)
    p50=$(printf '%s\n' "${gfx}" | sed -n 's/^50th percentile: *\([0-9][0-9]*\)ms.*/\1/p' | head -n 1 || true)
    p90=$(printf '%s\n' "${gfx}" | sed -n 's/^90th percentile: *\([0-9][0-9]*\)ms.*/\1/p' | head -n 1 || true)
    p95=$(printf '%s\n' "${gfx}" | sed -n 's/^95th percentile: *\([0-9][0-9]*\)ms.*/\1/p' | head -n 1 || true)
    p99=$(printf '%s\n' "${gfx}" | sed -n 's/^99th percentile: *\([0-9][0-9]*\)ms.*/\1/p' | head -n 1 || true)
    [ -n "${frames_total}" ] || frames_total="NA"
    [ -n "${janky_frames}" ] || janky_frames="NA"
    [ -n "${janky_pct}" ] || janky_pct="NA"
    [ -n "${p50}" ] || p50="NA"
    [ -n "${p90}" ] || p90="NA"
    [ -n "${p95}" ] || p95="NA"
    [ -n "${p99}" ] || p99="NA"

    local thermo
    thermo=$(adb_cmd shell dumpsys thermalservice 2>/dev/null | tr -d '\r' || true)
    thermal_status=$(printf '%s\n' "${thermo}" | sed -n 's/^[[:space:]]*Thermal Status: *\([0-9][0-9]*\).*/\1/p' | head -n 1 || true)
    thermal_zone_max=$(printf '%s\n' "${thermo}" | sed -n 's/.*mValue=\([0-9][0-9.]*\).*/\1/p' | sort -n | tail -n 1 || true)
    if [ -z "${thermal_zone_max}" ]; then
        thermal_zone_max=$(adb_cmd shell 'cat /sys/class/thermal/thermal_zone*/temp' 2>/dev/null | tr -d '\r' \
            | awk 'BEGIN { max = -1 } { if ($1 + 0 > max) max = $1 + 0 } END { if (max > 0) printf "%.1f", max / 1000 }' || true)
    fi
    [ -n "${thermal_status}" ] || thermal_status="NA"
    [ -n "${thermal_zone_max}" ] || thermal_zone_max="NA"

    local battery
    battery=$(adb_cmd shell dumpsys battery 2>/dev/null | tr -d '\r' || true)
    battery_level=$(printf '%s\n' "${battery}" | sed -n 's/^[[:space:]]*level: *\([0-9][0-9]*\).*/\1/p' | head -n 1 || true)
    battery_temp_raw=$(printf '%s\n' "${battery}" | sed -n 's/^[[:space:]]*temperature: *\([0-9-][0-9]*\).*/\1/p' | head -n 1 || true)
    if [ -n "${battery_temp_raw}" ]; then
        battery_temp=$(awk -v t="${battery_temp_raw}" 'BEGIN { printf "%.1f", t / 10 }')
    else
        battery_temp="NA"
    fi
    [ -n "${battery_level}" ] || battery_level="NA"

    codec_dump=$(adb_cmd shell dumpsys media.codec 2>/dev/null | tr -d '\r' || true)
    player_dump=$(adb_cmd shell dumpsys media.player 2>/dev/null | tr -d '\r' || true)
    codec_names=$(printf '%s\n%s\n' "${codec_dump}" "${player_dump}" \
        | grep -Eio '(c2|omx)\.[a-z0-9_.-]+' \
        | tr 'A-Z' 'a-z' \
        | grep 'avc' \
        | grep -E 'dec' \
        | grep -Ev 'c2\.android|omx\.google|software' \
        | sort -u \
        | paste -sd ';' - 2>/dev/null || true)
    if [ -n "${codec_names}" ]; then
        codec_available_count=$(printf '%s' "${codec_names}" | tr ';' '\n' | grep -c . || true)
    else
        codec_available_count="NA"
    fi

    active_codec_names=$(decode_names_from_events)
    if [ -n "${active_codec_names}" ]; then
        active_codec_count=$(printf '%s' "${active_codec_names}" | tr ';' '\n' | grep -c . || true)
    else
        active_codec_count=0
    fi
    LAST_CODEC_NAMES="${codec_names}"
    LAST_CODEC_AVAILABLE="${codec_available_count}"

    fatal_count=$(count_fatal_for_pkg)
    am_crash_count=$(count_am_crash_for_pkg)
    anr_count=$(count_anr_for_pkg)

    if [ "${proc_alive}" -eq 0 ] && [ "${APP_DIED}" -eq 0 ]; then
        APP_DIED=1
        fail_soak "Kairo OS process died during the soak (pid disappeared)"
        log "Kairo OS process is gone at ${elapsed}s"
    fi

    if [ "${thermal_status}" != "NA" ] && [ "${thermal_status}" -ge "${SEVERE_THERMAL_STATUS}" ]; then
        fail_soak "thermal status ${thermal_status} ($(thermal_label "${thermal_status}")) reached the severe threshold"
    fi

    if [ "${fatal_count}" -gt 0 ] || [ "${am_crash_count}" -gt 0 ] || [ "${anr_count}" -gt 0 ]; then
        fail_soak "crash/ANR observed (fatal=${fatal_count}, am_crash=${am_crash_count}, anr=${anr_count})"
    fi

    printf '%s,%s,%s,%s,%s,%s,%s,%s,%s,%s,%s,%s,%s,%s,%s,%s,%s,%s,%s,%s,%s,%s,%s,%s,%s,%s\n' \
        "${now}" "${elapsed}" "${pid:-0}" "${pss_mb}" "${pss_kb}" "${rss_kb}" \
        "${frames_total}" "${janky_frames}" "${janky_pct}" "${p50}" "${p90}" "${p95}" "${p99}" \
        "${thermal_status}" "$(thermal_label "${thermal_status}")" "${thermal_zone_max}" \
        "${battery_level}" "${battery_temp}" \
        "${codec_available_count}" "$(csv_safe "${codec_names}")" \
        "${active_codec_count}" "$(csv_safe "${active_codec_names}")" \
        "${fatal_count}" "${am_crash_count}" "${anr_count}" "${proc_alive}" >> "${CSV_FILE}"

    SAMPLE_COUNT=$((SAMPLE_COUNT + 1))

    log "${elapsed}s pid=${pid:-gone} pss=${pss_mb}MB rss=${rss_kb}KB thermal=${thermal_status} ($(thermal_label "${thermal_status}") ${thermal_zone_max}C) battery=${battery_level}%/${battery_temp}C frames=${frames_total} jank=${janky_pct}% fatal=${fatal_count} am_crash=${am_crash_count} anr=${anr_count} codecs=${codec_available_count}"
}

# ------------------------------------------------------------------- soak ----

SOAK_START=$(date +%s)
SOAK_END=$((SOAK_START + SOAK_MINUTES * 60))

log "Sampling started; expected end $(date -d "@${SOAK_END}" '+%Y-%m-%d %H:%M:%S' 2>/dev/null || echo "in ${SOAK_MINUTES} minutes")"

while :; do
    now_epoch=$(date +%s)
    elapsed=$((now_epoch - SOAK_START))
    [ "${elapsed}" -lt 0 ] && elapsed=0

    sample_once "${elapsed}"

    if [ "${APP_DIED}" -eq 1 ]; then
        break
    fi
    if [ "${now_epoch}" -ge "${SOAK_END}" ]; then
        break
    fi

    remaining=$((SOAK_END - now_epoch))
    sleep_for="${SAMPLE_INTERVAL_SEC}"
    if [ "${remaining}" -lt "${sleep_for}" ]; then
        sleep_for="${remaining}"
    fi
    [ "${sleep_for}" -gt 0 ] && sleep "${sleep_for}"
done

cleanup
LOGCAT_PID=""

# Collect final event counters after the listener is stopped.
final_active_codecs=$(decode_names_from_events)
final_pid=$(adb_cmd shell pidof "${KAIRO_PACKAGE}" 2>/dev/null | tr -d '\r' | awk '{print $1}' || true)

# ---------------------------------------------------------------- summary ----

pss_stats=$(awk -F, 'NR > 1 && $4 != "NA" && $4 != "" { print $4 }' "${CSV_FILE}" | sort -n \
    | awk '
        { v[NR] = $1; sum += $1; if (NR == 1 || $1 < min) min = $1; if ($1 > max) max = $1 }
        END {
            n = NR
            if (n == 0) { print "NA NA NA NA"; exit }
            idx = int((n * 95 + 99) / 100)
            if (idx < 1) idx = 1
            if (idx > n) idx = n
            printf "%.1f %.1f %.1f %.1f\n", min, sum / n, v[idx], max
        }')
read -r pss_min pss_avg pss_p95 pss_max <<EOF
${pss_stats}
EOF

max_thermal=$(awk -F, 'NR > 1 && $14 ~ /^[0-9]+$/ { if ($14 + 0 > max) max = $14 + 0 } END { if (max == "") print "NA"; else print max }' "${CSV_FILE}")
max_zone_temp=$(awk -F, 'NR > 1 && $16 != "NA" && $16 != "" { if ($16 + 0 > max) max = $16 + 0 } END { if (max == "") print "NA"; else printf "%.1f", max }' "${CSV_FILE}")
total_fatal=$(awk -F, 'NR > 1 { if ($23 + 0 > max) max = $23 + 0 } END { if (max == "") print 0; else print max }' "${CSV_FILE}")
total_am_crash=$(awk -F, 'NR > 1 { if ($24 + 0 > max) max = $24 + 0 } END { if (max == "") print 0; else print max }' "${CSV_FILE}")
total_anr=$(awk -F, 'NR > 1 { if ($25 + 0 > max) max = $25 + 0 } END { if (max == "") print 0; else print max }' "${CSV_FILE}")
alive_samples=$(awk -F, 'NR > 1 { if ($26 == 1) alive++ } END { print alive + 0 }' "${CSV_FILE}")

if [ -n "${pss_p95}" ] && [ "${pss_p95}" != "NA" ]; then
    if awk -v p95="${pss_p95}" -v limit="${PSS_P95_LIMIT_MB}" 'BEGIN { exit !(p95 > limit) }'; then
        fail_soak "p95 PSS ${pss_p95} MB exceeds ${PSS_P95_LIMIT_MB} MB"
    fi
else
    fail_soak "no valid PSS samples were collected"
fi

if [ "${final_pid}" = "" ] && [ "${APP_DIED}" -eq 0 ]; then
    APP_DIED=1
    fail_soak "Kairo OS was not running when the soak ended"
fi

if [ "${MISSING_PSS_SAMPLES}" -gt 0 ]; then
    log "WARNING: ${MISSING_PSS_SAMPLES} sample(s) had no parseable PSS value"
fi

if [ -n "${FAIL_REASONS}" ]; then
    RESULT="FAIL"
    EXIT_CODE=1
    FAIL_SUMMARY=$(printf '%s' "${FAIL_REASONS}" | sed 's/|/; /g')
else
    RESULT="PASS"
    EXIT_CODE=0
    FAIL_SUMMARY="none"
fi

{
    echo "Kairo OS Android hardware soak summary"
    echo "======================================"
    echo "result=${RESULT}"
    echo "package=${KAIRO_PACKAGE}"
    echo "serial=${serial}"
    echo "device=${manufacturer} ${model} (${device_name})"
    echo "soc=${soc_model:-${board_platform:-unknown}}"
    echo "ram_gib=${mem_total_gib}"
    echo "android=${android_release} (SDK ${android_sdk})"
    echo "apk=${apk_path:-unavailable}"
    echo "apk_version_name=${apk_version_name:-unknown}"
    echo "apk_version_code=${apk_version_code:-unknown}"
    echo "apk_cert_sha256=${apk_cert_sha256:-unavailable}"
    echo "installed_version_name=${installed_version_name:-unknown}"
    echo "installed_version_code=${installed_version_code:-unknown}"
    echo "planned_duration_min=${SOAK_MINUTES}"
    echo "sample_interval_sec=${SAMPLE_INTERVAL_SEC}"
    echo "samples=${SAMPLE_COUNT}"
    echo "alive_samples=${alive_samples}"
    echo "missing_pss_samples=${MISSING_PSS_SAMPLES}"
    echo "pss_min_mb=${pss_min:-NA}"
    echo "pss_avg_mb=${pss_avg:-NA}"
    echo "pss_p95_mb=${pss_p95:-NA}"
    echo "pss_max_mb=${pss_max:-NA}"
    echo "pss_p95_limit_mb=${PSS_P95_LIMIT_MB}"
    echo "max_thermal_status=${max_thermal}"
    echo "max_thermal_zone_c=${max_zone_temp}"
    echo "fatal_exceptions=${total_fatal}"
    echo "am_crash_events=${total_am_crash}"
    echo "anr_events=${total_anr}"
    echo "h264_hw_decoder_names=${LAST_CODEC_NAMES:-unavailable}"
    echo "h264_hw_decoder_count_available=${LAST_CODEC_AVAILABLE:-NA}"
    echo "h264_hw_decoders_active=${final_active_codecs:-none}"
    echo "process_alive_at_end=$([ "${APP_DIED}" -eq 0 ] && echo 1 || echo 0)"
    echo "failures=${FAIL_SUMMARY}"
    echo "finished_at=$(date '+%Y-%m-%dT%H:%M:%S%z')"
    echo "samples_csv=${CSV_FILE}"
    echo "events_log=${EVENTS_FILE}"
    echo "artifact_verification=${VERIFY_FILE}"
} > "${SUMMARY_FILE}"

log "Result: ${RESULT}"
log "Summary: ${SUMMARY_FILE}"
log "Samples: ${CSV_FILE} (${SAMPLE_COUNT} rows)"
if [ -n "${FAIL_REASONS}" ]; then
    log "Failures: ${FAIL_SUMMARY}"
fi

exit "${EXIT_CODE}"
