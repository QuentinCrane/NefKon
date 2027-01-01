#!/usr/bin/env python3
"""Prepare exact r38 AI assets locally, without redistributing model binaries."""
import argparse
import hashlib
import json
import os
import platform
import subprocess
import sys
import tempfile
import venv
from pathlib import Path

REPO = Path(__file__).resolve().parents[2]
MANIFEST = REPO / "scripts" / "macos" / "r38-ai-assets.json"
DEFAULT_ROOT = Path.home() / "Library" / "Application Support" / "NefKonAI" / "r38-test"

NUMPY_NNLS = b"""# Two-column nonnegative least squares: compare feasible unconstrained and boundary optima.
def nnls(a,b):
    u=np.linalg.lstsq(a,b,rcond=None)[0]
    candidates=[np.zeros(2)]
    if np.all(u>=0): candidates.append(u)
    for i in range(2):
        x=np.zeros(2); x[i]=max(0.,np.dot(a[:,i],b)/max(np.dot(a[:,i],a[:,i]),1e-20)); candidates.append(x)
    best=min(candidates,key=lambda x:np.sum((a@x-b)**2));return best,np.linalg.norm(a@best-b)
"""

def valid(path, digest, size):
    if not path.is_file() or path.stat().st_size != size:
        return False
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest() == digest

def transform_nonlocal(data):
    needle = b"from scipy.optimize import nnls\n"
    if data.count(needle) != 1:
        raise ValueError("unexpected upstream estimator")
    return data.replace(needle, NUMPY_NNLS) + b"\r\n"

def prepare_one(base, asset, verify_only=False):
    destination = base / asset["path"]
    if valid(destination, asset["sha256"], asset["bytes"]):
        print("PASS", asset["path"], flush=True)
        return destination
    if verify_only:
        raise ValueError(f"missing or incorrect asset: {destination}")
    if destination.exists():
        raise ValueError(f"existing file failed verification; choose a different --root: {destination}")
    destination.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix=".nefkon-fetch-", dir=destination.parent) as temp:
        source = Path(temp) / "download"
        print("GET", asset["path"], flush=True)
        subprocess.run(["curl", "--fail", "--location", "--retry", "3", "--connect-timeout",
                        "20", "--max-time", "1200", "--output", str(source), asset["url"]], check=True)
        if asset.get("transform") == "numpy-nnls-v1":
            if not valid(source, asset["source_sha256"], asset["source_bytes"]):
                raise ValueError("upstream estimator hash mismatch")
            source.write_bytes(transform_nonlocal(source.read_bytes()))
        elif "transform" in asset:
            raise ValueError("unknown transformation")
        if not valid(source, asset["sha256"], asset["bytes"]):
            raise ValueError(f"download hash or size mismatch: {asset['path']}")
        if destination.exists():
            raise FileExistsError(destination)
        os.replace(source, destination)
    print("PASS", asset["path"], flush=True)
    return destination

def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--root", type=Path, default=DEFAULT_ROOT, help="isolated data directory (never modifies existing app settings)")
    parser.add_argument("--assets-only", action="store_true", help="download/check assets without installing the Mac runtime")
    parser.add_argument("--verify-only", action="store_true", help="only verify already downloaded files")
    args = parser.parse_args()
    if sys.version_info < (3, 11):
        parser.error("Python 3.11+ is required")
    if not args.assets_only and not args.verify_only:
        if platform.system() != "Darwin" or sys.version_info[:2] not in ((3, 11), (3, 12)):
            parser.error("use native macOS Python 3.11/3.12 (or --assets-only for other hosts)")
        if platform.machine() != "arm64":
            parser.error("run native arm64 Python on Apple Silicon, not Rosetta")
        if int(platform.mac_ver()[0].split(".")[0]) < 13:
            parser.error("the pinned ONNX Runtime wheel requires macOS 13+")
    base = args.root.expanduser().resolve()
    entries = json.loads(MANIFEST.read_text(encoding="utf-8"))
    if entries["schema_version"] != 1:
        raise ValueError("unsupported manifest")
    assets = {item.get("key"): prepare_one(base, item, args.verify_only) for item in entries["assets"]}
    if args.assets_only or args.verify_only:
        return
    env = base / "venv"
    python = env / "bin" / "python"
    if not python.is_file():
        venv.EnvBuilder(with_pip=True).create(env)
    subprocess.run([str(python), "-m", "pip", "install", "--only-binary=:all:",
                    "onnxruntime==1.22.0", "onnx==1.18.0", "numpy==2.2.6", "Pillow==11.2.1", "psutil==7.0.0"], check=True)
    subprocess.run([str(python), "-c",
                    "import numpy,PIL,psutil,onnxruntime as o; print(o.__version__, o.get_available_providers()); assert 'CPUExecutionProvider' in o.get_available_providers()"], check=True)
    subprocess.run([str(python), str(Path(__file__).with_name("prepare_detr.py")),
                    str(base / "smart-mask/detr-panoptic.onnx")], check=True)
    def quote(value):
        return json.dumps(str(value), ensure_ascii=False)
    config = base / "runtime.toml"
    content = "\n".join([f"python = {quote(python)}", 'backend = "cpu"'] +
                        [f"{key} = {quote(path)}" for key, path in assets.items() if key is not None]) + "\n"
    if config.exists() and config.read_text(encoding="utf-8") != content:
        raise ValueError(f"existing runtime config differs; choose another --root: {config}")
    if not config.exists():
        with config.open("x", encoding="utf-8", newline="\n") as target:
            target.write(content)
    subprocess.run([str(python), str(REPO / "scripts" / "check_ai_manifest.py"),
                    "--runtime-config", str(config), "--probe-provider", "cpu"], check=True)
    print("Prepared isolated AI runtime:", config)
    print("Start the newly built Mac app through scripts/macos/run-r38-test.sh.")

if __name__ == "__main__":
    main()
