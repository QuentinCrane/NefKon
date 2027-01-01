# Android r47 — non-destructive manual masks

The mobile editor now creates or edits the same desktop mask stack (4 layers, 32 ordered components). Open Local adjustments → Manual mask, or select a layer and add a combined component. Available shapes are linear gradient, radial gradient, one brush segment, and luminance range. Draw geometry on an EXIF-forward reference frame or enter normalized coordinates. Radius, feather, flow and luminance bounds remain editable. Add, subtract and intersect retain component order. Component editing and removal preserve unrelated layers, raster references and historical assets. A dialog commits only on Apply; Cancel does not change the recipe. No new model, SDK, runtime dependency, or native API was added.

## Validation

- Android 1.4.2 (versionCode 13), existing debug app identity and signing certificate retained. Gradle debug build, 63 JVM tests, zero failures/skips, and Lint 0 errors / 43 existing warnings.
- New tests verify geometry bounds, letterboxing/oriented source coordinates, ordered combination operations, layer/component capacity, removal, raster preservation, and canonical recipe roundtrips. Optional actual interop emits a four-component recipe for Rust decoding.
- Existing r46 Rust executable decoded all four Android-generated shapes and two local exposure adjustments. A copied Nikon Z30 RAW rendered in full 5568×3712 using that recipe and a neutral-strength counterpart; 5,042 of 5,046 sampled JPEG RGB pixels differed, with mean absolute per-channel difference 8.66/255. This checks actual effect rather than algorithm equivalence; the RAW hash stayed unchanged.
- Native source inputs unchanged, native build was up to date; all eight APK ELF payloads match previously 16-KiB-validated r46 by SHA256. APK zipalign 16-KiB check and debug signing verification passed. The APK does not include model weights or Nikon SDK.
- No attached Android device: gesture feel, rotation, physical phone/tablet performance, on-device inference and upgrade installation remain unverified.

## Remaining parity work

Color range creation, continuous multi-segment brush interaction, exact composited-mask overlay previews and point-selected 1:1 before/after remain future mobile additions. The current guide indicates geometry, not the exact composite alpha. Mobile on-device RAW/noise reduction is available; desktop AI denoise modes and parameters are preserved across exchange but their heavy models are not executed on Android. The optional smart segmentation model remains separate and user-selected. Neither desktop SDK availability nor desktop GPU performance is implied on mobile.
