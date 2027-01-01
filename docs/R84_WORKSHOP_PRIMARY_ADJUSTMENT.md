# R84 workshop primary adjustment hierarchy and whitespace

Build input: 43e0f186b8b63c9894f851816be6275cbbbc32503df9eb135f0b8d144c3dfaec.

Actual 1600x900 and 1280x720 at 125% application scale, and 960x540 at 175% showed the ordinary Workshop right inspector gave the visible first area to the lengthy white balance group, leaving exposure below the scroll boundary. Reorder the existing ordinary independent tonal adjustment ahead of white balance. In the NefKon modern appearance at sufficient panel width, integrate its enable toggle with its existing value and rail instead of repeating a heading; below 205 logical points keep the previous separate heading and provide the familiar compact controls. No duplicate commands. Native-provider quick controls and Lightroom section order remain as before; no recipe or preference format change.

## Verification
- Actual Windows old/new UI Automation, 1280x720/125%, same isolated copied Z30 JPEG and NEF. Each old slider was offscreen or below the fixed inspector footer; each new slider was unique and fully above the footer.
- Real accessible RangeValue interaction: JPEG relative post exposure +10 (recipe EV storage 0.5), RAW +0.25 EV. Close/reopen preserved both displayed values. Toggle off preserved prior value; adjusting again re-enabled the group. Both source SHA hashes unchanged.
- Old/new screenshot center canvas ROI exact, zero changed pixels: wide 820x550, ordinary 550x370, tiny 320x208. The tiny inspector remains closed by default, preserving the photo-centered viewing mode. New wide view removes repeated exposure heading and preserves white-balance disclosure. Different tool layout is intentional; no photo-size or histogram layout change.
- New grouped-slider geometry/pointer test at 221/278/340 logical points verifies no overflow, independent enable toggle, unchanged editing value. Full default workspace 564 passed, 0 failed, 73 ignored; strict Clippy -D warnings passed.
- Shared desktop source, real Mac not tested (offline). Android not affected. Application scale is not an OS DPI test. No proprietary SDK/AI weights or sample photographs in portable application archive.
Archive: artifacts/windows/Unified-r84/NefKon-1.0.0-windows-x64-portable.zip; SHA256 3FF2E037680D351C7E364D91CC2C7170A397B1FE1CD3551B5609FE8B991B18B7; 17,573,108 bytes. Verified all archive members and extracted app capture at 1280x720/125%.
