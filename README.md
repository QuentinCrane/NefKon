![NefKon · RAW Photo Workspace](docs/media/cover.png)

# NefKon

简体中文 · [English](README.en.md)

> **macOS 开发分支（Apple Silicon）** · [下载 PKG 安装包](artifacts/NefKon-0.1.0-preview.17-arm64.pkg) · [下载 APP ZIP 便携版](artifacts/NefKon-0.1.0-preview.17-arm64.app.zip)。此版本为本地签名的开发版，未正式签名及公证。详见 [macOS 下载、构建、快捷键与性能实测](docs/macos/README.md)。下文的预览版与机型验证记录来自 Windows。

[文档导航](docs/README.md)

**轻量、快速的 Windows 本地 RAW 审片与无损修图工作台。**

*A fast, independent Rust RAW culling & non-destructive photo editor for Windows — designed around Nikon NEF/NRW and NX Studio workflows.*

NefKon 基于 Rust 独立开发，面向正在寻找**尼康工坊（NX Studio）轻量替代方案或日常备选**，以及需要在 Windows 上审片、修图和处理 **Nikon NEF / NRW** 的摄影用户。看图时直接拉曝光、提阴影、调白平衡和构图，当场判断一张 RAW 拉回来值不值得留；选好照片后，还能接着做曲线、局部修图、镜头手动校正和批量交付，不必换软件。

[快速上手](docs/GUIDE.md) · [安装与打包](docs/windows/README.md) · [预览版说明 (0.1.0-preview.17)](docs/PREVIEW.md) · [机型支持](docs/CAMERAS.md) · [问题反馈](https://github.com/QuentinCrane/NefKon/issues)

> **当前阶段：`0.1.0-preview.17`（Windows x64 预览版）**
> 目前选片、编辑与交付流程主要用 Nikon Z 30 的 14 位 NEF 实测；另有多款机型的 NEF/NRW 样片通过解码显影验证，详见[机型与格式](docs/CAMERAS.md)。JPEG / TIFF 同样支持独立无损调整。使用的是独立 Rust 显影引擎，色彩与影调并不等同于 NX Studio。

---

## 核心体验

### 1. 边调边筛：一张 RAW 拉回来，值不值得留？

拍完一轮连拍，几张底片乍看很接近：一张欠曝、一张主体眼神更好、另一张构图还可以裁。只看原始缩略图容易误删有后期余地的照片。NefKon 让你在审片时直接试调曝光、阴影、色温和构图，放大到 100% 比较真实细节，再决定留哪张。

- **一张固定，三张轮换**：多选连拍 RAW 或按拍摄时间自动分组，进入**连拍审片工作台**，固定一张基准候选在第一格，其余三格随翻页轮换；发现更出色的画面一键替换候选，原候选自动退回比较格复查。
- **跨批保持 100% 视口**：开启联动缩放后，拖动一格即可同步检查四张图的眼神、羽翼或对焦点；翻页时自动沿用倍率和查看区域。
- **整组微调，可撤销重做**：支持对整组统一微调曝光、阴影、亮部、对比度、色温与色调；若试调后想退回起点，使用[整组撤销与重做](docs/GUIDE.md#整组撤销与重做)只回退本次参数，保留随后逐张做的星级、标签和裁切。

![Studio 布局下的四图比较，左侧为目录与胶片条，右侧为调整面板](docs/media/compare.png)

### 2. 不止于审片：覆盖日常的无损修图工作台

选出想留下的照片，可以直接接着做常规精修。NefKon 把调整保存为独立配方，不对原片像素做覆盖式修改；改完若不满意，还能回到原始状态。

- **日常调色与局部精修**：包含白平衡与灰点取样、曝光、动态明暗、色阶与四通道自由曲线、CIE Lab/LCh、肤色微调、锐化降噪、胶片颗粒、局部羽化控制点与克隆修复、自由裁切/旋转/拉直、手动镜头畸变/暗角/透视校正、负片转换、具名版本与选择性粘贴。
- **RAW 与普通图片统一工作流**：除了已支持的 NEF/NRW，也能对 JPEG、TIFF 独立调整、多图对比、重启续修。无损指保留源文件，导出的 JPEG 仍会重新编码；当前按 sRGB 解释并输出 RGB。
- **从内嵌预览估算机内观感**：不必额外拍摄 JPEG，执行「调整 → 从内嵌预览估算机内观感」即可基于当前 RAW 自带预览估算色调、色彩与镜头偏移，再用传感器数据重新显影（详见[机内观感估算](docs/CAMERA_FIT.md)）。
- **三套工作区与多显示器**：默认使用 Studio 现代工作区，顶部可切换图库、单图和对比，另可切换至工坊布局或 Classic；支持将浏览器、调整面板或双屏对比窗独立拆到副屏。

![工坊布局单图查看器与左侧胶片条](docs/media/workspace.png)

*两张界面图均为 Windows 版 NefKon 实机截图（封面为生成式演示素材，界面中的翠鸟为合成 JPEG；RAW 显影验证使用真实相机样片）。*

## 适用场景：什么时候用 NefKon，什么时候继续用 NX Studio

如果你正在寻找尼康工坊（NX Studio）的轻量替代方案或日常备选，以下是两种软件在摄影工作流中的实际分工。

| 什么时候直接用 NefKon | 什么时候继续用官方 NX Studio |
| --- | --- |
| 大量 Nikon NEF/NRW 连拍审片，边调 RAW 边判断保留价值，多图 100% 联动检焦。 | 需要与原厂 Picture Control / Flexible Color 完全一致的优化校准色彩。 |
| 常规 RAW、JPEG、TIFF 的独立无损调色、局部修复与手动镜头校正。 | 需要原厂自动镜头校正、HDR/HLG、HEIF 或像素位移合成（NEFX）。 |
| XMP/IPTC 整理、保留目录层级的批量导出、打印选片样张与多屏比较。 | 需要 Nikon Z 8 高效率压缩 NEF 显影，或尚未验证的机型、录制规格和原厂专有流程。 |

实际使用可以先用 NefKon 筛选、标记和常规调整；需要按原厂色彩或特定格式交付时，再回 NX Studio 处理。两个软件的调整结果不是一回事，旁文件也只在已验证的 Z30 范围内同步，建议保留原厂编辑记录。

*Looking for a lightweight NX Studio alternative? NefKon is an independent Windows RAW editor and culling workspace for everyday Nikon NEF/NRW workflows, not a substitute for Nikon's proprietary rendering and special format support.*

---

## 与尼康工坊（NX Studio）协作

- **逐项核对尼康旁文件**：并排对比本地配方与尼康 `.nksc` 记录中的曝光、星级和颜色标签，按项勾选导入，不盲目覆盖。
- **Z30 旁文件双向同步**：针对已验证结构的 Z30 NEF 旁文件，可按「仅曝光」「仅评级和标签」或「全部」三档建立同步关联；写入前自动留存备份，两端同时改动时自动暂停。详见[Z30 选片与曝光同步](docs/EXPOSURE_SYNC.md)。
- **拆分重命名**：针对已验证结构的 Z30 NEF，取消 RAW+JPEG 合并显示后，可单独重命名该 NEF 及其对应旁文件，不影响同名 JPEG。

## 从导入到交付

| 环节 | 功能概览 | 详细说明 |
| --- | --- | --- |
| **入库导入** | 按原目录层级复制存储卡照片、跳过重名，并可在导入时套用选中 RAW 的调整模板或 XMP 预设。 | [传输与导入](docs/GUIDE.md#导入与批量交付) |
| **元数据整理** | 统一维护作者、版权、关键词、地点等 17 项 XMP/IPTC 字段，按需嵌入 JPEG 与 TIFF 成片。 | [XMP/IPTC 预设](docs/XMP.md) |
| **分层批量交付** | 支持按当前筛选递归导出整个目录树、保留原层级、自动建批次子目录和连续编号；中断后可按导出队列记录续导尚未完成的照片。 | [按文件夹批量交付](docs/GUIDE.md#按文件夹批量交付) |
| **演示与选片样张** | 支持带转场与本地配乐的[全屏幻灯片](docs/GUIDE.md#全屏播放选片)；也能排版[带文件名和拍摄参数的选片样张](docs/PRINTING.md)，预览后输出 PDF 或调用系统打印。 | [选片样张与打印](docs/PRINTING.md) |

---

## 快速开始

### 安装与运行

目前仓库提供源码与 [Windows 打包脚本](scripts/package-windows.ps1)，暂未公开发布预编译安装包。如果已获取本地构建包：

- **安装版**：运行 `NefKon-0.1.0-preview.17-windows-x64-setup.exe`（仅当前用户安装，无需管理员权限）。
- **便携版**：完整解压后直接运行 `nefkon.exe`；需将配置独立保存在程序目录时，附加 `--settings-dir "$PWD\Settings"`。

### 从源码构建

需要 **Windows x64**、**Rust stable (MSVC)**、**Visual Studio C++ 构建工具**与 **Windows SDK**。在仓库根目录执行：

```powershell
cargo build --workspace --release --locked
.\target\release\nefkon.exe
```

### 常用快捷键

在 Windows 上按 Ctrl+O 选择照片文件夹，或点击左侧盘符浏览目录。Ctrl+L 可直接输入路径。右侧「调整」可在尼康工坊分组与 Lightroom 式紧凑滑杆间切换。两种布局共用 NefKon 的显影、参数和历史记录。

也可直接将照片文件夹拖入窗口或使用命令行。

| 快捷键 | 功能 | 快捷键 | 功能 |
| --- | --- | --- | --- |
| `Alt+0` / `Alt+9` | 缩略图网格 / 单图查看 | `Ctrl+1–5` / `Ctrl+0` | 评星 / 清空星级 |
| `F` / `Esc` | 进入 / 退出全屏 | `1–9` / `0` | 颜色标签 / 清空标签 |
| `Ctrl+S` | 立即保存调整配方 | `Ctrl+Z` / `Ctrl+Y` | 撤销 / 重做调整 |
| `Ctrl+E` | 打开导出窗口 | `Ctrl+F` | 搜索调整工具 |
| `Ctrl++` / `Ctrl+-` | 增大 / 减小界面比例 | `Ctrl+Shift+0` | 重置界面比例为 100% |

> **数据保存位置**：调色与元数据整理不覆盖原始图像内容。独立配方、版本与元数据保存在原片同级的 `NefKon Edits`、`NefKon Versions` 和 `NefKon Metadata` 目录中，默认导出至 `NefKon Exports`。第一次试用建议从照片副本开始；迁移或备份时，将这些文件夹与 `NKSC_PARAM` 一并保留。

---

## 文档导航

| 类别 | 文档 |
| --- | --- |
| **入门与发行** | [上手指南](docs/GUIDE.md) · [Windows 安装与打包](docs/windows/README.md) · [0.1.0-preview.17 预览版说明](docs/PREVIEW.md) · [产品简介与媒体素材](docs/PRESS.md) |
| **专项功能** | [Z30 旁文件同步](docs/EXPOSURE_SYNC.md) · [机内观感估算](docs/CAMERA_FIT.md) · [XMP/IPTC 预设](docs/XMP.md) · [选片样张与打印](docs/PRINTING.md) · [机型与格式支持](docs/CAMERAS.md) |
| **工作区与设计** | [工作区、视图与多屏规范](docs/WORKSPACES.md) · [界面设计体系](docs/STUDIO_DESIGN.md) · [编辑工具与对焦显示](docs/EDITOR.md) · [编辑控件规格](docs/EDITOR_COMPONENTS.md) |
| **工程与路线图** | [构建与测试指南](docs/DEVELOPMENT.md) · [显影引擎架构](docs/ENGINE_PROVIDER.md) · [开发路线图](docs/PLAN.md) · [项目进度总览](docs/STATUS.md) · [兼容性验收标准](docs/PARITY.md)（[60 项验收表](docs/PARITY_MATRIX.csv)）· [独立工作流清单](docs/INDEPENDENT_WORKFLOWS.md) · [开源依赖](docs/OPEN_SOURCE.md) |

---

## 声明与许可

NefKon 是独立开发的软件项目，与 Nikon 无隶属或授权关系；当前实现不依赖或调用 Nikon 专有 SDK。项目自身的开源许可协议尚在确定中；第三方依赖沿用各自原有许可，详见安装包内的 `ThirdPartyNotices.txt` 与[开源依赖说明](docs/OPEN_SOURCE.md)。
