# Android R62 adaptive settings — 2027-01-02

Base: R61 1.4.12 / 6e871316921c9f3ad31c668e415aeb4eecc2b3fe04f10d3cd332ddeda9483194. R62 1.4.13 (versionCode 24).

- Settings is now window-adaptive: phone portrait uses icon navigation above independently scrollable content; short landscape and tablets use a two-pane layout. The apply/close action remains outside scrolling content. Appearance previews explicitly distinguish Workshop and Lightroom tool organization without changing the rendering engine. Existing options, settings persistence and reset behavior retained.
- Local AI settings reuse the pinned-model installation/verification flow. Manual ONNX import, cancellation and model-memory release are available in settings; no extra bundled model or SDK.
- Auto tone is cancelled when the activity stops. Recipe and renderer implementation unchanged this release.
- Automatic SAF enumeration and cached folder display skip dot-prefixed files/subtrees. Filter before duplicate-ID bookkeeping so hidden aliases cannot consume visible sibling entries. Explicit selection and app-owned cache/model/recipe storage are unaffected. No user files deleted.

Acceptance: Gradle offline test, lint, app and AndroidTest assembly passed; 105 JVM tests, zero failure/error/skip and Lint 0 errors / 43 existing warnings. APK 100936073 bytes, SHA256 5BFEB6FC23DC25AB58FF74D2FE3346F3442A33539AEF701110C2C3B5E7627F5A; 132 members, eight ELF libraries across arm64-v8a/x86_64 (16 KiB PT_LOAD alignment), zipalign and v2 signature passed, previous signer retained, forbidden-member list empty. The two native library bytes match R61 exactly.

The settings semantic navigation/screenshot AndroidTest probe compiled, but no connected Android device. Both prior isolated headless AVD attempts failed to connect to adb and were cleaned; the user's existing AVD was not used. Physical touch, visual layout and rotation acceptance remain unverified on device. Host viewport tests cover narrow portrait, short landscape, tablet, nav categories and model policy.
