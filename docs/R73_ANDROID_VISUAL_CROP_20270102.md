# R73 Android visual crop — 2027-01-02

Android 1.4.24 (35). Shared native renderer remains identical to R71/R72. Previously the phone Crop group consisted of edge sliders with aspect presets calculated from the currently cropped image. The desktop-style tablet inspector and phone used separate controls.

Both now use the same crop controls and an adaptive visual editor. The underlying preview is the actual developed photo, with only the authored crop cleared. Rotation, perspective, other corrections, developing mode and the selected preview color space are retained. The UI defines a bounded normalized crop rectangle, darkens excluded regions, draws a thirds grid and corner handles. Drag edges or corners in Free mode, corners in a locked aspect, or the center to move. Ratio choices are computed from the uncropped rendered dimensions and include portrait 9:16. Exact accessible inputs remain available. The phone portrait preview is large and sticky, landscape/tablet use split preview and controls, extremely short windows have separate tabs with fixed Apply/Cancel.

Drag changes only local UI state, not the recipe or renderer; Apply is a single edit, Cancel/identical rectangle do not change it. The original photo key, active editor, mode and expected recipe are checked before applying. No schema change, no additional model. The preview proof cache and stale-result guards are reused.

QA: 149 JVM passed, zero failed/errors/skipped, Lint 0 errors/42 warnings, offline debug and instrumentation assembly successful. Initial 5,000-gesture bounds test found and corrected a float boundary; another test initially demanded raw-float equality despite existing five-decimal TOML serialization and was corrected to canonical byte equality + tolerance. Six tests added including exact persisted recipe fixture. A synthetic Android pointer probe for move and corner drag is compiled; no attached device, not executed. Physical touch, visual sizing, performance/thermal not verified.

Real shared R71 Windows host core rendered two canonical Android recipes against the same isolated Z30 NEF (EV .4, quarter-turn, straighten2°, perspective .1/-.1) with and without crop:
- 5568x3712 uncropped, 4952x2202 cropped, crop pixel insets 616,892,0,618.
- Exact comparison of the entire corresponding RGB16 region: 0 different pixels; embedded ICC SHA256 2b3aa1645779a9e634744faf9b01e9102b0c9b88fd6deced7934df86b949af7e equal.
- TIFF SHA uncropped 2cc72131fb6944dd0f897f4775f68dddea25c12e1c8d80adcd3039b233830794, cropped 29e33718073efc66c25e51c3d92e1c632fceab815e7edcd3fb8076bdd6b048bc.
- Source SHA256 C65860153229E959330661F38EADED3FF3D29ED8787A2835FD52A3EB9FBB3B9A unchanged; no user original edited.

APK 101345673 B SHA256 573480C5C2A5BA3C866F069BE3471FD68B7971D0E584AF742399AE6D91AC54F7. Instrumentation SHA256 56DF4CEB083BE056AD4E6A2C6B376AD569F156A5E0A925304471ACB5957E1935. 132 ZIP members, eight aligned ELF (16KiB), same R71/R72 native binaries/debug signing; no SDK/model/private files. Source-only branch, no main modification.
