# R63 exact local-tone channel lookup

The display-referred shadow/highlight/brightness/dynamic-tone curve now evaluates all 65,536 possible encoded 16-bit per-channel inputs once, for images of at least 1,048,576 pixels where this curve is active. The continuous luminance value still uses the original scalar polynomial; the per-channel lookup is exact, not interpolated. Each render needs a temporary 256 KiB table, with no persistent cache. The other adjustments and neutral/small-image path remain scalar.

Measured in release mode on the same Windows machine, with 12 alternating pairs per group after warm-up and identical authored exposure, contrast, shadows, highlights, color boost and dynamic-tone:

| Source and size | Scalar median | Lookup median | Change |
|---|---:|---:|---:|
| Real Z30 JPEG 5568 × 3712 | 135.327 ms | 130.806 ms | -3.34% |
| Real Z30 RAW preview 1856 × 1238 | 12.159 ms | 11.454 ms | -5.80% |
| Real Z30 RAW preview 1238 × 1856 | 19.917 ms | 19.048 ms | -4.36% |

All output RGB16 hashes agreed for every repeated frame within each group. The three original copied-file hashes remained unchanged. Tests cover four representative tonal/negative/monochrome/look recipes, every possible channel value at bit precision, end-to-end rendered pixel equality, neutral/small-image paths, and existing independent scalar reference. The lookup is shared Rust code; the measurements above are Windows-only, not a claim about ARM or mobile throughput.
