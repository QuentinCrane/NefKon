#!/bin/bash
# Finder entry point for the local build and its isolated SDK/AI settings.
set -euo pipefail
cd "$(dirname "$0")/../.."
# Prefer the isolated latest package when available, without replacing a running test app.
if [[ -z "${NEFKON_MACOS_ARTIFACTS:-}" && -x "$PWD/artifacts/macos/local/r39-aligned/NefKon.app/Contents/MacOS/NefKon" ]]; then
    export NEFKON_MACOS_ARTIFACTS="$PWD/artifacts/macos/local/r39-aligned"
fi
exec bash scripts/macos/run-r38-test.sh "$@"
