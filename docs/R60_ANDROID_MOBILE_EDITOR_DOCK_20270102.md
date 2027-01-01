# R60 Android mobile editor dock

January 2, 2027. Android 1.4.11 (22).

- Mobile editing dock uses icons, explicit labels and selectable tabs directly beneath controls. Lightroom layout now applies on phones: Light, Color, Effects, Detail, Masking, Crop, Curve, Grading, Optics, Portrait and Presets, all using the same existing recipe/render pipeline. Workshop retains its ten groups. Lightroom Effects contains dehaze, clarity and grain; no duplicate adjustment state.
- Compact phone portrait: photo-first bottom controls, one-tap collapsed dock; secondary rendering/style and photo information/XMP pages no longer occupy the start of every editing group. Short landscape: narrower independent scrolling right pane, no automatic filmstrip/rating crowding; ratings can be restored explicitly. Larger screens retain tablet workspace and full tool search/order, with layout selector in Settings and narrow slider labels/nudge buttons wrapping.
- Uses actual available content dimensions after insets and queue banner. Dock layout and selection state are independent of orientation; movable inspector composition avoids a side/bottom duplicate and is intended to preserve in-progress tools when moving between regular phone orientations. Back exits active canvas/comparison operations, then secondary tool page/panel, then gallery. No change to source images, rendering models, or output quality.
- Design reference (official documentation, not literal reproduction): Adobe Lightroom Mobile workspace, Light/Color/Effects and Masking; Samsung Gallery editing toolbar; Google Photos editor; Android window-size classes. URL references:
  - https://helpx.adobe.com/lightroom/mobile/get-started/workspace-overview.html
  - https://helpx.adobe.com/lightroom/mobile/adjust-light-and-color/adjust-light-in-photos.html
  - https://helpx.adobe.com/lightroom/mobile/masks-and-selective-adjustments/masking-tools.html
  - https://www.samsung.com/us/support/answer/ANS10003229/
  - https://support.google.com/photos/answer/6128850?co=GENIE.Platform%3DAndroid
  - https://developer.android.com/develop/adaptive-apps/guides/use-window-size-classes
- JVM regressions: 96 passed, zero errors/failures/skips. Layout policy tests exercise 320x510, 360x640, 411x858, 360x500 portrait; 500x300, 568x300, 640x360, 844x390, 1024x400 landscape; tablet 800x1280 and 1280x800 plus narrow/multi-window thresholds; both tool organizations retain every original group. Existing native recipe and actual historical DETR tensor regressions remain green.
- Actual Compose device probe built into the separate AndroidTest APK. On an isolated debug installation, run adb shell am instrument -w -e mode mobile_dock io.github.quentincrane.nefkon.debug.test/io.github.quentincrane.nefkon.SmartMaskBenchmarkInstrumentation to click real dock semantics at narrow/regular widths and save synthetic UI screenshots inside debug cache.
- Device limitation: no connected physical Android. Two dedicated, no-window API36 x86_64 AVD attempts using existing system image and separate data/ports booted or partly booted; neither produced an ADB device (second reports 68.835s boot complete but 5559 refused). Both terminated and cleaned, no global ADB restart, no existing AVD change. Device probe compiled, not executed; actual screenshot, font-scale, rotation, touch and in-flight mask continuity still need connected device acceptance.
- Lint 0 errors/43 existing warnings. APK zipalign/v2 signer unchanged, two ABI/eight ELF 16KiB alignment and content audit verified. No SDK, weights, photos, private keys or duplicate entry.
- Dynamic tone investigation (separate shared correction pending): actual renderer produced substantial shadow lift/highlight compression for Z30 and high-contrast JPEG, weaker on midtone-only patch JPEG. Existing native ADL fallback conflates independent zero and native normal (0.5); identical output SHA proven. R60 does not alter that shared algorithm. See local target/r60-android-verification/dynamic-tone and upcoming shared fix.

APK artifacts/android/local/NefKon-1.4.11-r60-mobile-editor-dock-debug.apk; 100,772,233 bytes; SHA256 E80F6E465AEE51091DB36761CCF196CBAF630B8A69ACE69225E44FEA13F0A4EC.
AndroidTest 194,412 bytes, SHA256 7A8BA91A2C510387266AFB567B89B0604083EDF8DF84CB87755B91380B43AEEB (local QA folder only).
