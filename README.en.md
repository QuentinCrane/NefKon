![NefKon](docs/media/cover.png)

# NefKon

**r38 Mac device testing:** [clone, fetch four models, build and run](docs/macos/R38_TEST_SETUP.md).

Windows optional RAW SDK: [setup guide](docs/CONNECT_LOCAL_PROVIDER.md). Install NefKon, connect a compatible local adapter once, and keep the selection across updates.


[简体中文](README.md) · English | [User guide](docs/GUIDE.md) · [Camera support](docs/CAMERAS.md) · [Docs](docs/README.md) · [Issues](https://github.com/QuentinCrane/NefKon/issues)

A local viewer, culling tool and non-destructive RAW editor for Nikon NEF / NRW files. Windows, macOS and Android share the same Rust processing core.

Open a folder directly without importing into a catalog. Edits are stored separately so original pixels stay untouched. Currently in preview and usable for everyday culling, burst focus checks and basic editing.

## Downloads

| Platform | Version | Files | Notes |
| --- | --- | --- | --- |
| Windows x64 | 0.1.0-preview.17 | [Installer EXE](https://github.com/QuentinCrane/NefKon/raw/refs/heads/main/artifacts/windows/NefKon-0.1.0-preview.17-windows-x64-setup.exe) · [Portable ZIP](https://github.com/QuentinCrane/NefKon/raw/refs/heads/main/artifacts/windows/NefKon-0.1.0-preview.17-windows-x64-portable.zip) · [SHA-256](https://github.com/QuentinCrane/NefKon/raw/refs/heads/main/artifacts/windows/NefKon-0.1.0-preview.17-windows-x64-SHA256SUMS.txt) | [Setup](docs/windows/README.md) |
| macOS (Apple silicon) | 0.1.0-preview.17 | [PKG](https://github.com/QuentinCrane/NefKon/raw/refs/heads/main/artifacts/macos/NefKon-0.1.0-preview.17-arm64.pkg) · [App ZIP](https://github.com/QuentinCrane/NefKon/raw/refs/heads/main/artifacts/macos/NefKon-0.1.0-preview.17-arm64.app.zip) | [Setup & shortcuts](docs/macos/README.md) |
| Android 11+ (ARM64 / x86_64) | 1.0.2 | [APK](https://github.com/QuentinCrane/NefKon/raw/refs/heads/main/artifacts/android/NefKon-1.0.2-android.apk) · [SHA-256](https://github.com/QuentinCrane/NefKon/raw/refs/heads/main/artifacts/android/NefKon-1.0.2-android.apk.sha256) | [Phones & tablets](apps/android/README.md) |

For the Windows portable build, unzip and run `nefkon.exe`. Desktop preview builds are not signed or notarized yet (macOS uses an ad hoc signature). The macOS downloads use the new icon; Windows and Android packages will pick it up in upcoming builds. The same Android APK runs on phones and tablets.

The UI and detailed docs are currently in Chinese; menu names below follow the app verbatim.

## Desktop

Drop a folder into the window to browse right away. For bursts, select a group and open **编辑 → 连拍审片工作台**—pin your best shot in slot 1, page through three candidates at a time, turn on linked zoom at 100%, and pan any pane to check focus at the same spot.

![Four-up comparison view on macOS](docs/media/compare.png)

You can nudge exposure across the whole burst while rating individual shots, and **撤销整组微调** rolls back only that group tweak without wiping the stars, labels or crops you made afterward ([guide](docs/GUIDE.md#连拍审片工作台)).

![Single-photo editor on macOS](docs/media/workspace.png)

Single-photo editing runs on the independent Rust pipeline by default. If the default look feels too far from the camera JPEG, you can [estimate a starting tone and color fit from the embedded preview](docs/CAMERA_FIT.md), then fine-tune with curves, Lab / LCh, local points or cloning (JPEG and TIFF also save separate recipes). Selective copy-paste lets you apply chosen parameters across a set and batch-export JPEG or 16-bit TIFF keeping the folder tree, with optional [XMP / IPTC metadata](docs/XMP.md) or a [PDF contact sheet](docs/PRINTING.md).

For Nikon NX Studio interop, NefKon supports limited two-way sidecar sync (exposure, stars, nine color labels, plus 4-channel curves on Z 30) on tested cameras and sidecar versions. It always backs up the `.nksc` before writing and pauses if both sides changed—details and recovery steps are in [EXPOSURE_SYNC.md](docs/EXPOSURE_SYNC.md).

## Android

When you don't want to bring a laptop, plug in a card reader, make sure the card shows up in the system file manager, then pick the `DCIM` folder inside NefKon. Swipe to browse, double-tap to zoom, compare two shots side by side on wide screens, lift shadows or tap **1:1** to check sharpness, and add stars or color labels.

<p align="center">
  <img width="22%" src="docs/media/phone.png" alt="Checking detail and rating a shot on a phone">
  <img width="75%" src="docs/media/android.png" alt="Adjusting exposure on a tablet">
</p>

To keep working after unplugging the card, long-press to select photos and tap **带走离线原片**, waiting for verification before disconnecting. You can export full-size or 2048 px JPEGs on the go, or tap **导出桌面配方包** to save a ZIP of your ratings, labels, edits and `manifest.json`—copy the originals separately to your computer, unpack into an empty folder, match the relative paths and SHA-256 hashes, and pick up where you left off on desktop.

## Known limitations

- Independent rendering still differs from NX Studio. The embedded-preview fit narrows the gap, but without Nikon SDK authorization it does not include proprietary Picture Controls or Active D-Lighting.
- End-to-end testing so far is centered on Nikon Z 30; see [CAMERAS.md](docs/CAMERAS.md) for other models. Z 8 High Efficiency RAW (intoPIX TicoRAW) is not yet supported by the Rust engine, though macOS users can switch to [Core Image](docs/macos/README.md#高效率压缩-nef).
- HDR / HEIF export, Pixel Shift (NEFX) and broader sidecar verification are still in progress; see [PARITY_MATRIX.csv](docs/PARITY_MATRIX.csv) for current status.

## Shortcuts and where files live

| Action | Windows | macOS |
| --- | --- | --- |
| Open folder | `Ctrl+O` | `⌘O` |
| Grid / single photo | `Alt+0` / `Alt+9` | `⌥0` / `⌥9` |
| Rate / clear rating | `Ctrl+1–5` / `Ctrl+0` | `⌘1–5` / `⌘0` |
| Undo / redo | `Ctrl+Z` / `Ctrl+Y` | `⌘Z` / `⌘⇧Z` |
| Save edits / export | `Ctrl+S` / `Ctrl+E` | `⌘S` / `⌘E` |

On desktop, edits, named versions and metadata are stored next to your photos in `NefKon Edits`, `NefKon Versions` and `NefKon Metadata`—copy those folders along with any `NKSC_PARAM` directory when moving a library. Android offline copies live inside app storage, so back them up before uninstalling.

## Code and license

Repo layout: [Desktop](apps/desktop) · [Android](apps/android) · [Rust core](crates/core) · [Build & test](docs/DEVELOPMENT.md) · [Press assets](docs/PRESS.md)

Independently developed and not affiliated with Nikon. The project license is still undecided; [third-party dependencies](docs/OPEN_SOURCE.md) keep their own licenses.
