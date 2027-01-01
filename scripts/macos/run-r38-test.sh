#!/usr/bin/env bash
# Run a local Mac build using only the isolated r38 AI setup.
set -euo pipefail
root="$(cd "$(dirname "$0")/../.." && pwd)"
[[ "$(uname -s)" == Darwin && "$(uname -m)" == arm64 ]] || { echo "Use native Apple Silicon macOS." >&2; exit 1; }
data="${NEFKON_R38_TEST_ROOT:-$HOME/Library/Application Support/NefKonAI/r38-test}"
export NEFKON_AI_CONFIG="$data/runtime.toml"
[[ -f "$NEFKON_AI_CONFIG" ]] || { echo "Run scripts/macos/setup-r38-ai.py first." >&2; exit 1; }
export NEFKON_SMART_MASK_MODEL="$data/smart-mask/detr-panoptic.onnx"
artifacts="${NEFKON_MACOS_ARTIFACTS:-$root/artifacts/macos/local}"
app="$artifacts/NefKon.app/Contents/MacOS/NefKon"
[[ -x "$app" ]] || { echo "Run bash scripts/package-macos.sh to build the current source first." >&2; exit 1; }
settings="${NEFKON_MACOS_APP_SETTINGS:-$data/app-settings}"
mkdir -p "$settings"
exec "$app" --settings-dir "$settings" "$@"
