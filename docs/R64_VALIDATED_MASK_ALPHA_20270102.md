# R64 – exact validated mask alpha traversal

Internal alpha-plane traversal starts from valid normalized image coordinates, validated mask geometry, verified raster assets, and u16 working colors. It can therefore reuse the same alpha math without repeating the public arbitrary-input checks for every source pixel. For geometry-only and semantic raster masks, source RGB is not needed; avoid loading and converting three channels merely to discard them. Color/luminance-range and mixed layers still use their actual working color. The public MaskSampler.weight API keeps all existing validation and the blending order is unchanged.

On an Intel Core Ultra 7 155H, two independent real 5568×3712 JPEG sources, seven mask stacks, five alternated measured pairs per full and 768-edge thumbnail plane after warm-up:

- Linear/radial/brush full alpha: 13.5–18.7% faster. Thumbnail alpha: 13.3–21.1% faster.
- Synthetic probability-raster full alpha: 41.140 → 35.828 ms and 40.470 → 33.680 ms (12.9–16.8% faster). Thumbnail: 37.369 → 34.251 ms and 36.428 → 32.555 ms (8.3–10.6% faster).
- Color, luminance and mixed stack measurements were smaller. One luminance thumbnail measurement was 3.5% slower; the second source was 1.1% faster. This is not a universal timing guarantee.

Every one of the 28 old/new full/thumbnail alpha groups had identical 16-bit output hashes; the original source files remained byte-identical. Unit coverage includes all shape kinds, ordered combine/inversion, real source-color dependence, invalid public floating input, odd and thin images and multiple thumbnail edges. The probability plane used to verify semantic raster sampling was generated locally, not inferred by an AI model; this measures rendering the mask, not model inference speed. No new recipe fields, model assets or platform dependencies.
