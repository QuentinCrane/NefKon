"""Validate full-size TIFFs and build a local synchronized comparison page."""
import hashlib
import json
from pathlib import Path
import sys
import numpy as np
import tifffile

root = Path(sys.argv[1])
photos = []
if len(sys.argv) < 3:
    raise SystemExit("usage: z30_report.py RUN_DIR FILE.NEF ...")
for source in map(Path, sys.argv[2:]):
    folder = root / source.stem
    data = json.loads((folder / "metrics.json").read_text())
    if hashlib.sha256(source.read_bytes()).hexdigest() != data["source_sha256"]:
        raise ValueError("source mismatch")
    with tifffile.TiffFile(source) as f:
        iso = f.pages[0].tags[34665].value["ISOSpeedRatings"]
    photos.append(dict(id=source.stem, iso=iso, provider=data["provider"],
                       seconds=data["inference_s"], stage=data["restore_s"],
                       checked=data.get("different_channels"), overlap=data["overlap"]))
    stats = []
    for variant in ("A-plain", "B-adaptive50", "D-rawNIND50", "C-rawNIND100"):
        image = tifffile.memmap(folder / (variant+".tif"), mode="r")
        h, w, c = image.shape
        if sorted((w, h)) != sorted((data["width"], data["height"])) or c != 3 or image.dtype != np.uint16:
            raise ValueError(folder)
        with (folder / (variant+".png")).open("rb") as header:
            dims = np.frombuffer(header.read(24)[16:24], dtype=">u4")
        if tuple(dims) != (w,h):
            raise ValueError("PNG size mismatch")
        sampled = image[::8, ::8].astype(np.float32)/65535
        # Look for discontinuities around the midpoint of each overlap.
        step = 1024 - data["overlap"]
        ratios = []
        for plane in (image[:,:,1], image[:,:,1].T):
            boundaries = np.arange(step,plane.shape[1]-8,step)
            def jump(offset):
                return np.mean(np.abs(plane[:,boundaries+offset].astype(np.float32) -
                                      plane[:,boundaries+offset-1]))
            ratios.append(float(jump(0)/max(1,np.mean([jump(i) for i in [-6,-4,-2,2,4,6]]))))
        entry = dict(name=variant, mean=sampled.mean(axis=(0,1)).tolist(), seam_ratio=ratios)
        if data["source_sha256"] == "9ee66dac263349f2746d3fa4521d6e9e1c0dd4c06c9ddbf22bdb3a8b42c167e3":
            patch = image[1750:1878, 2576:2704].astype(np.float64)/257
            rg = patch[:, :, 0] - patch[:, :, 2]
            entry["patch_rb_delta"] = float(np.diff(rg, axis=1).std()/np.sqrt(2))
        stats.append(entry)
    (folder/"checks.json").write_text(json.dumps(stats,indent=2))
    print(source.stem, iso, [round(np.mean(s["mean"]),4) for s in stats],
          np.round(stats[-1]["seam_ratio"],3))
template = Path(__file__).with_name("z30_compare.html").read_text(encoding="utf8")
out = json.dumps(photos).replace("<", chr(92)+"u003c")
(root/"index.html").write_text(template.replace("/*DATA*/[]",out),encoding="utf8")
