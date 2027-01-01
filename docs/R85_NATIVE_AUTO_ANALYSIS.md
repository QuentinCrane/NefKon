# R85 exact native-depth Auto analysis

Product commit: 689b5d895af754926a860d2caeeefa81b9bc532cb3296f623d7c13362c864472.

Auto analysis for ordinary RGB photos previously resized a large decoded working-space raster with the serial general image-crate thumbnail path. Use the existing exact bounded parallel box sampler shared with model-input reduction, preserving native RGB8 or RGB16 precision; normalized sRGB only, other layouts/gamut and cancellation retain the existing safe behavior. RAW/SDK engines, final export and all authored Auto parameters are unchanged. Smart-mask RGB8 quantization order remains exactly the same.

## Actual Windows host analysis
Real 5568x3712 JPEG and 5568x3712 RGB16 TIFF, 15 measured alternating pairs per size after two warmup pairs, same source and analysis settings. Final repeat of strict benchmark:
|Source / edge|resize old -> new (ms)|analysis incl adjust/recommend p50|p95|
|---|---:|---:|---:|
|JPEG 512|29.700 -> 1.421|31.462 -> 3.208|32.083 -> 3.515|
|JPEG 1280|57.979 -> 2.021|61.210 -> 5.200|62.305 -> 5.727|
|TIFF 512|30.950 -> 2.105|32.776 -> 3.940|33.055 -> 4.111|
|TIFF 1280|59.066 -> 2.551|61.153 -> 4.614|62.102 -> 6.164|
Each old/new native reduction, analysis RGB16, all recommendation values, and actual model input RGB8 are exact. Source SHA unchanged. These are bounded, decoded-image analysis stages, not cold decode or end-to-end UI latency.

## Actual product interaction
Three alternating old/new process pairs, four actual Auto button clicks per process (24 total), reuse=true for every request. All six saved TOML files identical SHA C1CE2441B66C487AC9D700C5990C63EF90EFB34D41C2637B2C1EEFDC5F640877 and each successive click remains absolute. Measured remaining nine per binary after first clicks, observed worker p50 53.2 -> 10.5 ms, concurrent Android build means observational rather than strict benchmark. Original file SHA unchanged. Actual old/new CLI render of the saved recipe, 512x341 sRGB TIFF16, complete file SHA 149B22C27E7531D6CA81B9ED182846FCDA69D3E2E0C0776DAA426561D5EB2056. Default animation-phase screenshots vary; with application-only reduced-motion diagnostic enabled, old/new and old/old same saved photo canvas ROI are each pixel-identical. No OS setting changed.

Full default workspace 564 passed, 0 failed, 74 ignored (new local benchmark); strict Clippy passed. Expanded real worker raster regression covers both small and large input, confirms original exact recommendation and stale cancellation. Existing exact smart-mask sample tests extend to native depth. Shared desktop source only; Android/core format unchanged; real Mac offline and not claimed. No proprietary SDK/model/photo in portable.

Archive: artifacts/windows/Unified-r85/NefKon-1.0.0-windows-x64-portable.zip; SHA256 341DF1B3000614393841E87AFC7EEFD4FAD2C9E9962EFC9741F3B117DA4E11EA; 17589078 bytes; all members and real extracted app verified.
