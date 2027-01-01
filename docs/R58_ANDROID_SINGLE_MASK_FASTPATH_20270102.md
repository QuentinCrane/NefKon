# R58 Android single-candidate mask fast path

January 2, 2027. Android version 1.4.9 (20).

- The exact single accepted DETR query uses its output alpha directly rather than allocating the full frame competition buffers. The implementation preserves threshold, discarded-count, source dimensions, classification and the normalized image/alpha convention. Multiple queries follow the existing shared visitor and competition algorithm.
- Alternating warmed host JVM comparison, single-query: median 4.584 to 2.797 ms (-39.0%), measured Java thread allocation 2,880,368 to 519,104 bytes (-2,361,264 bytes; -82.0%). Multi-query median changes -1.3% to +1.1%, allocation unchanged. These are host postprocessing-only figures, not phone inference timing.
- Five synthetic comparisons and eight saved real model-output tensors (previous actual CPU and CUDA DETR runs on four images) match full mask bytes and all metadata/discard counts. The tests include boundary cases and malformed outputs. The real tensor regression is enabled with NEFKON_MASK_TENSOR_ROOT pointing to the locally held fixture folder; the files are not shipped or tracked.
- Final actual Gradle JVM: 88 tests passed, 0 failed/errors/skipped; lint 0 errors/43 existing warnings. Both native ABI libraries are present, eight ELF files meet 16 KiB PT_LOAD alignment, APK zipalign verified, and debug v2 signer unchanged. No model weights, SDK, photo, key or duplicate entry is shipped. AndroidTest APK compiled. No connected Android device, therefore no phone runtime/latency/energy claim.

APK: artifacts/android/local/NefKon-1.4.9-r58-single-mask-fastpath-debug.apk
100,690,313 bytes; SHA256 B3983CEE21211E9263690289C2648BB9C5F79FCC2EB904D1BDD3344FEA0E3F1F
Local evidence: target/r58-android-verification, including full single-query benchmark, Gradle, lint, signing, ELF and ZIP audit.
