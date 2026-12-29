![NefKon · 尼康 RAW 选片与无损修图](docs/media/cover.png)

# NefKon

简体中文 · [English](README.en.md)　｜　[上手指南](docs/GUIDE.md) · [机型与格式](docs/CAMERAS.md) · [文档导航](docs/README.md) · [反馈问题](https://github.com/QuentinCrane/NefKon/issues)

**NefKon 是一款面向尼康 NEF / NRW 的本地 RAW 选片与无损修图工具。** 在 Android 手机或平板上接入读卡器，挑出值得留的照片。回到 Windows 或 Mac，把连拍放大到 100% 比较焦点，接着调色、裁切，批量导出成片。

三端共用 Rust 显影核心。调整单独保存，原片像素保持不变。

## 下载

| 平台 | 版本 | 下载 | 使用说明 |
| --- | --- | --- | --- |
| Windows x64 | 0.1.0-preview.17 | [安装版 EXE](https://github.com/QuentinCrane/NefKon/raw/refs/heads/main/artifacts/windows/NefKon-0.1.0-preview.17-windows-x64-setup.exe) · [便携版 ZIP](https://github.com/QuentinCrane/NefKon/raw/refs/heads/main/artifacts/windows/NefKon-0.1.0-preview.17-windows-x64-portable.zip) · [SHA-256](https://github.com/QuentinCrane/NefKon/raw/refs/heads/main/artifacts/windows/NefKon-0.1.0-preview.17-windows-x64-SHA256SUMS.txt) | [安装与升级](docs/windows/README.md) |
| macOS · Apple 芯片 | 0.1.0-preview.17 | [安装包 PKG](https://github.com/QuentinCrane/NefKon/raw/refs/heads/main/artifacts/macos/NefKon-0.1.0-preview.17-arm64.pkg) · [应用 ZIP](https://github.com/QuentinCrane/NefKon/raw/refs/heads/main/artifacts/macos/NefKon-0.1.0-preview.17-arm64.app.zip) | [安装与快捷键](docs/macos/README.md) |
| Android 11+ · ARM64 / x86_64 | 1.0.2 | [通用 APK](https://github.com/QuentinCrane/NefKon/raw/refs/heads/main/artifacts/android/NefKon-1.0.2-android.apk) · [SHA-256](https://github.com/QuentinCrane/NefKon/raw/refs/heads/main/artifacts/android/NefKon-1.0.2-android.apk.sha256) | [手机与平板](apps/android/README.md) |

macOS 安装包和 ZIP 已更新为新版三色标志。Windows 和 Android 下载包仍使用旧图标。

Windows 预览版未签名，便携版解压后运行 `nefkon.exe`。macOS 开发预览版的应用使用本地临时签名，安装包未签名，均未经 Apple 公证。Android 的手机和平板共用一个签名安装包。

## 在拍摄现场选片

用系统文件应用确认 SD 卡或移动硬盘可见，再在 NefKon 里点「选择照片文件夹」，打开 `DCIM` 下的拍摄目录。

- **浏览和比较**　左右滑动换片，双击放大。竖屏按住查看基准图，横屏空间足够时两张并排，联动检查同一处细节。
- **边调边选**　试着提亮阴影，看看暗部还剩多少细节。在「调整」里点「1:1」检查原尺寸局部，再给照片打星或加色标。
- **拔卡后继续修**　长按多选，点「带走离线原片」，等复制校验完成再拔卡。可以导出原尺寸 JPEG，也可以把长边缩到 2048 像素分享。

<p align="center">
  <img width="22%" src="docs/media/phone.png" alt="手机双击检焦与评星">
  <img width="75%" src="docs/media/android.png" alt="平板调整曝光">
</p>

**把选片结果带回电脑**　点「导出桌面配方包」。ZIP 包含评分、色标、调整参数和原片清单，原片另行复制。在电脑上解压到空目录，按 `manifest.json` 的相对路径放入对应原片副本并核对 SHA-256，再用桌面版打开该目录。

## 在电脑上比较连拍

将照片文件夹拖入窗口，选中一组照片，打开「编辑 → 连拍审片工作台」。把当前最满意的一张固定在第一格，翻页时只换另外三张。开启联动，放大到 100%，拖动任意一格就能对比四张照片的同一位置。

![macOS 版四图比较，同一张演示图的四种调色效果](docs/media/compare.png)

整组试调后可以逐张打星。点「撤销整组微调」会撤回那次调色，之后加的星级、色标和裁切都会保留。[连拍工作台操作](docs/GUIDE.md#连拍审片工作台)

## 从一张照片到整组交付

![macOS 版单图编辑，显示直方图、曝光补偿和胶片栏](docs/media/workspace.png)

- **调色**　用 RAW 的[内嵌预览估算机内观感](docs/CAMERA_FIT.md)，再用曲线、Lab / LCh、局部控制点和克隆修复精修。JPEG 与 TIFF 也可以保存独立配方。
- **批量导出**　把选定参数粘贴到同组照片，按原目录层级导出 JPEG 或 16 位 TIFF，按需嵌入 [XMP / IPTC](docs/XMP.md)。需要确认选片时，可制作带文件名和拍摄参数的 [PDF 选片样张](docs/PRINTING.md)。
- **与尼康工坊（NX Studio）协作**　对已验证的 Nikon Z 30 NEF 旁文件，可核对并双向同步曝光、星级和九色色标。写入前自动备份，两边同时修改时暂停同步。[同步范围与恢复](docs/EXPOSURE_SYNC.md)

Nikon Z 30 的 14 位 NEF 已完成从显影到导出的工作流验证。其他机型可按压缩方式查阅[样片记录](docs/CAMERAS.md)。Mac 还可选用 [Core Image](docs/macos/README.md#高效率压缩-nef) 处理系统支持的 RAW。

## 常用快捷键

| 操作 | Windows | macOS |
| --- | --- | --- |
| 打开文件夹 | `Ctrl+O` | `⌘O` |
| 图库 / 单图 | `Alt+0` / `Alt+9` | `⌥0` / `⌥9` |
| 评星 / 清除星级 | `Ctrl+1–5` / `Ctrl+0` | `⌘1–5` / `⌘0` |
| 撤销 / 重做 | `Ctrl+Z` / `Ctrl+Y` | `⌘Z` / `⌘⇧Z` |
| 保存配方 / 导出 | `Ctrl+S` / `Ctrl+E` | `⌘S` / `⌘E` |

桌面版把配方、版本和元数据分别保存在照片旁的 `NefKon Edits`、`NefKon Versions` 和 `NefKon Metadata`。迁移照片时一起复制这些目录及已有的 `NKSC_PARAM`。Android 离线副本保存在应用内，卸载前请另行备份。

## 开发与许可

[桌面工程](apps/desktop) · [Android 工程](apps/android) · [共享核心](crates/core) · [构建与测试](docs/DEVELOPMENT.md) · [产品与媒体素材](docs/PRESS.md)

NefKon 由独立开发者维护，与 Nikon 无隶属关系。项目自身的许可协议待定，[第三方组件](docs/OPEN_SOURCE.md)沿用各自的许可。
