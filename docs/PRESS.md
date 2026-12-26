# 产品简介与媒体素材

[项目主页](https://github.com/QuentinCrane/NefKon) · [封面横幅](media/cover.png) · [四图比较界面](media/compare.png) · [单图工作区](media/workspace.png)

## 一句话定位

- **中文**：**NefKon** 是一款基于 Rust 独立开发的 Windows 轻量级本地 RAW 审片与无损修图工作台，面向尼康 NEF/NRW 与 NX Studio 工作流用户——既支持边试调边判断底片去留，也提供完整的日常调色、对比与交付能力。
- **English**：**NefKon** is a fast, independent Rust RAW culling & non-destructive photo workspace for Windows, built as a lightweight companion and daily alternative for Nikon NEF/NRW and NX Studio workflows.

## 适用人群与常见场景

- **寻找更轻快的尼康工坊（NX Studio）日常备选**：习惯 NX Studio 的目录、画布和调整分区，希望更专注于连拍审片、多图 100% 联动检焦及独立修图。
- **高频连拍与边调边筛用户**：不想在看图器和修图软件之间反复切换，希望直接拉动 RAW 曝光、阴影与色温来判断底片是否值得保留。
- **注重文件安全与跨软件衔接的摄影师**：原片只读，独立可读配方存放在本地目录，同时支持核对 `.nksc` 旁文件差异及 Z30 旁文件有限同步。

## 产品简介

拍完几百张 RAW 回到电脑前，很多略微欠曝、反差偏大或构图稍偏的片子，光靠看图软件扫一眼很难判断该留还是该删——只有顺手拉一下曝光、阴影、白平衡和裁切，才能立刻确认这张底片还有没有保留意义。

**NefKon 围绕这个实际工作流设计**：先试调、检焦、定去留；留下的照片直接进入常规精修和导出。

- **边调边筛，当场定去留**：在单图、双图、四图或**连拍审片工作台**里，固定一张候选照片在第一格、其余三格翻页轮换，开启 100% 联动同步检焦；同时直接对单张或整组试调曝光、阴影、亮部、对比度和色温。觉得整组加亮过了头，点击「撤销整组微调」只回退参数，保留刚刚逐张打上的星级和颜色标签。
- **不止于审片，覆盖日常精修**：内置日常无损编辑工具——独立 RAW 显影、四通道自由曲线、CIE Lab/LCh、局部羽化控制点与克隆修复、手动镜头与透视校正、负片转换与具名版本，同样支持 JPEG/TIFF 无损编辑与多屏对比。无论是作为快速初筛工具，还是直接完成日常调色与出片，都能顺手衔接。
- **用 RAW 内嵌预览估算调色起点**：采用独立 Rust 显影引擎，默认无损保存配方；还支持从当前 RAW 自带的内嵌预览[估算机内观感](CAMERA_FIT.md)，不必另拍 JPEG 即可获得可继续调整的机内观感起点（不等同于原厂显影）。
- **兼容既有整理习惯**：默认提供贴近传统尼康桌面工作区的操作布局，并支持核对 `.nksc` 旁文件差异及 Z30 旁文件的曝光、星级与九色标签有限同步，写入前自动备份，尊重原有文件记录（见[Z30 选片与曝光同步](EXPOSURE_SYNC.md)）。
- **元数据与批量交付**：支持 [XMP/IPTC 预设](XMP.md)导入套用与成片嵌入；支持按原目录层级[递归批量导出](GUIDE.md#按文件夹批量交付)与断点续导；可一键发起带转场配乐的[全屏幻灯片](GUIDE.md#全屏播放选片)，也能排成[带文件名和拍摄参数的选片样张 PDF](PRINTING.md)，方便和客户或同伴直接按文件名定稿。

## 产品边界与适用场景

- **直接用 NefKon**：已支持的 Nikon NEF/NRW、JPEG 或 TIFF 的常规选片与独立调色、局部修图、XMP/IPTC 整理、分层批量导出和选片样张。
- **继续用 NX Studio**：需要百分之百原厂 Picture Control / Flexible Color 色彩、原厂自动镜头校正、HDR/HLG、HEIF、NEFX 像素位移合成或 Nikon Z 8 高效率压缩 NEF 的场景。
- **当前验证范围**：preview.13 的端到端工作流主要以 Nikon Z 30 14 位 NEF 实测，其他机型请对照[机型与格式](CAMERAS.md)。NefKon 为独立开发，不调用 Nikon 专有 SDK，与 Nikon 无隶属关系。

## 项目视觉素材

| 素材文件 | 推荐用途 | 画面说明 |
| --- | --- | --- |
| [cover.png](media/cover.png) | 仓库首页、文章题图、版本公告 | NefKon 品牌标识与飞行中的翠鸟视觉横幅（AI 生成演示素材） |
| [compare.png](media/compare.png) | 连拍审片与四图对比介绍 | Studio 现代工作区实机截图，展示四图并排浏览与右侧调整栏 |
| [workspace.png](media/workspace.png) | 上手教程与工作区概览 | 工坊布局实机截图，展示左侧目录、竖向胶片与单图画布 |

*界面截图均取自 Windows 版 NefKon 实机运行画面；画面中的翠鸟示例照片为演示用合成 JPEG。撰写评测或展示 RAW 显影色彩及机型兼容性时，请另行采用具备明确授权的真实相机 RAW 样片并注明拍摄与导出参数。*

## GitHub 仓库元信息建议

为了便于用户在搜索「尼康工坊替代 / 备选」「NX Studio alternative」「Nikon NEF RAW editor」时找到项目，建议在 GitHub 仓库主页同步配置以下简介与标签：

- **Description**：`Fast, independent Rust RAW culling & non-destructive photo workspace for Windows — lightweight Nikon NEF/NRW & NX Studio workflow alternative.`
- **Topics**：`nikon` `nef` `nrw` `nx-studio` `raw-editor` `photo-culling` `rust` `windows`

## 社区发帖参考

**标题：** 给尼康工坊（NX Studio）用户的轻量备选：用 Rust 做一个能边调 RAW 边筛片的本地工具

**正文：**

平时拍完连拍，我不太想先在浏览器里把照片打星删完，再打开修图软件才发现有些欠曝的底片其实拉得回来。于是做了 NefKon，一个用 Rust 独立开发的 Windows RAW 审片与无损修图工作台。

固定一张候选和另外三张轮换比较，100% 联动看眼睛和焦点；曝光、阴影、白平衡和构图可以在选片时直接试调，整组调错了还能撤销而不丢掉之后打的星级。选好照片也不用换窗口，曲线、局部控制点、克隆修复、手动镜头校正、元数据和批量导出都能继续做。

目前主要用 Nikon Z 30 NEF 验证，其他机型和压缩模式见项目说明。它不是原厂显影引擎；如果要完全一致的 Picture Control 色彩、特殊 RAW 格式或原厂镜头自动校正，我仍建议用 NX Studio。

项目：[NefKon](https://github.com/QuentinCrane/NefKon)（当前源码预览阶段；预编译包尚未公开发行）。
