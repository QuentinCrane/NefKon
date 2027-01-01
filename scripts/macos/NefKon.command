#!/bin/bash
# Finder entry point for the local build and its isolated SDK/AI settings.
set -euo pipefail
cd "$(dirname "$0")/../.."
# Prefer the isolated latest package when available, without replacing a running test app.
if [[ -z "${NEFKON_MACOS_ARTIFACTS:-}" ]]; then
    for edition in r46-mac-native-chrome r45-mac-native-memory r44-detail-continuity r43-lightroom-workflow r42-refined-ui r41-mac-pipeline r40-optimized r39-aligned; do
        if [[ -x "$PWD/artifacts/macos/local/$edition/NefKon.app/Contents/MacOS/NefKon" ]]; then
            export NEFKON_MACOS_ARTIFACTS="$PWD/artifacts/macos/local/$edition"
            break
        fi
    done
fi
exec bash scripts/macos/run-r38-test.sh "$@"
