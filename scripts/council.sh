#!/usr/bin/env sh
# Convene the Kairo council. Usage: scripts/council.sh [rev]
#   no args  judge the working tree
#   <rev>    judge that commit (used by the pre-push and CI gates)
set -e
ROOT=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
exec python3 "$ROOT/scripts/council/convene.py" "$@"
