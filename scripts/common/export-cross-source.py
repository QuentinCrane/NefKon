#!/usr/bin/env python3
"""Archive committed Android/macOS and shared Rust source without private SDK assets."""
import argparse
import hashlib
import io
import json
import pathlib
import subprocess
import tarfile
import zipfile

ROOT = pathlib.Path(__file__).resolve().parents[2]
PREFIX = "NefKon-source/"
RAWLER_SHA = "51cb9d46a5b34946878eb236d1180adec0806eee260738ce299517b083a232e8"
SCOPE = [
    "Cargo.toml", "Cargo.lock", ".gitattributes", "crates", "apps/desktop", "apps/android", "assets/icons",
    "packaging/windows/VERSION", "packaging/windows/nefkon.ico", "packaging/macos", "scripts/android/build-native.ps1",
    "scripts/macos/check-app-icon.swift", "scripts/macos/check-macos.sh", "scripts/macos/package-macos.sh",
    "scripts/common/collect-notices.ps1", "scripts/common/collect-notices.py", "scripts/common/export-cross-source.py",
    "scripts/z30_denoise.py", "scripts/ai_ort_backend.py", "scripts/check_ai_helpers.py",
]

def git(*args):
    return subprocess.check_output(["git", "-C", str(ROOT), *args])

def sha(data):
    return hashlib.sha256(data).hexdigest()

def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--output", required=True, type=pathlib.Path)
    p.add_argument("--rawler-crate", required=True, type=pathlib.Path)
    p.add_argument("--android-notices", required=True, type=pathlib.Path)
    p.add_argument("--macos-notices", required=True, type=pathlib.Path)
    args = p.parse_args()
    revision = git("rev-parse", "HEAD").decode("ascii").strip()
    files = git("ls-files", "-z", "--", *SCOPE).decode("utf-8").split("\0")
    files = sorted(name for name in files if name)
    if len(files) != len(set(files)):
        raise ValueError("duplicate source path")
    for name in files:
        item = pathlib.PurePosixPath(name)
        if item.is_absolute() or ".." in item.parts or any(part in {"target", "artifacts", "research", "build", ".git"} for part in item.parts) or item.suffix.lower() in {".nef", ".nrw", ".onnx", ".pth", ".dll", ".lib", ".exe", ".nlf", ".apk", ".pkg", ".keystore", ".jks"}:
            raise ValueError(f"forbidden source path: {name}")
    archive = zipfile.ZipFile(io.BytesIO(git("archive", "--format=zip", revision, "--", *files)))
    contents = {name: archive.read(name) for name in files}
    # Ensure this exact committed snapshot matches the actual build inputs.
    for name, data in contents.items():
        if (ROOT / pathlib.PurePosixPath(name)).read_bytes() != data:
            # Gradle Windows launchers are the only platform text wrappers that
            # can be checked out CRLF while Git stores LF; native and Kotlin inputs must match.
            if name not in {"apps/android/gradlew.bat", "scripts/android/build-native.ps1", "scripts/common/collect-notices.ps1"} or (ROOT / name).read_bytes().replace(b"\r\n", b"\n") != data:
                raise ValueError(f"working bytes mismatch: {name}")
    crate = args.rawler_crate.read_bytes()
    if sha(crate) != RAWLER_SHA:
        raise ValueError("wrong rawler crate digest")
    with tarfile.open(fileobj=io.BytesIO(crate)) as t:
        license_file = t.extractfile("rawler-0.8.0/LICENSE")
        if license_file is None:
            raise ValueError("missing rawler license")
        license_bytes = license_file.read()
    contents["third-party/rawler-0.8.0.crate"] = crate
    contents["third-party/rawler-LICENSE.txt"] = license_bytes
    contents["notices/ThirdPartyNotices-android.txt"] = args.android_notices.read_bytes()
    contents["notices/ThirdPartyNotices-macos.txt"] = args.macos_notices.read_bytes()
    contents["BUILD-SOURCE.md"] = (f"# NefKon cross-platform corresponding-source candidate\n\nRevision: {revision}\n\n"
        "Contains committed project source plus exact LGPL-2.1 rawler crate and dependency notices."
        " No Nikon SDK, private adapter, photos, models, signing credentials, or unlicensed demo media."
        " The application license remains a release review gate.\n\n"
        "Android: configure the official SDK/NDK/Java, then apps/android/gradlew testDebugUnitTest assembleDebug lintDebug."
        " For a modified rawler dependency extract the included crate and add a root [patch.crates-io] path entry, then cargo update -p rawler."
        " macOS: use scripts/macos/package-macos.sh on macOS with the Rust Apple target.\n").encode()
    records = [{"name": name, "bytes": len(data), "sha256": sha(data)} for name, data in sorted(contents.items())]
    contents["source-checksums.json"] = json.dumps(records, indent=2).encode()
    if args.output.exists():
        raise FileExistsError(args.output)
    args.output.parent.mkdir(parents=True, exist_ok=True)
    with zipfile.ZipFile(args.output, "x", compression=zipfile.ZIP_DEFLATED, compresslevel=9) as z:
        for name, data in sorted(contents.items()):
            z.writestr(PREFIX + name, data)
    with zipfile.ZipFile(args.output) as z:
        assert z.testzip() is None
        for r in records:
            assert sha(z.read(PREFIX + r["name"])) == r["sha256"]
    print(f"source revision {revision}; {len(records)} entries; SHA256 {sha(args.output.read_bytes())}")

if __name__ == "__main__":
    main()
