#!/bin/bash
# Build a native app and Installer package. Developer ID signing is opt-in.
set -euo pipefail
cd "$(dirname "$0")/../.."
[[ "$(uname -s)" == Darwin ]] || { echo "Run this script on macOS." >&2; exit 1; }
if ! command -v cargo >/dev/null && [[ -x "$HOME/.cargo/bin/cargo" ]]; then
    export PATH="$HOME/.cargo/bin:$PATH"
fi
version=$(cargo pkgid --locked -p nefkon)
version=${version##*@}
cargo build --release --locked -p nefkon --target-dir target

# Never overwrite the two published files in artifacts/macos.
out=${NEFKON_MACOS_ARTIFACTS:-"$PWD/artifacts/macos/local"}
mkdir -p "$out"
if [[ "$out" -ef "$PWD/artifacts/macos" ]]; then
    echo "Choose a build directory outside the published package directory." >&2
    exit 1
fi
stage=$(mktemp -d "$out/.macos.XXXXXX")
trap 'rm -rf "$stage"' EXIT
app="$stage/root/NefKon.app"
contents="$app/Contents"
mkdir -p "$contents/MacOS" "$contents/Resources"
install -m 755 target/release/nefkon "$contents/MacOS/NefKon"
install -m 644 docs/macos/R38_TEST_SETUP.md "$contents/Resources/LOCAL_PROVIDER.md"
install -m 644 packaging/macos/NefKon.icns "$contents/Resources/NefKon.icns"
sed -e "s/@SHORT_VERSION@/${version%%-*}/g" -e "s/@BUILD_VERSION@/${version##*.}/g" \
    packaging/macos/Info.plist.in > "$contents/Info.plist"
plutil -lint "$contents/Info.plist"
binary="$contents/MacOS/NefKon"
arch=$(lipo -archs "$binary")
case "$arch" in
    arm64|x86_64) ;;
    *) echo "Expected a native Mac binary, got $arch" >&2; exit 1 ;;
esac
case "$arch" in
    arm64) notice_target=aarch64-apple-darwin ;;
    x86_64) notice_target=x86_64-apple-darwin ;;
esac
python3 scripts/common/collect-notices.py --target "$notice_target" --output "$contents/Resources/ThirdPartyNotices.txt"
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
zip="NefKon-$version-$arch.app.zip"
ditto -c -k --keepParent "$app" "$stage/$zip"
mv -f "$stage/$pkg" "$stage/$zip" "$out/"
if [[ -e "$out/NefKon.app" ]]; then
    mv "$out/NefKon.app" "$stage/previous.app"
fi
mv "$app" "$out/"
echo "Built $out/NefKon.app ($version)"
echo "Installer: $out/$pkg"
echo "App archive: $out/$zip"
