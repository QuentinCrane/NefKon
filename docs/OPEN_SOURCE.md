# 开源依赖与技术参考

[返回首页](../README.md) · [显影引擎架构](ENGINE_PROVIDER.md) · [构建与测试](DEVELOPMENT.md)

本文档列出 NefKon 工作区已集成的核心开源组件，以及在研究公开图像格式与摄影工作流时参考的外部开源生态项目。

---

## 1. 工作区核心开源依赖

[收集脚本](../scripts/common/collect-notices.ps1)按目标平台读取 Cargo 元数据。Windows 发行包的 `ThirdPartyNotices.txt` 和 Android 包内的 `assets/ThirdPartyNotices.txt` 列出 Rust 依赖与许可文本。三端源码及 [Cargo.lock](../Cargo.lock) 可用于核对版本和重新构建。

| 组件 | 作用 | 许可与工程注意事项 |
| --- | --- | --- |
| [dnglab / rawler](https://github.com/dnglab/dnglab) (`0.8`) | NEF/NRW 传感器解码、内嵌预览读取、TIFF 标签、去马赛克与相机矩阵 | 声明为 **LGPL-2.1**；已在架构上与显影接口隔离，公开发行二进制前需核对静态/动态重新链接及源码提供要求 |
| [image](https://github.com/image-rs/image) (`0.25`) | JPEG、TIFF、PNG 编解码与 ICC 读写 | 默认按 sRGB 输出。编码时嵌入所选配置 |
| [moxcms](https://github.com/awxkee/moxcms) (`0.8.2`) | 普通图片内嵌 ICC 的 RGB16 输入转换与高级导出可选的输出转换 | BSD-3-Clause 或 Apache-2.0。自选输出配置由用户明确指定，仓库和安装包不附带工坊的配置文件 |
| [roxmltree](https://github.com/RazrFalcon/roxmltree) (`0.21`) | 基于 XML 命名空间解析 XMP 与内层 `NineEdits` | 支持按精确字节范围定位并替换已验证字段，保持其余原文不变 |
| [RustCrypto / sha2](https://github.com/RustCrypto/hashes) (`0.10`) | 校验原片、旁文件未修改区与备份完整性 | 仅用于文件防误改与一致性校验 |
| [egui / eframe](https://github.com/emilk/egui) (`0.33`) | 桌面窗口、界面控件与 `wgpu` 硬件绘制画布 | 桌面使用 GPU 绘制，Apple 芯片还可通过 Metal 加速部分显影步骤 |

---

## 2. 外部生态与格式研究参考

下表记录格式研究和交叉验证时参考的工具。Android 的 Kotlin 与 Compose 版本见[工程配置](../apps/android/app/build.gradle.kts)，维护宣传图使用的工具见[媒体素材](PRESS.md)。

| 项目 | 许可 | 参考价值与对照方式 |
| --- | --- | --- |
| [ExifTool](https://github.com/exiftool/exiftool) | Artistic / GPL | [Nikon 标签表](https://exiftool.org/TagNames/Nikon.html)及 XMP-nine、XMP-ast、MakerNote 公开定义，用于交叉核对拍摄参数与压缩标识 |
| [nksc-edit](https://github.com/pzychotic/nksc-edit) | MIT | 参考曝光、旋转、裁切与白平衡的 XML 结构；写入校验采用逐字节比对与原厂重启复核 |
| [DarkBridge](https://github.com/fmezou/darkbridge) / [nkscgeosync](https://github.com/a-roach/nkscgeosync) | GPL 系列 | 参考跨软件旁文件同步中的缺文件、孤立记录与字段迁移边界用例（仅作外部参照） |
| [nikon-flexible-color-picture-control](https://github.com/ssssota/nikon-flexible-color-picture-control) | MIT | 参考 `.NP3` 文件结构与双向读写校验方法 |
| [NikonPictureControlsDev](https://github.com/horshack-dpreview/NikonPictureControlsDev) | 开源研究 | 参考 `.NCP` 曲线与线性响应实验思路 |
| [nikon-picture-control-matcher](https://github.com/gerard662/nikon-picture-control-matcher) | MIT | 参考色卡色块采样与参数扫描方法 |
| [LibRaw](https://github.com/LibRaw/LibRaw) / [RawSpeed](https://github.com/darktable-org/rawspeed) | LGPL / CDDL / LGPL | 作为备用解码器与机型参数对照（核对有效区域、黑白电平与行列对齐） |
| [darktable camera-support](https://github.com/darktable-org/camera-support) / [img2nef](https://github.com/horshack-dpreview/img2nef) | 开源工具 | 参考机型支持矩阵维护与合成 NEF 算法定位方法 |
| [NikonRawView](https://github.com/rayfalling/NikonRawView) | 开源参考 | 参考真实 RAW 与机内直出 JPEG 的色彩配对分析思路 |

---

## 3. 独立解析的公开尼康字段说明

依据 [ExifTool Nikon 标签文档](https://exiftool.org/TagNames/Nikon.html)与公开字段定义，NefKon 在纯 Rust 中独立只读解析以下明文信息（未引入 ExifTool 代码或运行时，也不将 MakerNote 写入导出成片）：

- **拍摄参数**（使用 MakerNote 内部 TIFF 字节序）：白平衡模式（`0x0005`）、白平衡微调（`0x003F` / 旧字段 `0x000B`）、自动色温（`0x004F`）、画幅（`0x001B`）、RAW 尺寸档位（`0x003E`）、有效区域（`0x0045`）、快门类型（`0x0034`），以及标准 EXIF 曝光补偿（`0x9204`）。
- **对焦区域**：依据 [AFInfo2V0300 公开字段表](https://exiftool.org/TagNames/Nikon.html#AFInfo2V0300) 读取参考画幅、对焦中心坐标与区域宽高，已在本地 10 张 Z30 NEF 及方向映射测试中验证。
- **优化校准**依据 [ExifTool 的 Nikon PictureControl3 字段定义](https://github.com/exiftool/exiftool/blob/master/lib/Image/ExifTool/Nikon.pm#L3720-L3814) 读取 `0x0023` 中的名称、基础配置以及可识别的四分之一步进对比度、亮度、饱和度和色相。仅处理本次实测的 108 字节、`03000300` 开头的记录。程序不读取自定义曲线载荷，也不调用厂商显影库。
