# R80: Exact native-precision smart-mask source reduction

Product commit 982789733a5d2a08a8708328707c6468e5b724d7db400af1f1999dc9ebcaa843.

Large ordinary RGB8/RGB16 working-sRGB photos now use the existing exact box boundaries with parallel native-sample accumulation and direct RGB8 output. RGB8 rounds its native samples before output; RGB16 rounds before eight-bit quantization. Upsampling, unusual color metadata, unsupported image layouts and non-eligible dimensions retain the established image crate path. Actual cancellation is checked through the row processing and before fallback. The RAW input path, native resolution, model, weights, output proof, alpha, and recipe formats are unchanged.

Actual copied 5568x3712 Z30 JPEG and 16-bit TIFF, 30 alternating measured pairs after 4 warmups. Identical RGB8 768x512 image bytes per pair, source hashes unchanged:
- JPEG native 8-bit: reduction stage median 38.853 to 1.612ms, p95 41.067 to 1.951ms.
- TIFF native 16-bit: reduction stage median 40.293 to 2.075ms, p95 41.045 to 2.260ms.

Actual production inference on the same large JPEG and configured local pinned model, three cold and six hot requests per version/backend. All 18 category, instance, confidence, coverage and whole-alpha fingerprints per backend were identical. Six objects/regions each. Sequential warmed medians:
- CUDA complete source preparation 93.944 to 57.3615ms, complete host call 306.7985 to 283.706ms.
- CPU complete source preparation 96.22 to 57.1035ms, complete host call 1559.5795 to 1525.1835ms.
The isolated source reduction stage is the much larger speedup, not total inference, and model execution and result quality were not changed.

Actual Windows interface: cancelled cold large JPEG CUDA recognition, got acknowledgment and no persisted mask asset, then retried successfully and saw six regions. Real source hash preserved and normal close. Full release workspace 561 passed, 0 failed, 73 ignored; all-target strict Clippy passed. Shared desktop implementation was not physically tested on Mac. Android source was not changed.
