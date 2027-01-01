#!/bin/bash
# Finder entry point. Prefer explicitly validated local releases and let their
# own launchers select the matching isolated settings and model configuration.
set -euo pipefail
cd "$(dirname "$0")/../.."
if [[ -z "${NEFKON_MACOS_ARTIFACTS:-}" ]]; then
    for edition in r50-mac-settings-window r49-cross-platform-integration r49-sdk-native r48-cross-platform-integration; do
        candidate="$PWD/artifacts/macos/local/$edition"
        if [[ -x "$candidate/NefKon.app/Contents/MacOS/NefKon" && -x "$candidate/Launch-Integrated.command" ]]; then
            export NEFKON_MACOS_ARTIFACTS="$candidate"
            break
        fi
    done
fi
artifacts="${NEFKON_MACOS_ARTIFACTS:-$PWD/artifacts/macos/local}"
if [[ "${1:-}" == --print-selection ]]; then
    printf '%s\n' "$artifacts"
    exit 0
fi
if [[ -x "$artifacts/Launch-Integrated.command" ]]; then
    exec bash "$artifacts/Launch-Integrated.command" "$@"
fi
exec bash scripts/macos/run-r38-test.sh "$@"
