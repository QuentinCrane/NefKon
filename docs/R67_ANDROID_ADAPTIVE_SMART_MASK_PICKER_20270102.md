# R67 Android adaptive smart-mask picker (2027-01-02)

Android 1.4.18 (29), based on R66 shared core. The chooser keeps the selected mask overlay visible while the result list scrolls independently, with a fixed action row. Wide/short landscape and tablets use side-by-side panels, compact portrait uses a stacked layout and exceptionally short windows use an inline preview. Setup to results uses existing bounded motion (reduced-motion respected). Existing inference/model, asset and recipe schema are unchanged.

The application consumes the latest album state and verifies the actual source, current draft, bypass/comparison mode, and remaining mask capacity before and after asset persistence. Outdated/unpublished work is released without touching authored mask assets; the current draft keeps unrelated changes. Overlay bitmap allocation/exception handling and cancellation ownership remain bounded.

Validation:
- Offline Gradle testDebugUnitTest, lintDebug, assembleDebug and assembleDebugAndroidTest: successful; 123 tests, 0 failures/errors/skips. Lint 0 errors, 42 warnings. Earlier candidate's Compose Flow direct-value lint issue was corrected using collected album state and rerun.
- Synthetic viewport policies (portrait, landscape, tablet, short dialog) and application eligibility tests passed. A Compose device probe compiled; no ADB-connected device, no Android emulator or physical interaction validation.
- APK 101116297 bytes, SHA256 F6CB9DD48EC59F153FF4161F28CC0BCCB51824F6EC8BB5C2B66BFFAB4780A3AE; 132 ZIP members; all 8 ELF minimum PT_LOAD alignment 16KiB; zipalign and debug v2 signature verified. Native arm64/x86_64 bytes identical to R66; no model weights, SDK, keys or photos. Device probe APK SHA256 FCC60164BA9A0FAAC705271E85027FE5607FCDA3D18A906183A0F3C395F5E891.
- Product: artifacts/android/local/NefKon-1.4.18-r67-adaptive-smart-mask-picker-debug.apk; QA: target/r67-android-verification. Native and previous cross-recipe evidence R66 retained. No new inference speed or visual device claim.
