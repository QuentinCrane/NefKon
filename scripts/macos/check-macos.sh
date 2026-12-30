#!/bin/bash
# Run on a Mac with a graphical session. RAW fixtures are optional local files.
set -euo pipefail
cd "$(dirname "$0")/../.."
[[ "$(uname -s)" == Darwin ]] || { echo "Run this script on macOS." >&2; exit 1; }
if ! command -v cargo >/dev/null && [[ -x "$HOME/.cargo/bin/cargo" ]]; then
    export PATH="$HOME/.cargo/bin:$PATH"
fi
cargo fmt --all -- --check
cargo clippy --release --locked --workspace --all-targets -- -D warnings
cargo test --release --locked --workspace
if [[ "$(uname -m)" == arm64 ]]; then
    cargo test --release --locked -p nefkon-apple metal_ -- --ignored --nocapture --test-threads=1
    cargo test --release --locked -p nefkon-core detail_latency -- --ignored --nocapture
    cargo test --release --locked -p nefkon-core compare_all_transfer_codes -- --ignored
    cargo test --release --locked -p nefkon-core metal_matches_oriented_rgb16_at_rounding_edges -- --ignored
fi
run_test() {
    cargo test --release --locked -p nefkon "$1" -- --ignored --nocapture
}
run_test macos_gallery_benchmark
run_test macos_raster_edit_latency
if [[ -n "${NEFKON_BENCH_NEF:-}" ]]; then
    if [[ "$(uname -m)" == arm64 ]]; then run_test sequential_raw_navigation; fi
    run_test exposure_drag_latency
    run_test macos_interim_preview
    run_test raw_review_save_reopen_and_export
fi
if [[ -n "${NEFKON_CORE_IMAGE_RAW:-}" ]]; then
    NEFKON_BENCH_NEF="$NEFKON_CORE_IMAGE_RAW" run_test core_image_review_save_reopen_and_export
fi
if [[ -n "${NEFKON_GALLERY_DIR:-}" ]]; then
    run_test raw_gallery_sweep
fi

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
out="$work/artifacts"
NEFKON_MACOS_ARTIFACTS="$out" ./scripts/macos/package-macos.sh
version=$(cargo pkgid --locked -p nefkon)
arch=$(lipo -archs "$out/NefKon.app/Contents/MacOS/NefKon")
base="$out/NefKon-${version##*@}-$arch"
pkg="$base.pkg"
# Query Installer without writing to /Applications, then launch the packaged copy.
installer -pkg "$pkg" -target / -showChoicesXML > "$work/choices.plist"
[[ $(plutil -extract 0.childItems.0.choiceIsSelected raw "$work/choices.plist") == 1 ]]
pkgutil --expand-full "$pkg" "$work/expanded"
component="$work/expanded/NefKon.pkg"
app="$component/Payload/NefKon.app"
[[ $(xmllint --xpath 'string(/pkg-info/@install-location)' "$component/PackageInfo") == /Applications ]]
[[ $(xmllint --xpath 'string(/pkg-info/upgrade-bundle/bundle/@id)' "$component/PackageInfo") == com.quentincrane.nefkon ]]
[[ $(xmllint --xpath 'string(//options/@hostArchitectures)' "$work/expanded/Distribution") == "$arch" ]]
diff -qr packaging/macos/resources "$work/expanded/Resources"
diff -qr "$out/NefKon.app" "$app"
ditto -x -k "$base.app.zip" "$work/archive"
diff -qr "$work/archive/NefKon.app" "$app"
codesign --verify --strict --verbose "$work/archive/NefKon.app"
[[ $(plutil -extract CFBundleIconFile raw "$app/Contents/Info.plist") == NefKon.icns ]]
icon="$app/Contents/Resources/NefKon.icns"
cmp packaging/macos/NefKon.icns "$icon"
test -s "$app/Contents/Resources/ThirdPartyNotices.txt"
grep -q 'GNU LESSER GENERAL PUBLIC LICENSE' "$app/Contents/Resources/ThirdPartyNotices.txt"
grep -q 'UFL.txt' "$app/Contents/Resources/ThirdPartyNotices.txt"
iconutil -c iconset "$icon" -o "$work/NefKon.iconset"
for size in 16 32 128 256 512; do
    test -s "$work/NefKon.iconset/icon_${size}x${size}.png"
    test -s "$work/NefKon.iconset/icon_${size}x${size}@2x.png"
done
mkdir "$work/测试照片"
for i in 1 2 3 4; do
    cp assets/icons/nefkon.png "$work/测试照片/$i.png"
done
printf 'invalid sample' >"$work/测试照片/broken.NEF"
capture() {
    local name=$1
    shift
    open -n -W "$app" --args --settings-dir "$work/settings" \
        --capture-ui "$work/$name.png" --capture-exit "$@"
    test -s "$work/$name.png"
    sips -g pixelWidth -g pixelHeight "$work/$name.png"
}
capture grid --view=grid "$work/测试照片"
capture viewer --view=single "$work/测试照片/1.png"
capture compare --view=four "$work/测试照片"
capture broken --view=single "$work/测试照片/broken.NEF"
# Exercise the installed payload with the same optional RAW fixtures. Keep
# user sidecars and other photos in their directories out of the GUI test.
capture_raw() {
    local name=$1 source=$2
    shift 2
    mkdir "$work/$name"
    local copy="$work/$name/sample.${source##*.}"
    cp "$source" "$copy"
    capture "$name" --view=single "$@" "$copy"
    cmp "$source" "$copy"
}
if [[ -n "${NEFKON_BENCH_NEF:-}" ]]; then
    capture_raw independent "$NEFKON_BENCH_NEF"
fi
if [[ -n "${NEFKON_CORE_IMAGE_RAW:-}" ]]; then
    capture_raw core-image "$NEFKON_CORE_IMAGE_RAW" --engine=core-image
fi
mkdir "$work/icon-probe"
swiftc scripts/macos/check-app-icon.swift -o "$work/check-app-icon"
"$work/check-app-icon" "$app" "$work/测试照片/1.png" "$work/icon-probe"
codesign --verify --strict --verbose "$app"
