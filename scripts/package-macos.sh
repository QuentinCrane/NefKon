#!/bin/bash
# Build a local, ad-hoc signed .app for this Mac.
set -euo pipefail
cd "$(dirname "$0")/.."
[[ "$(uname -s)" == Darwin ]] || { echo "Run this script on macOS." >&2; exit 1; }
if ! command -v cargo >/dev/null && [[ -x "$HOME/.cargo/bin/cargo" ]]; then
    export PATH="$HOME/.cargo/bin:$PATH"
fi
version=$(cargo pkgid --locked -p nefkon)
version=${version##*@}
cargo build --release --locked -p nefkon --target-dir target

mkdir -p artifacts
stage=$(mktemp -d "$PWD/artifacts/.macos.XXXXXX")
trap 'rm -rf "$stage"' EXIT
contents="$stage/NefKon.app/Contents"
mkdir -p "$contents/MacOS" "$contents/Resources" "$stage/NefKon.iconset"
install -m 755 target/release/nefkon "$contents/MacOS/NefKon"
for size in 16 32 128 256 512; do
    for scale in 1 2; do
        pixels=$((size * scale))
        suffix=""
        if [[ $scale == 2 ]]; then suffix="@2x"; fi
        sips -z "$pixels" "$pixels" packaging/windows/nefkon.png \
            --out "$stage/NefKon.iconset/icon_${size}x${size}${suffix}.png" >/dev/null
    done
done
iconutil -c icns "$stage/NefKon.iconset" -o "$contents/Resources/NefKon.icns"
sed -e "s/@SHORT_VERSION@/${version%%-*}/g" -e "s/@BUILD_VERSION@/${version##*.}/g" \
    packaging/macos/Info.plist.in > "$contents/Info.plist"
plutil -lint "$contents/Info.plist"
codesign --force --sign - "$stage/NefKon.app"
codesign --verify --strict --verbose "$stage/NefKon.app"
if [[ -e artifacts/NefKon.app ]]; then
    mv artifacts/NefKon.app "$stage/previous.app"
fi
mv "$stage/NefKon.app" artifacts/
echo "Built $PWD/artifacts/NefKon.app ($version)"
