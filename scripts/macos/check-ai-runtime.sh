#!/usr/bin/env bash
# Non-destructive local AI runtime smoke test for Apple Silicon / Intel macOS.
# Usage: check-ai-runtime.sh /absolute/path/to/python3 /absolute/test.NEF [cpu|coreml] [model-id]
set -euo pipefail
root="$(cd "$(dirname "$0")/../.." && pwd)"
python="${1:?absolute path to the configured Python 3.11+ interpreter}"
raw="${2:?absolute path to an authorized local Nikon Z30 NEF}"
backend="${3:-cpu}"
model="${4:-0}"
config="${NEFKON_AI_CONFIG:-$HOME/Library/Application Support/NefKonAI/runtime.toml}"
[[ "$backend" == cpu || "$backend" == coreml ]] || { echo 'choose cpu or coreml' >&2; exit 2; }
[[ -f "$config" && -f "$raw" ]] || { echo 'missing runtime config or input RAW' >&2; exit 2; }
# Mirror the configured dependency directory used by the app. Keep the caller PATH intact.
deps="$("$python" -c 'import sys,tomllib; print(tomllib.load(open(sys.argv[1],"rb")).get("dependencies") or "")' "$config")"
if [[ -n "$deps" ]]; then export PYTHONPATH="$deps"; fi
"$python" -B "$root/scripts/check_ai_manifest.py" --runtime-config "$config" --probe-provider "$backend"
cd "$root"
cargo build --release --locked -p nefkon-core --example ai-profile
# Fresh process, same full RAW pixels and model, no changes to source. time -l on
# macOS reports process max RSS; this is not a discrete VRAM measurement.
NEFKON_AI_PYTHON="$python" NEFKON_AI_CONFIG="$config" NEFKON_AI_BACKEND="$backend" NEFKON_AI_PROFILE=1 /usr/bin/time -l target/release/examples/ai-profile "$raw" "$model"
if [[ -f "$(dirname "$config")/last-provider.json" ]]; then cat "$(dirname "$config")/last-provider.json"; echo; fi
