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
cat > "$contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleName</key><string>NefKon</string>
    <key>CFBundleDisplayName</key><string>NefKon</string>
    <key>CFBundleIdentifier</key><string>com.quentincrane.nefkon</string>
    <key>CFBundlePackageType</key><string>APPL</string>
    <key>CFBundleExecutable</key><string>NefKon</string>
    <key>CFBundleIconFile</key><string>NefKon.icns</string>
    <key>CFBundleShortVersionString</key><string>${version%%-*}</string>
    <key>CFBundleVersion</key><string>${version##*.}</string>
    <key>NSHighResolutionCapable</key><true/>
    <key>NSRemovableVolumesUsageDescription</key><string>读取所选存储卡或移动硬盘上的照片，并保存调整记录和导出文件。</string>
</dict>
</plist>
PLIST
plutil -lint "$contents/Info.plist"
codesign --force --sign - "$stage/NefKon.app"
codesign --verify --strict --verbose "$stage/NefKon.app"
if [[ -e artifacts/NefKon.app ]]; then
    mv artifacts/NefKon.app "$stage/previous.app"
fi
mv "$stage/NefKon.app" artifacts/
echo "Built $PWD/artifacts/NefKon.app ($version)"
