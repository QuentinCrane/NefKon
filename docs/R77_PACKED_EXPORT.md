# R77: Exact lower-memory 8-bit export

JPEG and TIFF8 consume the 16-bit rendered RGB image. Previously, quantization allocated a second full-size RGB8 image before freeing RGB16. The shared output pipeline now packs pairs of rounded 8-bit channels into the already-owned u16 allocation, always writing behind unread samples. A safe native-endian byte view is passed to the same JPEG and TIFF encoders. No unsafe code, additional dependency, quality/resolution change, metadata change, or TIFF16 change. Odd channel tails and excess backing allocation are handled explicitly.

A 5568x3712 16-bit image from an actual Z30 adjustment/export fixture was used in independent processes. Thirty-six JPEG outputs (old, borrowed read-only view, packed storage; quality 85 and 100, six counterbalanced repetitions each) were byte-identical per quality. Old vs packed median encode 460.091 -> 453.161 ms and 959.360 -> 952.468 ms; measured peak working set 191.55 -> 129.57 MB, sampled private peak 187.48 -> 125.35 MB. Packed storage eliminates the full 62,005,248-byte RGB8 intermediate and also works with TIFF. Borrowed view was slightly faster for JPEG only but not selected.

Actual shared output::encode_to comparison used the same release dependency configuration, original Z30 capture EXIF, sRGB profile and Chinese XMP text. Three alternating pairs per format, 18 complete files, all byte-identical per format, original source SHA unchanged:

| Format | median encode old -> new | peak working set old -> new | sampled private peak old -> new | exact output SHA256 |
| --- | --- | --- | --- | --- |
| JPEG q95 | 645.716 -> 644.401 ms | 191.92 -> 134.68 MB | 187.88 -> 125.76 MB | 1b0985ee742f53bab4307c59b5f274ecd93e71409f3be3b7a739ec029b227f42 |
| TIFF8 uncompressed | 50.555 -> 47.079 ms | 191.98 -> 134.68 MB | 187.89 -> 125.76 MB | a9261f30f9b25d8dda47d351cd9ab5a0861b1bf02e54226865a91cbf4b73977c |
| TIFF8 LZW + horizontal predictor | 825.718 -> 814.709 ms | 191.98 -> 134.71 MB | 187.88 -> 144.21 MB | e161d5ec6ac60924d9a8722091fd0c5f16d458f47c31466158dbf7a2d8c7871d |

These are host encoder-stage measurements, not camera develop, whole application, GPU memory, or phone energy measurements. The meaningful improvement is bounded peak allocation; timing changes are small. TIFF8 LZW still has its independent compressor/predictor working storage.

Release workspace 553 passed, 0 failed, 73 ignored. Strict Clippy passed after dropping a redundant test-only lifetime-ending call; both targeted tests reran and passed under the old/new matched standalone core profile. Exhaustive 65,536 quantization values, odd tails, oversized backing and original allocation identity are checked, alongside exact JPEG metadata and whole TIFF8 uncompressed/LZW byte equality.

Actual Windows GUI repeated the two-photo JPEG queued export (offline second input, restart/retry), 8-bit TIFF and 16-bit TIFF. All four final outputs had the exact previous R75 file SHA256; independent WIC read back Chinese title, two keywords, Nikon model, dimensions and bit depth. The editor read the TIFF's embedded XMP. Original copied RAW SHA values stayed unchanged. Shared optimization is applicable to desktop and Android output paths; physical Mac/Android timing is not claimed.

Product build revision: 48dbc318592740910dc6a9568a5139bb1901375c9704712b008eb4d8f71ab7c8.
