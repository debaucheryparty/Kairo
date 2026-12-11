#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
LAWNCHAIR_DIR="${ROOT_DIR}/third_party/lawnchair"

LAWNCHAIR_REPO="https://github.com/LawnchairLauncher/lawnchair.git"
LAWNCHAIR_COMMIT="781622d87d5b594a5e383b6a05e457a3b5ccc1c3"

SYSTEMUI_REPO="https://github.com/LawnchairLauncher/platform_frameworks_libs_systemui.git"
SYSTEMUI_COMMIT="233c33f3934cb364d997f42d989785d51d09530a"

mkdir -p "${ROOT_DIR}/third_party"

LAWNCHAIR_FRESH=0
if [ ! -d "${LAWNCHAIR_DIR}/.git" ]; then
    echo "Cloning Lawnchair 16-dev (${LAWNCHAIR_COMMIT}) via sparse checkout..."
    git clone \
        --depth 1 \
        --filter=blob:none \
        --sparse \
        --no-checkout \
        "${LAWNCHAIR_REPO}" \
        "${LAWNCHAIR_DIR}"
    LAWNCHAIR_FRESH=1
fi

git -C "${LAWNCHAIR_DIR}" sparse-checkout set --no-cone \
    '/*' \
    '!/prebuilts/' \
    '/prebuilts/libs/README.md' \
    '/prebuilts/libs/framework-10.jar' \
    '/prebuilts/libs/framework-11.jar' \
    '/prebuilts/libs/framework-12.jar' \
    '/prebuilts/libs/framework-13.jar' \
    '/prebuilts/libs/framework-14.jar' \
    '/prebuilts/libs/framework-15.jar' \
    '/prebuilts/libs/framework-16.jar' \
    '/prebuilts/libs/SystemUI-core-16.jar' \
    '/prebuilts/libs/SystemUI-statsd-16.jar' \
    '/prebuilts/libs/WindowManager-Shell-16.jar' \
    '!/fastlane/' \
    '!/docs/'

if [ "${LAWNCHAIR_FRESH}" = "1" ] \
    || [ "$(git -C "${LAWNCHAIR_DIR}" rev-parse HEAD 2>/dev/null || true)" != "${LAWNCHAIR_COMMIT}" ] \
    || [ ! -f "${LAWNCHAIR_DIR}/gradlew" ] \
    || [ ! -f "${LAWNCHAIR_DIR}/prebuilts/libs/framework-10.jar" ] \
    || [ ! -f "${LAWNCHAIR_DIR}/prebuilts/libs/framework-16.jar" ]; then
    git -C "${LAWNCHAIR_DIR}" fetch --depth 1 --filter=blob:none origin "${LAWNCHAIR_COMMIT}"
    git -C "${LAWNCHAIR_DIR}" checkout --force "${LAWNCHAIR_COMMIT}"
fi

SYSTEMUI_DIR="${LAWNCHAIR_DIR}/platform_frameworks_libs_systemui"
SYSTEMUI_FRESH=0
if [ ! -d "${SYSTEMUI_DIR}/.git" ] && [ ! -f "${SYSTEMUI_DIR}/.git" ]; then
    echo "Cloning platform_frameworks_libs_systemui (${SYSTEMUI_COMMIT})..."
    git clone \
        --depth 1 \
        --filter=blob:none \
        --no-checkout \
        "${SYSTEMUI_REPO}" \
        "${SYSTEMUI_DIR}"
    SYSTEMUI_FRESH=1
fi

if [ "${SYSTEMUI_FRESH}" = "1" ] \
    || [ "$(git -C "${SYSTEMUI_DIR}" rev-parse HEAD 2>/dev/null || true)" != "${SYSTEMUI_COMMIT}" ] \
    || [ ! -d "${SYSTEMUI_DIR}/viewcapturelib" ] \
    || [ ! -d "${SYSTEMUI_DIR}/iconloaderlib" ]; then
    git -C "${SYSTEMUI_DIR}" fetch --depth 1 --filter=blob:none origin "${SYSTEMUI_COMMIT}"
    git -C "${SYSTEMUI_DIR}" checkout --force "${SYSTEMUI_COMMIT}"
fi

test -f "${LAWNCHAIR_DIR}/gradlew"
test -f "${LAWNCHAIR_DIR}/prebuilts/libs/framework-10.jar"
test -f "${LAWNCHAIR_DIR}/prebuilts/libs/framework-16.jar"
test -d "${SYSTEMUI_DIR}/viewcapturelib"
test -d "${SYSTEMUI_DIR}/iconloaderlib"

echo "Verified upstream Lawnchair (${LAWNCHAIR_COMMIT}) and systemui libs (${SYSTEMUI_COMMIT})."
