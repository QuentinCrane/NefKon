"""Compare DETR outputs from the same pinned weights on local RGB PNGs."""
import argparse
import statistics
import sys
import tempfile
import time
from pathlib import Path

sys.dont_write_bytecode = True
sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "apps/desktop/src"))
import smart_mask_worker
sys.modules["baseline"] = smart_mask_worker
from smart_mask_persistent import Request, Session


def benchmark(root, model, backend, frames):
    session = Session(model, backend, 2048)
    times, sizes, results, cpu = [], [], [], []
    with tempfile.TemporaryDirectory(dir=root) as job:
        for index, source in enumerate(frames):
            request = Request(str(index), source, Path(job)/str(index), Path(job)/"cancel", 512, 768, .5)
            started = time.process_time()
            result = session.request(request)
            if index:
                cpu.append((time.process_time() - started) * 1000)
            items = [(item["category_id"], item["queries"], item["sha256"]) for item in result["items"]]
            results.append(items)
            times.append(result["inference_ms"])
            sizes.append(result["peak_rss_bytes_observed"] or 0)
    print(model.name, backend, session.nodes, f"median {statistics.median(times):.1f} ms, peak RSS {max(sizes)/2**20:.0f} MiB")
    if cpu:
        print(f"Warm requests: median worker CPU time {statistics.median(cpu):.1f} ms")
    return results


def check():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("model", type=Path)
    parser.add_argument("frames", type=Path, nargs="+")
    args = parser.parse_args()
    if sys.platform != "darwin" or not args.model.with_name("detr-selected.onnx").is_file():
        parser.error("run setup-r38-ai.py on macOS first")
    with tempfile.TemporaryDirectory() as root:
        original = Path(root) / "original.onnx"
        original.write_bytes(args.model.read_bytes())
        before = benchmark(root, original, "cpu", args.frames)
        after = benchmark(root, args.model, "cpu", args.frames)
        if before != after:
            raise ValueError("CPU results differ in class, instance or alpha bytes")
        print(f"CPU exact match for {sum(map(len, after))} masks across {len(after)} frames")
        coreml = benchmark(root, args.model, "coreml", args.frames)
        mismatches = sum([i[0] for i in a] != [i[0] for i in b] for a, b in zip(after, coreml))
        print(f"Core ML vs CPU: {mismatches} frames with different category lists")


if __name__ == "__main__":
    check()
