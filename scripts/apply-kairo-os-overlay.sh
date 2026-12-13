#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
LAWNCHAIR_DIR="${ROOT_DIR}/third_party/lawnchair"
PATCH_FILE="${ROOT_DIR}/apps/kairo-android/patches/lawnchair-kairo-os.patch"
LAWNCHAIR_COMMIT="781622d87d5b594a5e383b6a05e457a3b5ccc1c3"

if [ ! -d "${LAWNCHAIR_DIR}/.git" ]; then
    echo "third_party/lawnchair is not initialized. Run ./scripts/fetch-lawnchair.sh first." >&2
    exit 1
fi

if [ ! -f "${PATCH_FILE}" ]; then
    echo "Missing patch file: ${PATCH_FILE}" >&2
    exit 1
fi

CURRENT_HEAD="$(git -C "${LAWNCHAIR_DIR}" rev-parse HEAD)"
if [ "${CURRENT_HEAD}" != "${LAWNCHAIR_COMMIT}" ]; then
    echo "Unexpected Lawnchair HEAD ${CURRENT_HEAD} (expected ${LAWNCHAIR_COMMIT}). Re-run ./scripts/fetch-lawnchair.sh." >&2
    exit 1
fi

echo "Resetting Lawnchair working tree to ${LAWNCHAIR_COMMIT}..."
git -C "${LAWNCHAIR_DIR}" reset --hard "${LAWNCHAIR_COMMIT}" >/dev/null
git -C "${LAWNCHAIR_DIR}" clean -fd -e platform_frameworks_libs_systemui >/dev/null

echo "Applying Kairo OS overlay patch..."
git -C "${LAWNCHAIR_DIR}" apply --whitespace=nowarn "${PATCH_FILE}"
git -C "${LAWNCHAIR_DIR}" diff --stat
echo "Applied Kairo OS overlay cleanly."
