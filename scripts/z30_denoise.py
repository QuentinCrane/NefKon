"""Offline NefKon Z30 comparison. See docs/Z30_DENOISE.md."""
import argparse
import hashlib
import json
from pathlib import Path
import subprocess
from time import perf_counter

import numpy as np
import onnxruntime as ort

SHA256 = "5111f19a66a9377002e2ff4ca87de8e3303085b33e6dc11746e42ce811bf6cc1"


ALLOWED_LAB_MODELS = {SHA256: "RawNIND UTNet2", "76077c2312cae19eb87aa7f5c6879d29324f556d4ba06ed36c50c1f021cc9c7c": "Okeinla NAFNet 1.0", "7ea8dc9e562eb554e11ad808f551bdc8989258e222bb3846c23d21ce8acf9543": "Okeinla NAFNet 1.1"}

def digest(path):
    sha = hashlib.sha256()
    with path.open("rb") as stream:
        for chunk in iter(lambda: stream.read(256 * 1024), b""):
            sha.update(chunk)
    return sha.hexdigest()


def restore(session, path, overlap=384, allow_signed_gain=False, tile_gain=False, report=None):
    if overlap not in (64, 128, 384, 448):
        raise ValueError("expected a tested RGGB-aligned overlap")
    center_only = overlap >= 384
    w, h = map(int, np.fromfile(path, "<u4", 2))
    if min(w, h) < 4 or (w | h) & 1:
        raise ValueError("expected an even Bayer crop")
    raw = np.fromfile(path, "<f4", offset=8).reshape(h, w)
    # Reflect each CFA plane independently. Reserve a border on all sides.
    stride = 1024 - overlap
    halo = overlap // 2

    def pad(n):
        return halo//2, (halo + (-n) % stride)//2

    def spans(axis):
        # Typical tiles cross at most one reflection in either direction.
        # Convert the reflected coordinate runs to strided source slices;
        # tiny sensors may repeat frequently, so use the gather fallback.
        steps = np.diff(axis)
        changes = np.flatnonzero(steps[1:] != steps[:-1]) + 1
        if changes.size > 3:
            return None
        edges = (0, *changes, axis.size)
        return [(slice(a, b), int(axis[a]), int(axis[b-1]), 2 if axis[b-1] >= axis[a] else -2)
                for a, b in zip(edges, edges[1:])]

    def source_slice(first, last, direction, offset):
        end = last + offset + (1 if direction > 0 else -1)
        return slice(first + offset, end if end >= 0 else None, direction)

    if center_only:
        # Reflect coordinate vectors, not the complete four-plane mosaic.
        # Multiplication by two maps plane coordinates back to Bayer indices;
        # each channel selects its original RGGB offset. A synchronous ONNX
        # session consumes one contiguous tile, so reuse the same allocation.
        rows = 2 * np.pad(np.arange(h//2, dtype=np.intp), pad(h), mode="reflect")
        columns = 2 * np.pad(np.arange(w//2, dtype=np.intp), pad(w), mode="reflect")
        y_spans = [spans(rows[y//2:y//2+512]) for y in range(0, h, stride)]
        x_spans = [spans(columns[x//2:x//2+512]) for x in range(0, w, stride)]
        tile = np.empty((1, 4, 512, 512), dtype=raw.dtype)
        rgb = np.empty((h, w, 3), np.float32)
    else:
        # Keep the original padded cosine blends for regression comparisons.
        packed = raw.reshape(h//2, 2, w//2, 2).transpose(1, 3, 0, 2).reshape(4, h//2, w//2)
        tiles = np.pad(packed, [(0, 0), pad(h), pad(w)], mode="reflect")
        rgb = np.zeros((tiles.shape[1]*2, tiles.shape[2]*2, 3), np.float32)
        weight = np.zeros(rgb.shape[:2], np.float32)
        ramp = np.sin(np.linspace(0, np.pi/2, overlap, dtype=np.float32))**2
        axis = np.ones(1024, np.float32)
        axis[:overlap], axis[-overlap:] = ramp, ramp[::-1]
        window = np.outer(axis, axis)
    key = session.get_inputs()[0].name
    elapsed = 0
    count = 0
    total = ((h + stride - 1) // stride) * ((w + stride - 1) // stride)
    if report is not None:
        report(0, total)
    for y in range(0, h, stride):
        for x in range(0, w, stride):
            if center_only:
                row = rows[y//2:y//2+512]
                col = columns[x//2:x//2+512]
                ys, xs = y_spans[y//stride], x_spans[x//stride]
                for plane, (dy, dx) in enumerate(((0, 0), (0, 1), (1, 0), (1, 1))):
                    if ys is not None and xs is not None:
                        for yr, y0, y1, yd in ys:
                            sy = source_slice(y0, y1, yd, dy)
                            for xr, x0, x1, xd in xs:
                                sx = source_slice(x0, x1, xd, dx)
                                tile[0, plane, yr, xr] = raw[sy, sx]
                    else:
                        tile[0, plane] = raw[row[:, None] + dy, col + dx]
            else:
                tile = np.ascontiguousarray(tiles[None, :, y//2:y//2+512, x//2:x//2+512])
            start = perf_counter()
            out = session.run(None, {key: tile})[0][0].transpose(1, 2, 0)
            elapsed += perf_counter() - start
            count += 1
            if tile_gain:
                anchor = tile.mean(dtype=np.float64)
                pred = (out.mean(dtype=np.float64)*3+out[:,:,1].mean(dtype=np.float64))/4
                if not np.isfinite(pred) or abs(pred)<1e-12 or not np.isfinite(out).all():
                    raise ValueError("invalid tile gain")
                out *= anchor/pred
            if center_only:
                # Discard predictions affected by the tile boundary. Copy each
                # output exactly once, including short right/bottom tiles.
                rh, rw = min(stride, h-y), min(stride, w-x)
                rgb[y:y+rh, x:x+rw] = out[halo:halo+rh, halo:halo+rw]
            else:
                rgb[y:y+1024, x:x+1024] += out * window[:, :, None]
                weight[y:y+1024, x:x+1024] += window
            if report is not None:
                report(count, total)
    if not center_only:
        roi = np.s_[halo:h+halo, halo:w+halo]
        rgb = rgb[roi]
        rgb /= weight[roi][:, :, None]
    # Match the R:G:B sampling ratio in the Bayer input, once per frame.
    mean = (rgb.mean(dtype=np.float64)*3 + rgb[:, :, 1].mean(dtype=np.float64))/4
    if not np.isfinite(mean) or abs(mean) < 1e-12 or (mean < 0 and not allow_signed_gain) or not np.isfinite(rgb).all():
        raise ValueError("invalid model output")
    gain = raw.mean(dtype=np.float64) / mean
    rgb *= gain
    return rgb, dict(width=w, height=h, tiles=count, gain=gain, inference_s=elapsed)


def main():
    p = argparse.ArgumentParser()
    p.add_argument("model", type=Path)
    p.add_argument("output", type=Path)
    p.add_argument("inputs", type=Path, nargs="+")
    p.add_argument("--exe", default="target/release/examples/z30-denoise.exe")
    p.add_argument("--noise-seed", type=int, help="inject synthetic noise into decoded samples only")
    p.add_argument("--cpu", action="store_true")
    p.add_argument("--overlap", type=int, choices=[64, 128, 384, 448], default=384)
    p.add_argument("--tile-gain", action="store_true", help="experimental source-derived per-tile gain")
    p.add_argument("--check-tiles", action="store_true",
                   help="compare each reconstructed frame with the 448px overlap grid")
    a = p.parse_args()
    if a.check_tiles and a.overlap == 448:
        p.error("validation requires two different grids")
    model_sha = digest(a.model)
    if model_sha not in ALLOWED_LAB_MODELS:
        raise ValueError("unexpected model digest")
    provider = "CPUExecutionProvider" if a.cpu else "CUDAExecutionProvider"
    options = {} if a.cpu else {"cudnn_conv_algo_search": "HEURISTIC"}
    session = ort.InferenceSession(str(a.model), providers=[(provider, options)])
    session.disable_fallback()
    if session.get_providers()[0] != provider:
        raise RuntimeError(f"{provider} unavailable")
    print(provider, ort.__version__)
    for src in a.inputs:
        sha = digest(src)
        folder = a.output / src.stem
        folder.mkdir(parents=True, exist_ok=False)
        seed = None if a.noise_seed is None else (a.noise_seed ^ int(sha[:16], 16)) % (1 << 64)
        suffix = "" if seed is None else f"-noisy-{seed}"
        start = perf_counter()
        subprocess.run([a.exe, "prepare"+suffix, src, folder], check=True)
        t = perf_counter()
        rgb, info = restore(session, folder/"sensor.bin", a.overlap, model_sha != SHA256, a.tile_gain)
        info.update(restore_s=perf_counter()-t, overlap=a.overlap, source_sha256=sha,
                    model_sha256=model_sha, model_name=ALLOWED_LAB_MODELS[model_sha], tile_gain=a.tile_gain, provider=provider, runtime=ort.__version__)
        if seed is not None:
            info.update(noise_seed=str(seed), noise_model="sigma² = signal/1024 + 0.002²")
        if a.check_tiles:
            check_start = perf_counter()
            other, ref = restore(session, folder/"sensor.bin", 448, model_sha != SHA256, a.tile_gain)
            np.subtract(other, rgb, out=other)
            np.abs(other, out=other)
            info.update(check_overlap=448, check_tiles=ref["tiles"],
                        max_delta=float(other.max()), different_channels=int(np.count_nonzero(other)),
                        check_s=perf_counter()-check_start)
            print(src.stem, "max delta", info["max_delta"], "changed", info["different_channels"])
            del other
        with (folder/"camera.bin").open("xb") as f:
            np.ascontiguousarray(rgb, dtype="<f4").tofile(f)
        del rgb
        subprocess.run([a.exe, "finish"+suffix, src, folder], check=True)
        info.update(comparison_s=perf_counter()-start-info.get("check_s", 0))
        if digest(src) != sha:
            raise RuntimeError("input changed")
        (folder/"metrics.json").write_text(json.dumps(info, indent=2))
        for name in ("camera.bin", "sensor.bin"):
            (folder/name).unlink()
        print(src.stem, info["tiles"], info["inference_s"], info["restore_s"], info["comparison_s"])


if __name__ == "__main__":
    main()
