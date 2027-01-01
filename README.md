![NefKon](docs/media/cover.png)

# NefKon

**Mac 源码版**　[接入 Nikon Image SDK、安装智能蒙版与本地构建](docs/macos/R38_TEST_SETUP.md)。

Windows 可选原厂 SDK：[四步接入教程](docs/SDK_USER_GUIDE.md)。统一安装包安装后即可使用，选择本地兼容适配器一次，后续升级会保留。


简体中文 · [English](README.en.md) ｜ [上手指南](docs/GUIDE.md) · [机型与格式](docs/CAMERAS.md) · [文档目录](docs/README.md) · [提 Issue](https://github.com/QuentinCrane/NefKon/issues)

一个面向尼康 NEF / NRW 的本地看图、选片和无损修图工具，Windows、macOS 和 Android 共用一套 Rust 显影核心。

直接打开文件夹就能浏览、挑片和修图，不用先建图库导入。所有调整单独保存，不改动原片像素。目前处于预览阶段，日常看片、连拍对焦和基础调色已可使用。

## 下载

| 平台 | 版本 | 文件 | 说明 |
| --- | --- | --- | --- |
| Windows x64 | 0.1.0-preview.17 | [安装版 EXE](https://github.com/QuentinCrane/NefKon/raw/refs/heads/main/artifacts/windows/NefKon-0.1.0-preview.17-windows-x64-setup.exe) · [便携版 ZIP](https://github.com/QuentinCrane/NefKon/raw/refs/heads/main/artifacts/windows/NefKon-0.1.0-preview.17-windows-x64-portable.zip) · [SHA-256](https://github.com/QuentinCrane/NefKon/raw/refs/heads/main/artifacts/windows/NefKon-0.1.0-preview.17-windows-x64-SHA256SUMS.txt) | [安装与升级](docs/windows/README.md) |
| macOS (Apple Silicon) | 0.1.0-preview.17 | [PKG 安装包](https://github.com/QuentinCrane/NefKon/raw/refs/heads/main/artifacts/macos/NefKon-0.1.0-preview.17-arm64.pkg) · [APP ZIP](https://github.com/QuentinCrane/NefKon/raw/refs/heads/main/artifacts/macos/NefKon-0.1.0-preview.17-arm64.app.zip) | [安装与快捷键](docs/macos/README.md) |
| Android 11+ (ARM64 / x86_64) | 1.0.2 | [APK](https://github.com/QuentinCrane/NefKon/raw/refs/heads/main/artifacts/android/NefKon-1.0.2-android.apk) · [SHA-256](https://github.com/QuentinCrane/NefKon/raw/refs/heads/main/artifacts/android/NefKon-1.0.2-android.apk.sha256) | [手机与平板说明](apps/android/README.md) |

Windows 便携版解压后运行 `nefkon.exe`。桌面预览版暂未签名和公证（macOS 为本地临时签名），首次启动时可能需要在系统设置中允许运行。macOS 安装包已换用新版图标，Windows 和 Android 会在后续打包时同步。Android 手机和平板共用同一个 APK。

## 桌面端

把照片目录拖进窗口就能直接看。拍了一串连拍想挑最实的那张，可以选中后打开「编辑 → 连拍审片工作台」，把当前最满意的钉在第一格，翻页时只换另外三张，开联动放大到 100% 拖任意一格就能同位置对焦。

![macOS 版四图比较](docs/media/compare.png)

整组先拉一下曝光再逐张打星也方便，点「撤销整组微调」只会退回那次调色，后面加的星级、色标和裁切都会留着（详见[连拍工作台操作](docs/GUIDE.md#连拍审片工作台)）。

![macOS 版单图编辑界面](docs/media/workspace.png)

单图这边默认是独立的 Rust 显影管线。如果觉得默认色彩和相机回放差太多，可以用 RAW 自带的内嵌预览先[估算一个接近机内的起步观感](docs/CAMERA_FIT.md)，再接着动曲线、Lab / LCh、局部控制点或克隆修复；JPEG 和 TIFF 也能存独立配方。调完之后可以按项把参数贴到同组照片，按原目录结构批量导出 JPEG 或 16 位 TIFF，需要的话顺便写进 [XMP / IPTC](docs/XMP.md)，或者打一份带文件名和拍摄参数的 [PDF 选片样张](docs/PRINTING.md)。

关于和 NX Studio 互通：目前只对实测过的机型和旁文件结构做了有限的双向同步（曝光、星级、九色标签，Z 30 还支持四通道曲线）。写回前都会自动备份原 `.nksc`，两边同时改过就暂停，不会硬盖。具体能同步什么、怎么恢复备份看 [同步说明](docs/EXPOSURE_SYNC.md)。

## Android 端

外拍不想背电脑的话，手机或平板接上读卡器，在系统文件应用里确认能看到卡，再在 NefKon 里选 `DCIM` 下的目录就能直接看 NEF。左右滑切图、双击放大，横屏够宽时会两张并排联动看细节；提一下暗部、点「1:1」查焦点，顺手打星加色标。

<p align="center">
  <img width="22%" src="docs/media/phone.png" alt="手机双击检焦与评星">
  <img width="75%" src="docs/media/android.png" alt="平板调整曝光">
</p>

要拔卡带走的话，长按多选点「带走离线原片」，等校验完再拔卡，可以在车上或离线继续修，导出原尺寸或 2048 长边的 JPEG 发图。想回电脑接着精修，点「导出桌面配方包」打个 ZIP（里面是评分、色标、调整参数和清单，原片另行拷贝），电脑上解压到空目录，按 `manifest.json` 放回对应原片副本并核对 SHA-256 就能直接打开。

## 已知限制

- 独立引擎的色彩与 NX Studio 尚有差异。机内观感估算可以拉近起步效果，但受原厂 SDK 授权限制，不包含尼康优化校准和动态 D-Lighting。
- 完整工作流目前主要基于 Nikon Z 30 验证，其它机型支持情况见[机型与格式](docs/CAMERAS.md)。Z 8 高效率压缩（intoPIX TicoRAW）独立引擎暂不支持，Mac 端可手动切换至 [Core Image](docs/macos/README.md#高效率压缩-nef)。
- HDR / HEIF 导出、像素位移合并（NEFX）及更多机型的旁文件实机回读仍在推进，进度记录在 [60 项验收表](docs/PARITY_MATRIX.csv)。

## 快捷键和目录位置

| 操作 | Windows | macOS |
| --- | --- | --- |
| 打开文件夹 | `Ctrl+O` | `⌘O` |
| 图库 / 单图切换 | `Alt+0` / `Alt+9` | `⌥0` / `⌥9` |
| 评星 / 清除星级 | `Ctrl+1–5` / `Ctrl+0` | `⌘1–5` / `⌘0` |
| 撤销 / 重做 | `Ctrl+Z` / `Ctrl+Y` | `⌘Z` / `⌘⇧Z` |
| 保存配方 / 导出 | `Ctrl+S` / `Ctrl+E` | `⌘S` / `⌘E` |

桌面版会把调整、版本和元数据放在照片同级的 `NefKon Edits`、`NefKon Versions`、`NefKon Metadata` 目录里，挪照片时连同原有的 `NKSC_PARAM` 一起拷走就行。Android 离线原片存在应用私有目录里，卸载前记得先导出或备份。

## 代码与说明

仓库结构：[桌面端](apps/desktop) · [Android](apps/android) · [共享核心](crates/core) · [构建与测试](docs/DEVELOPMENT.md) · [素材](docs/PRESS.md)

NefKon 为独立开发项目，与 Nikon 无隶属关系。项目自身的开源协议尚未最终确定，[第三方依赖](docs/OPEN_SOURCE.md)沿用各自协议。
