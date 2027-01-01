# R69 Android owned full-raster delivery and detail crop (2027-01-02)

Android 1.4.20 (31), shared core a0e4d550 unchanged. A newly decoded, one-use JPEG/TIFF source in full export and the native detail window previously cloned all pixels to call the cached-preview renderer. Ownership now moves directly into the existing full renderer; borrowed cached previews and RAW rendering/status ordering remain as before. For neutral independent effective sRGB RGB8/RGB16 only, detail computes the same 1280-pixel region before RGB16 conversion. Other content/edits/color spaces use the established full owned renderer and crop afterward. Invalid records reject, pre/post cancellation retained; P3 conversion still occurs after the region is built. No model, license, schema or pixel math changed.

Actual 5568×3712 JPEG fixture SHA 8AE2BF5AE1D35C4A4FA59F85B397EAF2C910D65735F83ACAD380D31FBBB0A6F3, same production Rust core host rlib and exact candidate functions (compared after rustfmt), 3 alternating paired isolated processes per group. All six groups exact full RGB16 SHA and CICP/dimensions. Timings below are median render/crop after decode on Windows host, not Android device or full end-to-end; process peak working set (MiB) includes decode. RGB16 variant is same JPEG converted before timing, not real camera TIFF.

| Case | Before→after ms | Peak working set MiB |
|---|---:|---:|
| Edited full export, RGB8 | 134.67→122.41 | 242.4→183.3 |
| Edited full export, RGB16 | 122.25→96.86 | 246.8→183.2 |
| Neutral detail center, RGB8 | 42.65→6.22 | 242.5→79.1 |
| Neutral detail center, RGB16 | 30.11→6.46 | 242.4→183.2 |
| Neutral detail edge, RGB8 | 42.76→6.41 | 242.4→79.1 |
| Edited detail, RGB8 | 140.51→130.85 | 242.4→183.3 |

Actual production module host tests 3/3 passed: center/edge/invalid packed coordinate, small/portrait/landscape RGB8/16, edited/rotated freehand/B&W/bypass, nonsRGB metadata, RGBA/luma fallback, pre/post cancellation and invalid bypass recipe. Full offline Android dual-ABI assembleDebug, assembleDebugAndroidTest, lintDebug successful; fresh testDebugUnitTest --rerun 130 passed, 0 fail/error/skipped. Lint 0 errors/42 warnings. Synthetic optional Android JNI export/detail/cancel probe built but not run: no connected Android physical/emulated device.

APK artifacts/android/local/NefKon-1.4.20-r69-owned-raster-debug.apk 101247373 B SHA 4F1ED2DE8443308231645A1D212B210CBCF6062A7B1D8CB2BEF519495F6BAB33; 132 members, 8 ELF minimum PT_LOAD alignment 16KiB, zipalign and debug v2 signer verified, no model weights/SDK/keys/photos. Stripped ARM64 SHA 67860E1940096A7332B3C5E8874AB61EAB2F0AD3C800854838CAA991AFF85DF8 and x86-64 SHA 4B07FDA1657663232B9D7BC744C0CF4E4EEBB320BC6CCACA01815913DAB073DA. Test APK SHA 1F4F01609FE843099CDB05401C742D7F1A68A5DF32C61D026C006D5E241A231A. Evidence target/r69-android-verification/host-ab.json, test.log, final-evidence, build logs.
