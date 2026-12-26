![NefKon RAW photo workspace](docs/media/cover.png)

# NefKon

[简体中文](README.md) · English

> **macOS developer preview (Apple Silicon)** · [Download the PKG installer](artifacts/NefKon-0.1.0-preview.17-arm64.pkg) · [Download the app ZIP](artifacts/NefKon-0.1.0-preview.17-arm64.app.zip). This local development build is ad-hoc signed and not notarized. See the [macOS download, build guide and benchmark](docs/macos/README.md). The preview and camera results below describe the Windows build.

[Documentation index (中文)](docs/README.md)

NefKon is a local RAW photo editor and culling tool for Windows, built with Rust. If you use Nikon NX Studio, try NefKon for the part of your workflow where you compare a burst, adjust exposure and decide which frames to keep.

**Windows x64 preview.** The full workflow has been tested primarily with Nikon Z 30 NEF files. Check the [camera sample report](docs/CAMERAS.md) for NEF and NRW decoding results, including failed samples. NefKon develops RAW files independently, so color and tone can differ substantially from NX Studio. Start with copies of your photos and sidecars.

## Pick the sharpest frame

Select several photos with Ctrl or Shift and open the burst comparison view under 编辑 → 连拍审片工作台. Pin your favorite in the first pane and page through three challengers at a time. Link zoom and pan to inspect the same detail across all four images. If another frame wins, pin it and keep going.

![Four photos in the comparison view with editing controls on the right](docs/media/compare.png)

Adjust exposure, shadows and white balance before rating a shot. Apply a common look to the group, then undo the adjustments without losing ratings you added later. Export your picks as JPEG or 16-bit TIFF.

## Build and run

Install stable Rust for Windows x64 (MSVC), Visual Studio C++ Build Tools and the Windows SDK. From the repository root, run

```powershell
cargo build --workspace --release --locked
.\target\release\nefkon.exe
```

Drag a photo folder into the window.

| Action | Shortcut |
| --- | --- |
| Grid / single photo / full screen | Alt+0 / Alt+9 / F |
| Assign a color label | 1–9 |
| Rate a photo | Ctrl+1 through Ctrl+5 |
| Save edits | Ctrl+S |
| Export | Ctrl+E |

NefKon stores edits in a separate `NefKon Edits` folder alongside your photos. If you enable automatic sync for a linked photo, saving can also update confirmed fields in its Nikon sidecar. Back up the edit recipes, version folders and `NKSC_PARAM` with your originals.

## Further reading

The [user guide](docs/GUIDE.md), [Windows setup notes](docs/windows/README.md) and [preview limitations](docs/PREVIEW.md) are in Chinese. You can [report an issue](https://github.com/QuentinCrane/NefKon/issues) on GitHub.

The cover and demo kingfisher images are AI-generated. The screenshot shows JPEG browsing. RAW tests use separate camera samples.

NefKon is independent of Nikon. The project license is still undecided. [Third-party components](docs/OPEN_SOURCE.md) retain their respective licenses.
