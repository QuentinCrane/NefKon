# Android r45: smart-mask postprocess efficiency

Base: c683079 (r44 desktop and shared core). Android-only update, version 1.4.1/code 12.

- Preserve sparse COCO labels, score thresholds, strict winner tie-breaking, soft alpha rounding, scene merging and classification order. Compute each sigmoid/bilinear query map once. Accumulate support in the winner pass; retain a single unsigned alpha byte per model pixel; count and scatter winners only once. Allocate output planes only for accepted queries and share one plane among accepted scene queries of the same category (their winning pixels are disjoint). Cancellation remains checked in all image scans; no partial result is returned.
- Frozen r44 scalar oracle and four exact SHA-256 fixtures in `SmartMaskCompetitionRegressionTest`: 8×8/2, 137×89/5, 768×512/12, 512×768/24. All labels, confidence bits, query lists, dimensions, order and alpha bytes match the old implementation. New cancellation test. Opt-in JVM timing with `NEFKON_MASK_BENCHMARK=1` (six warmups, seven alternating old/new rounds; timing excludes SHA checks).

| Model raster / candidate count | JVM old median | JVM new median | Change |
|---|---:|---:|---:|
| 8×8 / 2 | 0.5962 ms | 0.5933 ms | -0.5% |
| 137×89 / 5 | 3.3068 ms | 2.8291 ms | -14.4% |
| 768×512 / 12 | 55.2491 ms | 26.5311 ms | -52.0% |
| 512×768 / 24 | 914.2633 ms | 452.1451 ms | -50.5% |

These are host JVM synthetic postprocessing diagnostics, not Android-device inference, latency or battery measurements. ONNX model, size/hash, inference provider and semantic policy remain unchanged. APK remains SDK/model-weight-free; user installs their own pinned DETR model. Real device/physical touch verification requires an attached device.
