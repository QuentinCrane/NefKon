#!/bin/bash
# Build a native app and Installer package. Developer ID signing is opt-in.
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
app="$stage/root/NefKon.app"
contents="$app/Contents"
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
binary="$contents/MacOS/NefKon"
arch=$(lipo -archs "$binary")
case "$arch" in
    arm64|x86_64) ;;
    *) echo "Expected a native Mac binary, got $arch" >&2; exit 1 ;;
esac
min_os=$(otool -l "$binary" | awk '$1 == "minos" {print $2}')
[[ "$min_os" =~ ^[0-9]+(\.[0-9]+)+$ ]]
pkg="NefKon-$version-$arch.pkg"
sign_app=("--sign" "-")
product_args=(--resources packaging/macos/resources)
if [[ -n "${NEFKON_APP_IDENTITY:-}${NEFKON_INSTALLER_IDENTITY:-}${NEFKON_NOTARY_PROFILE:-}" ]]; then
    sign_app=(--sign "${NEFKON_APP_IDENTITY:?Set the Developer ID Application identity}" --timestamp --options runtime)
    product_args+=(--sign "${NEFKON_INSTALLER_IDENTITY:?Set the Developer ID Installer identity}" --timestamp)
fi
codesign --force "${sign_app[@]}" "$app"
codesign --verify --strict --verbose "$app"

# Isolate the payload from previous builds and never relocate to another app copy.
mkdir "$stage/packages"
pkgbuild --analyze --root "$stage/root" "$stage/components.plist"
plutil -replace 0.BundleIsRelocatable -bool false "$stage/components.plist"
plutil -replace 0.BundleOverwriteAction -string upgrade "$stage/components.plist"
pkgbuild --root "$stage/root" --component-plist "$stage/components.plist" \
    --identifier com.quentincrane.nefkon.pkg --version "${version/-preview./.}" \
    --install-location /Applications "$stage/packages/NefKon.pkg"
sed -e "s/@VERSION@/$version/g" -e "s/@ARCH@/$arch/g" -e "s/@MIN_OS@/$min_os/g" \
    packaging/macos/Distribution.xml.in > "$stage/Distribution"
productbuild --distribution "$stage/Distribution" --package-path "$stage/packages" \
    "${product_args[@]}" "$stage/$pkg"
if [[ -n "${NEFKON_NOTARY_PROFILE:-}" ]]; then
    xcrun notarytool submit "$stage/$pkg" --keychain-profile "$NEFKON_NOTARY_PROFILE" --wait
    xcrun stapler staple "$stage/$pkg"
    xcrun stapler validate "$stage/$pkg"
fi
if [[ -n "${NEFKON_INSTALLER_IDENTITY:-}" ]]; then
    pkgutil --check-signature "$stage/$pkg"
else
    echo "Local build only. Installer package is unsigned and unnotarized."
fi
if [[ -e artifacts/NefKon.app ]]; then
    mv artifacts/NefKon.app "$stage/previous.app"
fi
mv "$app" artifacts/
mv -f "$stage/$pkg" artifacts/
echo "Built $PWD/artifacts/NefKon.app ($version)"
echo "Installer: $PWD/artifacts/$pkg"
