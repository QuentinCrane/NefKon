# R83 compact settings usability

Build input: cb74bce32c8041a0fb7a79f5e4a42ec81b31ca77bf9fc87f95e577eb8582f61d.

## Reproduced and fixed
On the Windows R81 actual app at 960x540 client pixels, 175% app scale, the first Appearance cards' caption rows were below the fixed settings footer. With this change the compact cards use a miniature preview and readable caption horizontally; all three options and selected checkmark are immediately visible. Normal 1280x720/125% retains the stacked preview and label presentation; no preference/schema change. The scroll body remains independent and all available sections preserve their existing behavior.

## Verification
- Real executable captures: old/new 960x540 and 1280x720, same JPEG source, isolated preference profiles. The normal layouts are visually equivalent; pixel identity was not asserted.
- Real UI Automation bounding rectangles + guarded mouse input: all 3 compact appearance options fully visible above the fixed footer. Click Workshop appearance, wheel-scroll to Lightroom adjustment layout, click, reopen; both independent choices persist. Original source SHA unchanged.
- Settings geometry tests: 16 passed, including 548.57x308.57, 512x320, 512x288 logical size, full choice visibility and no overlap. Full default workspace 563 passed, 0 failed, 73 ignored; strict release Clippy passed. 
- Shared desktop change; not re-run on real macOS, Android unaffected. Windows app scale is not OS DPI; no OS DPI setting modified.
- Portable Windows package remains SDK-free; no proprietary SDK/model/sample files are included.
Archive: artifacts/windows/Unified-r83/NefKon-1.0.0-windows-x64-portable.zip; SHA256 7F0D0E3E25CC8DD57BE6B0EDA07533EB1A71FDA5D688B5DFE25325DB90ECBF4E; 17,570,668 bytes. Verified all archive members and actual extracted app capture at 960x540/175%.
