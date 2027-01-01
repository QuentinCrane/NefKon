# R59 Android exact preprocessing and hidden gallery entries

Android 1.4.10 (21), January 2, 2027.

- Three 256-entry Float lookup tables retain the exact scalar normalization formula and order. All values and full frames match raw Float bits; cancellation cadence and direct tensor allocation are unchanged. Alternating host JVM median, 31 runs after warm-up: 768x512 3.624 -> 1.191 ms (-67.1%); 683x512 3.136 -> 1.008 ms (-67.8%); 512x683 3.180 -> 1.305 ms (-59.0%). Preprocessing only, not on-phone total inference.
- Postprocess reads the supplied FloatBuffer's remaining window, including nonzero positions and sliced/direct/read-only buffers, without modifying callers' positions. Rejected queries still undergo finite checks. A separate direct array read candidate gave inconsistent speed and was dropped. Eight saved actual CPU/CUDA output fixtures and all original exact competitions passed.
- Automatic SAF folder scanning ignores child display names beginning with a dot before recursion, including hidden NEF files, .DS_Store and hidden directories. Explicit tree roots, already indexed recipe and version records, model/cache internals and known NefKon sidecar reads are not altered. No original files or data are deleted. Simulated SAF walk verifies ignored subtree versus visible dotted filenames.
- Pinned ORT output binding was rejected: sanctioned local test of the existing pinned DETR and official MIT Maven Java ORT 1.22.0 (SHA256 41BB3B51B6A2E489CD39F538D5A1C74E4333845AB1CCAD63E752B6F19EBEEE45) used synthetic 512x512 CPU input. Ordinary inference succeeded (1.227 s, 6.70 MB Java thread allocation), returned mask [1,100,128,128], but model metadata declares [-1,100,16,16]; ORT correctly rejects pinned outputs for shape mismatch. No model modification, no new provider, no pinned path shipped. Probe log and source retained locally, temporary desktop runtime not distributed.
- 92 JVM tests passed, zero failures/errors/skips; lint 0 errors/43 existing warnings. APK zipalign, all eight ELF 16 KiB PT_LOAD alignment, both ABIs, unchanged v2 debug signer and content audit passed. AndroidTest APK compiled, ADB lists no devices, no real handset latency claim.

APK artifacts/android/local/NefKon-1.4.10-r59-input-hidden-debug.apk; 100,690,313 bytes; SHA256 9EE3F51A74B34A25FFBDE57D0B040BA1F6491463C39FC8F0F3E57C5F4505D23C.
Evidence target/r59-android-verification.
