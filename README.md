![NefKon · RAW Photo Workspace](docs/media/cover.png)

# NefKon

简体中文 · [English](README.en.md)

NefKon 是用 Rust 独立开发的 Windows 本地 RAW 筛片与非破坏性编辑工具。使用尼康 NEF / NRW 的摄影师可以把它作为尼康工坊（NX Studio）的轻量备选，在筛选连拍时直接调整曝光和白平衡。

**在 Windows 上挑出一组连拍里最值得留下的那一张。** 用四图联动检查眼睛和羽毛的细节，固定候选照片继续翻页，选好后直接调整 RAW，导出 JPEG 或 16 位 TIFF。

[快速上手](docs/GUIDE.md) · [Windows 安装与构建](docs/WINDOWS.md) · [预览版说明](docs/PREVIEW.md) · [反馈问题](https://github.com/QuentinCrane/NefKon/issues)

> **0.1.0-preview.13 · Windows x64**
> 独立开发的 Rust 桌面应用，选片与编辑流程以尼康 Z30 实测。[相机样片报告](docs/CAMERAS.md)另列出 NEF、NRW 显影结果和失败样片。显影结果与 NX Studio 有明显差异。预览版 13 支持[整组撤销与重做](docs/GUIDE.md#整组撤销与重做)。统一调色后，可以撤回参数变化，保留后来逐张做的评级和标记。制作[带拍摄参数的选片样张](docs/PRINTING.md)时，先在画面上核对排版，再输出 PDF 或打开 Windows 打印窗口。支持[导入时套用 XMP/IPTC 预设](docs/XMP.md)，导出时可把署名、版权和关键词写入成片。可以[从 RAW 内嵌预览估算机内观感](docs/CAMERA_FIT.md)，或在逐张确认后同步特定 Z30 NEF 旁文件中的曝光、星级和颜色标签。请先用照片和旁文件副本试用。

## 一张固定，三张轮换

按 Ctrl 或 Shift 多选 RAW，进入「编辑 → 连拍审片工作台」。选中一张，点「跨批固定当前照片」，再向后翻页。候选留在第一格，其余位置展示下一批照片。开启联动缩放后，拖动一张就能查看各张的相同区域；跨批比较会保留倍率和相对查看位置。发现更好的照片时，直接「将当前换为固定候选」，原来固定的照片也会出现在比较画面里。

![Studio 布局下的四图比较，左侧为目录与胶片条，右侧为调整面板](docs/media/compare.png)

## 把同一组照片调到一起

| 想做什么 | 在 NefKon 里怎么做 |
| --- | --- |
| 从一张存储卡开始 | 复制目录并保留层级，跳过同名文件。可对新复制的 RAW 套用所选照片的调整。 |
| 整组选片 | 按拍摄时间间隔分组，或使用手动多选。评星、九色标签、保护和待删除标记都保存在本地。 |
| 保留拍摄时的观感 | 打开 RAW，选择「调整 → 从内嵌预览估算机内观感」。逐张估算色调、颜色和镜头偏移，再用传感器数据显影。 |
| 统一色调 | 按组增减曝光、阴影、亮部、对比度、冷暖和色调。单张可进一步调整曲线、局部控制点和构图。JPEG 和 TIFF 也可独立编辑。 |
| 单独整理 RAW | [拆开 RAW 和 JPEG](docs/GUIDE.md) 后，给带有已验证旁文件的 Z30 NEF 改名。独立配方和尼康旁文件一起改名，同名 JPEG 保持不变。 |
| 继续之前的调整 | 在「编辑 → 核对尼康旁文件」里逐项查看曝光、评级和颜色标签，只把勾选的差异写入独立配方。 |
| 把选片结果带回尼康工坊 | [Z30 旁文件同步](docs/EXPOSURE_SYNC.md)可单独同步曝光、单独同步星级和标签，或一起同步。写入前备份原记录，两端有冲突时暂停。 |
| 全屏放映 | 仅播放选中的照片或放映当前筛选结果，配上音乐，选择转场。看完回到原来的双图比较。 |
| 打印选片样张 | 用四格对照同组照片，在每张下方附上文件名、焦距和曝光；[逐页检查后生成 PDF](docs/PRINTING.md)。 |
| 留出更多画面空间 | 可在工坊、Studio 和 Classic 三种布局间切换，把浏览器、调整面板或第二张照片移到另一块屏幕。 |
| 添加署名和关键词 | 在「编辑 → 选项」建立预设，按字段套用。导出时勾选嵌入已保存的本地 XMP，分享前核对地点和作者信息。 |
| 批量交付 | [按筛选结果导出整个目录树](docs/GUIDE.md#按文件夹批量交付)，保留原来的分类或集中保存。每批可新建文件夹，给照片加前后缀和连续编号。重启后可按原目录和编号补导剩余照片。 |

![工坊布局单图查看器与左侧胶片条](docs/media/workspace.png)

*两张界面图均由 Windows 版 NefKon 实际运行截取。封面与演示用翠鸟图片由 AI 生成，截图使用 JPEG 展示浏览功能。RAW 测试使用单独的真实样片。*

## 开始试用

已拿到安装包时，运行 `NefKon-0.1.0-preview.13-windows-x64-setup.exe`。便携版解压后打开 `nefkon.exe`。当前仓库提供源码和[打包脚本](scripts/package-windows.ps1)，尚未发布公开二进制下载。

本地构建需要 Windows x64、Rust stable MSVC、Visual Studio C++ 构建工具和 Windows SDK。在仓库根目录运行以下命令。

```powershell
cargo build --workspace --release --locked
.\target\release\nefkon.exe
```

将照片文件夹拖入窗口。`Alt+0` 看网格，`Alt+9` 看单张，`F` 全屏。`1–9` 设颜色标签，`Ctrl+1–5` 评星。`Ctrl+S` 将调整另存到原片旁的 `NefKon Edits`，`Ctrl+E` 导出成片。已关联且启用自动同步的照片，还会在保存时更新旁文件中已确认的字段。**备份照片时一并保留独立配方、版本文件夹和 NKSC_PARAM**，这样才能在另一台电脑继续编辑。

## 项目资料

- [使用指南](docs/GUIDE.md) · [Windows 安装与卸载](docs/WINDOWS.md) · [工作区与快捷键](docs/WORKSPACES.md)
- [已有功能与实测边界](docs/PREVIEW.md) · [开发计划](docs/PLAN.md) · [机型与格式](docs/CAMERAS.md) · [60 项验收表](docs/PARITY_MATRIX.csv)
- [开发与测试](docs/DEVELOPMENT.md) · [显影引擎](docs/ENGINE_PROVIDER.md) · [第三方依赖](docs/OPEN_SOURCE.md) · [宣传素材](docs/PRESS.md)

NefKon 为独立项目，与 Nikon 无隶属关系。项目的开源协议尚未确定。第三方组件沿用各自的许可。
