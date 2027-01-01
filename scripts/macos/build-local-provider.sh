#!/bin/bash
# Compile a private adapter. Only extract the verified Mac parts of the user's SDK.
set -euo pipefail
[[ $(uname -s) == Darwin ]] || { echo "macOS required" >&2; exit 1; }
archive=${1:?Usage: build-local-provider.sh Nikon-distributions.zip [new-directory]}
root=$(cd "$(dirname "$0")/../.." && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
if unzip -Z1 "$archive" 'S-SDKNEF-001BF-ALLIN.zip' >/dev/null 2>&1; then
    unzip -p "$archive" 'S-SDKNEF-001BF-ALLIN.zip' >"$work/sdk.zip"
    archive="$work/sdk.zip"
fi
expected=01b07712283e28e6fd1b5d09036e79b56776623d957a319fc67dc9650fabe4e2
[[ $(shasum -a 256 <"$archive" | awk '{print $1}') == "$expected" ]] || {
    echo 'Expected the complete S-SDKNEF-001BF-ALLIN.zip (Image SDK 1.47.1).' >&2; exit 1;
}
mac='Image SDK/Library/Mac'
/usr/bin/tar -xf "$archive" -C "$work" "$mac/Include/Nkfl_Interface.h" "$mac/Sample/Lib/release" \
    "$mac/Sample/Resources/prm.bin" "$mac/Bin/Release/NkImgSDKSample.zip"
sdk="$work/$mac"
# The two TBB binaries in Sample/Lib/release fail arm64 code signature validation.
# The same distribution includes signed universal builds in Nikon's release app.
ditto -xk "$sdk/Bin/Release/NkImgSDKSample.zip" "$work"
sample="$work/NkImgSDKSample.app"
codesign --verify --deep --strict -R='anchor apple generic and certificate leaf[subject.OU] = "BS34UKQZ5V"' "$sample"
bundle="$work/bundle"
mv "$sdk/Sample/Lib/release" "$bundle"
mkdir -p "$bundle/Contents/Resources"
cp "$sdk/Sample/Resources/prm.bin" "$bundle/Contents/Resources/"
cp -f "$sample/Contents/Frameworks/"libtbb*.dylib "$bundle/"
for f in "$bundle/"*.dylib "$bundle/Elm.framework"; do
    codesign --verify --strict "$f"
done
clang++ -std=c++17 -O2 -Wall -Wextra -Werror -I"$sdk/Include" "$root/scripts/macos/nikon-provider.cpp" \
    -L"$bundle" -lImgSDK -Wl,-rpath,@executable_path -o "$bundle/nefkon-local-render"
"$bundle/nefkon-local-render" --nefkon-provider-info-v1 "$work/manifest" >/dev/null
dest=${2:-"$HOME/Library/Application Support/NefKon/local-provider/nikon-1.47.1"}
[[ ! -e "$dest" && ! -L "$dest" ]] || { echo "Choose a new directory. Already exists: $dest" >&2; exit 1; }
mkdir -p "$(dirname "$dest")"
mv "$bundle" "$dest"
echo "$dest/nefkon-local-render"
