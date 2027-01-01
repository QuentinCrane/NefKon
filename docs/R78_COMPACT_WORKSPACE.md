# R78: Compact workspace and safe previous-photo adjustments

Product commit: 0132c9b124c070ef65b9e6eabf305ae80f55ff56b6a95d0a5e93a4f72d1e1514.

- At 960x540 with the app scale at 175%, the compact toolbar now uses one row instead of two. The same source image's visible height grew from 152 to 218 physical pixels. All six workspace modes remain accessible. The floating inspector is bounded by the viewport, with a pinned footer and scrollable controls; actual physical wheel scrolling reached an EV control and the actual adjustment persisted. No system DPI change was made.
- Normal 125% canvas and histogram pixel crops and normal 175% canvas pixel crops matched the prior reference exactly.
- Previous-photo transfer now uses the same format-aware policy as clipboard/presets. A real RAW-only recipe transferred into JPEG preserved the target recipe bytes. Independent adjustments transferred correctly. A foreign source-bound raster mask no longer contaminates another photo: the destination's complete local mask group is preserved, applicable independent adjustments transfer, and the copied fixture reopens normally. Prior behavior caused a render failure and unsaved state.
- Full release workspace: 555 passed, 0 failed, 73 ignored; strict all-target Clippy passed. Two initial intermittent unchanged Windows file persistence tests reported access denial; isolated reruns and final serial suite passed. The specific sharing-denial issue is under separate investigation. Original fixture hashes were unchanged.
- Windows actual foreground and CPU rendering were exercised on isolated data. Shared desktop layout code also applies to macOS, which was not physically tested for this release. Android source is unchanged in this patch.
