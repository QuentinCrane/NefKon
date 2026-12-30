"""Compare two Z30 lab runs, varying only overlap. Report display-code deltas."""
import argparse
import csv
import json
from pathlib import Path

import numpy as np
import tifffile


def metadata(root):
    return {p.parent.name: json.loads(p.read_text()) for p in root.glob("*/metrics.json")}


def measure(left, right, variant):
    files = [tifffile.memmap(folder / variant, mode="r") for folder in (left, right)]
    a, b = files
    if (a.shape != b.shape or a.ndim != 3 or a.shape[2] != 3
            or any(f.dtype != np.uint16 for f in files)):
        raise ValueError(f"need matching RGB16 frames: {variant}")
    # Keep memory bounded even for full-size NEFs. Accumulate in 16-bit codes
    # and convert to equivalent 8-bit units only after reducing.
    peak, total, x, y = -1, 0, 0, 0
    counts = {f"pixels_gt_{v}": 0 for v in (1, 5, 10)}
    for start in range(0, len(a), 128):
        band = slice(start, start+128)
        delta = np.abs(a[band].astype(np.int32)-b[band])
        total += int(delta.sum(dtype=np.int64))
        maxima = delta.max(axis=2)
        row, col = np.unravel_index(maxima.argmax(), maxima.shape)
        if maxima[row, col] > peak:
            peak, x, y = int(maxima[row, col]), int(col), start+int(row)
        for v in (1, 5, 10):
            counts[f"pixels_gt_{v}"] += int(np.count_nonzero(maxima > v*257))
    return dict(mean=total/(a.size*257), peak=peak/257, x=x, y=y, **counts)


def compare(left, right):
    runs = [metadata(p) for p in (left, right)]
    if not runs[0] or runs[0].keys() != runs[1].keys():
        raise ValueError("input sets differ or empty")
    for name in sorted(runs[0]):
        a, b = (run[name] for run in runs)
        keys = ("source_sha256", "model_sha256", "width", "height", "provider", "runtime")
        if (any(a[k] != b[k] for k in keys) or a["overlap"] == b["overlap"]
                or a.get("noise_seed") != b.get("noise_seed")
                or a.get("noise_model") != b.get("noise_model")):
            raise ValueError(f"not a matched pair of different overlaps: {name}")
        for path in ("A-plain.tif", "B-adaptive50.tif"):
            if not np.array_equal(*(tifffile.memmap(root/name/path, mode="r")
                                    for root in (left, right))):
                raise ValueError(f"control changed: {name}/{path}")
        for variant in ("D-rawNIND50.tif", "C-rawNIND100.tif"):
            yield dict(source=name, variant=variant,
                       **measure(left/name, right/name, variant))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("left", type=Path)
    parser.add_argument("right", type=Path)
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    rows = list(compare(args.left, args.right))
    with args.output.open("x", newline="", encoding="utf8") as file:
        writer = csv.DictWriter(file, fieldnames=list(rows[0]))
        writer.writeheader()
        writer.writerows(rows)
    print("Pairs:", len(rows), "Largest difference:", max(rows, key=lambda r: r["peak"]))
