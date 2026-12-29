![NefKon · Nikon RAW culling and editing](docs/media/cover.png)

# NefKon

[简体中文](README.md) · English　|　[User guide](docs/GUIDE.md) · [Camera support](docs/CAMERAS.md) · [Documentation](docs/README.md) · [Report an issue](https://github.com/QuentinCrane/NefKon/issues)

**NefKon is a local RAW photo editor and culling tool for Nikon NEF and NRW files.** Pick your favorites on an Android phone or tablet straight from a card reader. On Windows or Mac, compare a burst at 100%, refine the color and crop, then export the set.

All three platforms share a Rust image processing engine. Edits are stored separately so the original pixels stay intact.

## Downloads

| Platform | Version | Download | Guide |
| --- | --- | --- | --- |
| Windows x64 | 0.1.0-preview.17 | [Installer](https://github.com/QuentinCrane/NefKon/raw/refs/heads/main/artifacts/windows/NefKon-0.1.0-preview.17-windows-x64-setup.exe) · [Portable ZIP](https://github.com/QuentinCrane/NefKon/raw/refs/heads/main/artifacts/windows/NefKon-0.1.0-preview.17-windows-x64-portable.zip) · [SHA-256](https://github.com/QuentinCrane/NefKon/raw/refs/heads/main/artifacts/windows/NefKon-0.1.0-preview.17-windows-x64-SHA256SUMS.txt) | [Setup](docs/windows/README.md) |
| macOS · Apple silicon | 0.1.0-preview.17 | [Installer PKG](https://github.com/QuentinCrane/NefKon/raw/refs/heads/main/artifacts/macos/NefKon-0.1.0-preview.17-arm64.pkg) · [App ZIP](https://github.com/QuentinCrane/NefKon/raw/refs/heads/main/artifacts/macos/NefKon-0.1.0-preview.17-arm64.app.zip) | [Setup and shortcuts](docs/macos/README.md) |
| Android 11+ · ARM64 / x86_64 | 1.0.2 | [Universal APK](https://github.com/QuentinCrane/NefKon/raw/refs/heads/main/artifacts/android/NefKon-1.0.2-android.apk) · [SHA-256](https://github.com/QuentinCrane/NefKon/raw/refs/heads/main/artifacts/android/NefKon-1.0.2-android.apk.sha256) | [Phones and tablets](apps/android/README.md) |

The macOS installer and ZIP include the new three-layer icon. The Windows and Android downloads still use the previous icon.

The Windows preview is unsigned. To use the portable build, unzip the folder and run `nefkon.exe`. The macOS developer preview uses an ad hoc app signature and an unsigned installer. Neither has been notarized by Apple. The same signed Android APK runs on phones and tablets.

The app interface and detailed guides are in Chinese. Menu names below match the app.

## Pick photos in the field

Connect an SD card reader or an external drive. Once it appears in the system file manager, tap **选择照片文件夹** in NefKon and choose a folder under `DCIM`.

- **Compare frames.** Swipe to switch photos and double-tap to zoom. Hold to see your reference in portrait mode. On a wide landscape screen, compare two shots side by side with linked zoom.
- **Check detail.** Lift the shadows to see what you can recover. Tap **1:1** in the editor to inspect a full-resolution area, then add stars or a color label.
- **Work offline.** Long-press to select photos and tap **带走离线原片**. Wait for verification to finish before disconnecting the drive. Export a full-size JPEG or a copy with a long edge of up to 2048 pixels.

<p align="center">
  <img width="22%" src="docs/media/phone.png" alt="Checking detail and rating a shot on a phone">
  <img width="75%" src="docs/media/android.png" alt="Adjusting exposure on a tablet">
</p>

**Continue on the desktop.** Tap **导出桌面配方包** to export a ZIP with ratings, labels, edits and a file manifest. Transfer the originals separately. Extract the ZIP into an empty folder, copy the corresponding photos to the relative paths listed in `manifest.json`, verify their SHA-256 hashes, then open the folder in NefKon on your computer.

## Compare a burst on the desktop

Drag a folder into the window, select a sequence and open **编辑 → 连拍审片工作台**. Pin your favorite in the first pane and page through three more shots at a time. Link the views, zoom to 100% and drag in any pane to inspect the same detail in all four photos.

![Four edits of the same demo image in the macOS comparison view](docs/media/compare.png)

Try an exposure change across the group, then rate individual frames. **撤销整组微调** undoes the group adjustment while keeping the ratings, color labels and crops you added afterward. [Burst selection guide](docs/GUIDE.md#连拍审片工作台)

## Edit and deliver a set

![The histogram, exposure controls and filmstrip in NefKon for macOS](docs/media/workspace.png)

- **Develop.** Use the [embedded JPEG preview](docs/CAMERA_FIT.md) to estimate a starting look for a RAW file. Refine it with curves, Lab / LCh controls, local adjustments and cloning. JPEG and TIFF edits also use separate recipes.
- **Export.** Copy selected adjustments across the set. Keep the folder structure when exporting JPEG or 16-bit TIFF files, optionally embed [XMP / IPTC metadata](docs/XMP.md), or make a [PDF contact sheet](docs/PRINTING.md) with filenames and shooting details.
- **Work with Nikon NX Studio.** Review and sync exposure, ratings and nine color labels for [verified Z 30 NEF sidecars](docs/EXPOSURE_SYNC.md). NefKon backs up the sidecar before writing and pauses sync if both copies change.

The full workflow has been tested with 14-bit Nikon Z 30 NEF files. See the [camera sample report](docs/CAMERAS.md) for other camera and compression combinations. Mac users can also choose [Core Image](docs/macos/README.md#高效率压缩-nef) for RAW files supported by macOS.

## Desktop shortcuts

| Action | Windows | macOS |
| --- | --- | --- |
| Open a folder | `Ctrl+O` | `⌘O` |
| Grid / single photo | `Alt+0` / `Alt+9` | `⌥0` / `⌥9` |
| Rate / clear rating | `Ctrl+1–5` / `Ctrl+0` | `⌘1–5` / `⌘0` |
| Undo / redo | `Ctrl+Z` / `Ctrl+Y` | `⌘Z` / `⌘⇧Z` |
| Save edits / export | `Ctrl+S` / `Ctrl+E` | `⌘S` / `⌘E` |

When moving your desktop library, keep `NefKon Edits`, `NefKon Versions`, `NefKon Metadata` and any `NKSC_PARAM` folders alongside the originals. Back up Android offline copies before uninstalling the app.

## Development and licensing

[Desktop](apps/desktop) · [Android](apps/android) · [Rust core](crates/core) · [Build and test](docs/DEVELOPMENT.md) · [Press kit](docs/PRESS.md)

NefKon is independently developed and unaffiliated with Nikon. The project license is still undecided. [Third-party components](docs/OPEN_SOURCE.md) retain their respective licenses.
