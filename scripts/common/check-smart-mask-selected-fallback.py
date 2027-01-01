#!/usr/bin/env python3
"""Exercise the Windows CPU optional-model recovery with real local weights.

Usage: python scripts/common/check-smart-mask-selected-fallback.py MODEL FRAME
MODEL must be the pinned original ONNX with a verified sibling detr-selected.onnx.
FRAME is a local, EXIF-positive RGB PNG. Outputs stay in a temporary directory.
"""
import argparse
import sys
import tempfile
from pathlib import Path
from unittest.mock import patch

sys.dont_write_bytecode = True
sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "apps/desktop/src"))
import smart_mask_worker as baseline
sys.modules["baseline"] = baseline
from smart_mask_persistent import Request, Session, windows_cpu_selected, SELECTED_SIZE
import onnxruntime as ort


def fingerprint(manifest):
    return (manifest["discarded"], [
        (item["category_id"], item["instance_index"], item["confidence"],
         item["queries"], item["coverage"], item["sha256"]) for item in manifest["items"]
    ])


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("model", type=Path)
    parser.add_argument("frame", type=Path)
    args = parser.parse_args()
    if not windows_cpu_selected("cpu"):
        parser.error("requires Windows x64 + ONNX Runtime 1.22.0")
    with tempfile.TemporaryDirectory() as temp:
        root = Path(temp)
        def request(session, name):
            return session.request(Request(name, args.frame.resolve(), root/name, root/"cancel", 512, 768, .5))
        session = Session(args.model.resolve(), "cpu", 2048)
        try:
            initial = request(session, "selected")
            assert initial["selected_query_model"] and initial["cold"]
            class FailingRun:
                def __init__(self, session):
                    self.session = session
                def __getattr__(self, key):
                    return getattr(self.session, key)
                def run(self, *args, **kwargs):
                    raise RuntimeError("test-injected selected graph execution error")
            session.session = FailingRun(session.session)
            fallback = request(session, "run-fallback")
            assert fallback["cold"] and not fallback["selected_query_model"]
            assert fingerprint(initial) == fingerprint(fallback)
            warm = request(session, "full-warm")
            assert not warm["cold"] and not warm["selected_query_model"]
            assert fingerprint(initial) == fingerprint(warm)
            assert fallback["provider_nodes"] == warm["provider_nodes"]
        finally:
            session.close()
        session = Session(args.model.resolve(), "cpu", 2048)
        create = ort.InferenceSession
        def fail_selected(data, *args, **kwargs):
            if isinstance(data, bytes) and len(data) == SELECTED_SIZE:
                raise RuntimeError("test-injected selected graph initialization error")
            return create(data, *args, **kwargs)
        try:
            with patch.object(ort, "InferenceSession", fail_selected):
                recovered = request(session, "init-fallback")
            assert recovered["cold"] and not recovered["selected_query_model"]
            assert fingerprint(initial) == fingerprint(recovered)
            assert recovered["provider_nodes"] == fallback["provider_nodes"]
        finally:
            session.close()
        print("PASS: real selected CPU output, warm-run failure fallback, original warm reuse, initialization failure fallback; alpha and metadata byte-exact.")


if __name__ == "__main__":
    main()
