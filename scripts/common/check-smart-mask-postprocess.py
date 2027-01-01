#!/usr/bin/env python3
"""Deterministic, model-free regression for the DETR mask postprocessor.

Run with the application's configured AI Python environment:
    python scripts/common/check-smart-mask-postprocess.py
No model is read, no ONNX session is created, and no photo is accessed.
"""
from pathlib import Path
import importlib.util
import math
import sys
import json
import os

# Importing this test must not write caches into the checked-out source tree.
sys.dont_write_bytecode = True

import numpy as np
from PIL import Image


def load_worker():
    """Locate the repository from this script (scripts/common or target copy)."""
    for root in Path(__file__).resolve().parents:
        path = root / "apps/desktop/src/smart_mask_worker.py"
        if path.is_file():
            spec = importlib.util.spec_from_file_location("nefkon_mask_worker", path)
            worker = importlib.util.module_from_spec(spec)
            spec.loader.exec_module(worker)
            return worker
    raise RuntimeError("cannot find the NefKon smart mask worker")


WORKER = load_worker()


def reference_prob(mask, w, h):
    """Original two-pass interpolation, retained as independent oracle."""
    probability = 1.0 / (1.0 + np.exp(-np.clip(mask, -88, 88)))
    return np.asarray(
        Image.fromarray(probability.astype(np.float32), mode="F").resize(
            (w, h), Image.Resampling.BILINEAR
        ),
        np.float32,
    )


def reference_select(logits, masks, w, h, threshold):
    """Original full-tensor DETR selection, without compact-row optimization."""
    shifted = logits[0] - logits[0].max(-1, keepdims=True)
    exponential = np.exp(shifted)
    probabilities = exponential / exponential.sum(-1, keepdims=True)
    labels, scores = probabilities.argmax(-1), probabilities.max(-1)
    candidates = [
        i for i, (category, score) in enumerate(zip(labels, scores))
        if score > threshold and int(category) in WORKER.CATEGORIES
    ]
    best = np.zeros((h, w), np.float32)
    winner = np.full((h, w), -1, np.int16)
    for i in candidates:
        weighted = reference_prob(masks[0, i], w, h) * scores[i]
        better = weighted > best
        best[better] = weighted[better]
        winner[better] = i
    stuff, objects, discarded = {}, [], []
    for i in candidates:
        category = int(labels[i])
        probability = reference_prob(masks[0, i], w, h)
        raw_region = winner == i
        support = int((probability * scores[i] >= 0.5).sum())
        won = int(raw_region.sum())
        region = raw_region & (probability > 0.5)
        if not won or not support or won / support <= 0.8 or not region.any():
            discarded.append(dict(query=i, category_id=category, support=support, won=won))
            continue
        alpha = np.where(
            region,
            np.rint(np.clip((probability - 0.5) * 2.0, 0.0, 1.0) * 255.0),
            0.0,
        ).astype(np.uint8)
        if not alpha.any():
            continue
        item = dict(
            category_id=category, name=WORKER.CATEGORIES[category],
            isthing=category <= 90,
            instance_index=i if category <= 90 else None,
            confidence=float(scores[i]), queries=[i],
        )
        if category <= 90:
            objects.append((item, alpha))
        elif category not in stuff:
            stuff[category] = item, alpha
        else:
            prior, prior_alpha = stuff[category]
            prior["queries"].append(i)
            prior["confidence"] = max(prior["confidence"], float(scores[i]))
            np.maximum(prior_alpha, alpha, out=prior_alpha)
    ordered = objects + [stuff[key] for key in sorted(stuff)]
    ordered.sort(key=lambda item: (
        item[0]["isthing"], item[0]["category_id"],
        item[0]["instance_index"] if item[0]["instance_index"] is not None else -1,
    ))
    return ordered, discarded


def fixture(n, w, h, seed=42):
    """Sparse original query IDs, separated soft shapes, merged stuff classes."""
    rng = np.random.default_rng(seed)
    hh, ww = (h + 3) // 4, (w + 3) // 4
    logits = np.full((1, 100, 251), -10, np.float32)
    logits[:, :, 250] = 12  # no-object for inactive queries
    ids = np.sort(rng.choice(np.arange(1, 100), n, replace=False))
    masks = rng.normal(-4, 0.45, (1, 100, hh, ww)).astype(np.float32)
    nx = max(1, math.ceil(math.sqrt(n * w / h)))
    ny = max(1, math.ceil(n / nx))
    categories = [1, 187, 193, 184, 2, 187, 3, 155, 192, 74, 184, 77]
    for j, query in enumerate(ids):
        logits[0, query, 250] = -10
        logits[0, query, categories[j % len(categories)]] = 12
        row, col = divmod(j, nx)
        y0, y1 = row * hh // ny, (row + 1) * hh // ny
        x0, x1 = col * ww // nx, (col + 1) * ww // nx
        masks[0, query, y0:y1, x0:x1] = rng.normal(3.25, 0.65, (y1-y0, x1-x0))
    # Query 0 is retained by the selected-query model even when no object is present.
    return logits, masks, np.r_[np.int64(0), ids.astype(np.int64)]


def compare(expected, actual, label):
    a, ad = expected
    b, bd = actual
    assert ad == bd, f"{label}: discarded queries differ"
    assert len(a) == len(b), f"{label}: result count differs"
    for (ma, aa), (mb, ab) in zip(a, b):
        assert ma == mb, f"{label}: metadata differs"
        assert aa.dtype == ab.dtype and aa.shape == ab.shape, f"{label}: mask type/shape differs"
        assert aa.tobytes() == ab.tobytes(), f"{label}: mask bytes differ"


def check_both(logits, masks, ids, w, h, label, threshold=0.5):
    expected = reference_select(logits, masks, w, h, threshold)
    full = WORKER.select_masks(logits, masks, w, h, threshold, lambda: None)
    compact = WORKER.select_masks(
        logits, masks[:, ids], w, h, threshold, lambda: None, query_ids=ids,
    )
    compare(expected, full, label + "/full")
    compare(expected, compact, label + "/compact")
    return expected


def reject(callback, label):
    try:
        callback()
    except RuntimeError:
        return
    raise AssertionError(f"{label}: invalid tensor was accepted")


def check_preprocessing():
    import tempfile
    # Exhaustive channel values and odd aspect ratios; both orientation and
    # bilinear resize match the previous HWC float path byte-for-byte.
    with tempfile.TemporaryDirectory() as tmp:
        path = Path(tmp) / "source.png"
        for width, height in ((256, 1), (1, 256), (767, 513), (31, 47), (768, 768)):
            data = np.arange(width * height * 3, dtype=np.uint32).astype(np.uint8).reshape(height, width, 3)
            Image.fromarray(data, "RGB").save(path)
            size, actual = WORKER.read_rgb_png(path, 512, 768)
            assert size == (width, height)
            with Image.open(path) as image:
                scale = min(512 / min(size), 768 / max(size))
                w, h = max(1, round(width * scale)), max(1, round(height * scale))
                scaled = np.asarray(image.resize((w, h), Image.Resampling.BILINEAR), np.float32) / 255.
                expected = np.ascontiguousarray(((scaled - WORKER.MEAN) / WORKER.STD).transpose(2, 0, 1)[None])
            assert actual.dtype == np.float32 and actual.flags.c_contiguous
            assert actual.shape == expected.shape and actual.tobytes() == expected.tobytes()
    print("PASS: five float32 CHW normalization byte-exact input cases.")


def main():
    check_preprocessing()
    cases = 0
    for w, h in ((768, 512), (512, 768)):
        for n in (0, 1, 3, 12, 30):
            check_both(*fixture(n, w, h, seed=42 + n), w, h, f"{w}x{h}/{n}")
            cases += 1
    for w, h in ((768, 512), (512, 768), (767, 511), (17, 19)):
        logits, masks, ids = fixture(3, w, h, seed=123)
        # Perfect tie: strict > resolves to earlier original query ID.
        masks[:, ids[2]] = masks[:, ids[1]]
        logits[:, ids[2]] = logits[:, ids[1]]
        check_both(logits, masks, ids, w, h, "equal-score-and-mask")
        # Supports below threshold, while competition still occurs.
        masks.fill(-0.01)
        check_both(logits, masks, ids, w, h, "zero-support")
        # Probabilities and alpha quantization near 0.5.
        masks.fill(np.float32(0.001))
        masks[:, ids[1], ::2, ::2] = np.float32(0.004)
        masks[:, ids[2], ::2, ::2] = np.float32(-0.004)
        masks[:, ids[3], ::2, ::2] = np.float32(0.005)
        check_both(logits, masks, ids, w, h, "tiny-soft-alpha")
        logits[0, ids[1]].fill(-100)
        logits[0, ids[1], [1, 250]] = 0  # exactly 0.5: excluded by strict >
        logits[0, ids[2]].fill(-100)
        logits[0, ids[2], 2], logits[0, ids[2], 250] = np.float32(0.00001), 0
        check_both(logits, masks, ids, w, h, "score-threshold")
        # Deliberately put two different query IDs in the same stuff category.
        logits, masks, ids = fixture(3, w, h, seed=132)
        logits[0, ids[1:3], 187] = 12
        logits[0, ids[1:3], 1] = -10
        check_both(logits, masks, ids, w, h, "merged-stuff")
        cases += 5
    for w, h in ((5, 1), (1, 5), (5, 2), (2, 5)):
        # Exact win/support == 0.8. Query 0 loses precisely one-fifth of pixels.
        logits = np.full((1, 100, 251), -10, np.float32)
        logits[:, :, 250] = 12
        logits[0, 0, 250], logits[0, 0, 1] = -10, 12
        logits[0, 1, 250], logits[0, 1, 2] = -10, 12
        masks = np.full((1, 100, (h + 3) // 4, (w + 3) // 4), -6, np.float32)
        masks[:, 0] = np.float32(np.log(0.85 / 0.15))
        p = np.array([0.90, 0.01])
        masks[0, 1].reshape(-1)[:] = np.log(p / (1-p)).astype(np.float32)
        expected = check_both(logits, masks, np.array([0, 1], np.int64), w, h, "overlap-boundary")
        assert any(d["query"] == 0 and d["won"] / d["support"] == 0.8 for d in expected[1])
        cases += 1
    for w, h in ((768, 512), (17, 19)):
        # Lone-query path: saturated negative probabilities, no support,
        # soft-alpha rounding and merged stuff category without competitors.
        logits, masks, ids = fixture(1, w, h, seed=117)
        for value in (-88, -0.001, 0.001, 0.005, 88):
            masks.fill(np.float32(value))
            check_both(logits, masks, ids, w, h, f"single-boundary/{value}")
            cases += 1
        logits[0, ids[1], 1], logits[0, ids[1], 187] = -10, 12
        check_both(logits, masks, ids, w, h, "single-stuff")
        cases += 1
    root = os.environ.get("NEFKON_MASK_TENSOR_ROOT")
    if root:
        # Optional local regression using earlier actual CPU/CUDA tensors.
        # Nothing is downloaded, and no ONNX session or source photo is opened.
        for group in ("cpu512-b", "cuda512-2g"):
            base = Path(root) / group
            metadata = json.loads((base / "benchmark.json").read_text(encoding="utf-8"))
            for item in metadata["results"]:
                name = Path(item["name"]).stem
                h, w = item["input_shape"][-2:]
                with np.load(base / name / "outputs.npz", allow_pickle=False) as arrays:
                    logits, masks = arrays["logits"], arrays["pred_masks"]
                    probabilities = WORKER.softmax(logits[0])
                    labels, scores = probabilities.argmax(-1), probabilities.max(-1)
                    for threshold in (.5, .95):
                        ids = np.unique(np.r_[0, np.where((scores > threshold) & (labels != 250))[0]]).astype(np.int64)
                        check_both(logits, masks, ids, w, h, f"actual/{group}/{name}/{threshold}", threshold)
                        cases += 1
    w, h = 768, 512
    logits, masks, ids = fixture(3, w, h)
    invalid = (
        (ids[:-1], masks[:, ids[:-1]], "missing-required-query"),
        (ids[::-1], masks[:, ids[::-1]], "reversed-query-ids"),
        (np.array([0, ids[1], ids[1]], np.int64), masks[:, [0, ids[1], ids[1]]], "duplicate-query-id"),
        (ids[1:], masks[:, ids[1:]], "missing-query-zero"),
        (ids.astype(np.int32), masks[:, ids], "wrong-index-dtype"),
        (ids.reshape(1,-1), masks[:, ids], "wrong-index-rank"),
        (np.r_[ids, 100].astype(np.int64), masks[:, np.r_[ids, 99]], "out-of-range-query-id"),
        (ids.copy(), masks[:, ids[:-1]], "row-count-mismatch"),
    )
    for bad_ids, bad_masks, label in invalid:
        reject(lambda: WORKER.select_masks(
            logits, bad_masks, w, h, 0.5, lambda: None, query_ids=bad_ids
        ), label)
    bad_masks = masks[:, ids].copy()
    bad_masks[0, 0, 0, 0] = np.nan
    reject(lambda: WORKER.select_masks(logits, bad_masks, w, h, 0.5, lambda: None, query_ids=ids), "nonfinite-mask")
    bad_logits = logits.copy()
    bad_logits[0, 0, 0] = np.inf
    reject(lambda: WORKER.select_masks(bad_logits, masks, w, h, 0.5, lambda: None), "nonfinite-logit")
    print(f"PASS: {cases} deterministic cases, full and compact mask bytes/metadata/discarded exact; {len(invalid)+2} malformed inputs rejected.")


if __name__ == "__main__":
    main()
