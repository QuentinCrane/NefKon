# r30 Cross-platform performance (2026-12-31)

Source revision: de781a4916dfabf556c9aa01859eb6c3b38ad2331bfad21b0467a5736409f538.
Rollback: r29b / 9b695fd. Local main, MacOS and android share the r30 code; no remote push. Existing user working-tree edits were not included.

## Shared rendering performance
The linear/smooth 16-bit curve lookup tables were previously built twice in a non-neutral RAW render (including once merely to check if the table exists). r30 uses a pure predicate and a one-entry, immutable, bit-exact recipe-keyed cache (~384 KiB retained). Exposure, WB and unrelated changes reuse tables; changes to curve nodes, levels, endpoints or spline mode invalidate. Concurrent renders own independent Arc references. No transfer curve or interpolation arithmetic was changed.

Physical Windows, actual Z30 sample DSC_4301.NEF (SHA-256 580DFCB154B86B364BB63CC5F07EF719B91BC6753A799A95EEE23AFB7C86B6FC). Release benchmark curve-perf, three runs at each requested preview edge, 30 timed frames after one warm-up, exposure and warmth changing while curves remain constant; median of run p50/p95 (ms):

| Requested edge | Curve | Before p50 | After p50 | Before p95 | After p95 |
|---|---|---:|---:|---:|---:|
| 1280 | linear | 7.511 | 5.669 | 8.057 | 5.917 |
| 1280 | smooth | 20.540 | 5.463 | 20.997 | 6.351 |
| 2048 | linear | 7.372 | 5.811 | 7.729 | 6.352 |
| 2048 | smooth | 20.373 | 5.712 | 20.989 | 6.281 |

All 4 output-sequence SHA-256 values match in every before/after run, including warm-up. Scope: already-prepared RAW render, not decode, startup, GPU scanout, full-app frame time or measured device power. Reproduce with cargo run --release -p nefkon-core --example curve-perf -- samples/DSC_4301.NEF 1280 (or 2048). Raw individual timings and output hashes are in target/Open-Denoise-Benchmark/Performance-20261231-r30/curve-runs.csv.

Android embedded/raster opaque sRGB RGB8 and RGB16 can now convert directly into locked destination bitmap rows, eliminating the RGBA staging buffer (e.g. 24 MiB for 3072x2048). Non-sRGB/other color formats retain color-aware conversion. Dimensions and stride validated; shared row conversion has host tests for exact quantization and padding. No loss of color precision or reduced preview dimensions.

## QA
- Windows workspace Release: 414 passed, 0 failed, 48 default ignored. Exact curve-key reuse, changed fields and concurrent renders tested.
- New unified package: single SDK-free candidate; real isolated old r29b install/upgrade and exact binary payload, independent and native full RGB16 RAW, compatible user-selected SDK EXE/ZIP, deletion of ZIP input, traversal/fingerprint/tamper rejection, two consecutive upgrades and restart preserving configuration, uninstall preserving configuration, user registry and source original hash. ALL_UNIFIED_SYSTEM_PASS. Script contains an older r28c log label although the actual OldSetup input was Unified-r29b. System checksums/log preserved; generated temporary TIFFs and copied RAW discarded after hash checks.
- Android: 21 JVM tests passed, lintDebug and assembleDebug successful; APK v2 debug signing, same signer as previous r27 debug; package io.github.quentincrane.nefkon.debug, version 1.3.2/code 10; arm64-v8a/x86_64, each four ELF LOAD segments >= 16 KiB, zipalign verified. No ADB-connected phone, no device installation and no device FPS/power measurements.
- Mac: Apple Silicon workspace/all-targets cross cargo check on Windows passed; physical Mac offline, actual link, packaging, native Metal performance and GUI not verified. Existing Mac packages preserved; no fake new APP/PKG.

## Artifacts
- artifacts/windows/Unified-r30/NefKon-1.0.0-windows-x64-setup.exe, 11396096 bytes, SHA256 5A42A52DFD330E21AA32D9C8261059648028A0783B5803236D21DCC6B0C72422
- artifacts/windows/Unified-r30/NefKon-1.0.0-windows-x64-portable.zip, 16406637 bytes, SHA256 47B545584E94804014A49575FD02F4E771E8E79FD472365D932D3778AFD34169
- artifacts/windows/Unified-r30/corresponding-source/NefKon-windows-corresponding-source-candidate.zip, 2203161 bytes, SHA256 4F596371C72046BC3E0DCD34CBF3EB4C8B83F4C1D5335843D325AA54015689B7 (181 source files, 270 dependencies, license inventory).
- artifacts/android/local/NefKon-1.3.2-r30-debug.apk, 57775193 bytes, SHA256 7ABF4399690AE25A030F6B658D0E775D4F863657B046C700E2F9FB884F6CCDE9.

## Cleanup
This round's dedicated Windows, Android, Mac cross-check and old Android build-generated/intermediates/kotlin directories plus verified system test temporary files removed. Total logical removed 3,908,918,974 bytes (approx 3.64 GiB). The two measured E-drive deletion batches freed 3,156,385,792 bytes (approx 2.94 GiB) excluding Mac cache (676,585,022 logical bytes, cleaned separately while builds ran). Formal outputs retained and hashes checked across cleanup; old Android APKs/reports/debug symbols, previous installer rollback points, SDK/runtime sources, original RAWs and unique research evidence were not removed. Detailed CSV/JSON and test evidence are under target/Open-Denoise-Benchmark/Performance-20261231-r30. No production signing or public release.
