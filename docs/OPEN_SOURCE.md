# 与尼康工坊相关的开源项目

## 已进入 Cargo 工作区

| 项目 | 用途 | 当前边界 |
| --- | --- | --- |
| [dnglab / rawler](https://github.com/dnglab/dnglab) | NEF 传感器解码、内嵌图、TIFF 标签、去马赛克与相机矩阵 | 0.8.0，清单声明 LGPL-2.1。将算法与接口隔开，分发前核对链接、重链接和源码提供等要求。 |
| [image](https://github.com/image-rs/image) | TIFF、JPEG 编解码，读取和嵌入 ICC | 编码器嵌入 ICC 与执行色彩转换是两步。实验路径只编码 sRGB。 |
| [roxmltree](https://github.com/RazrFalcon/roxmltree) | 用 XML 名字空间解析 XMP 和内层 NineEdits | 按字节定位已验证的曝光值，保留其他字段原文。 |
| [RustCrypto sha2](https://github.com/RustCrypto/hashes) | 核对原片、曝光之外的记录和原始备份 | 仅用于内容校验，不能验证文件来源。 |
| [egui / eframe](https://github.com/emilk/egui) | 桌面窗口、控件和 wgpu 画布 | 显影基线依然由 CPU 计算。 |

## 优先对照

| 项目 | 可以直接借鉴的部分 | 复核方式 |
| --- | --- | --- |
| [nksc-edit](https://github.com/pzychotic/nksc-edit) | MIT，曝光、旋转、裁切、白平衡的 XML 结构和改写范围 | 对一份独立副本执行导出 XML，对照 Rust 读取结果。写入前后逐字节比较未编辑区域，再经原厂重开、续修。 |
| [ExifTool](https://github.com/exiftool/exiftool) | [Nikon 标签目录](https://exiftool.org/TagNames/Nikon.html) 及 XMP-nine、XMP-ast、MakerNote | 独立核对压缩、拍摄参数、评级和标签。单个命名空间中的零值须与其他记录及原厂显示交叉比对。 |
| [DarkBridge](https://github.com/fmezou/darkbridge) 和 [nkscgeosync](https://github.com/a-roach/nkscgeosync) | GPL 系列，跨软件附属记录与地理数据同步 | 参考缺文件、孤立记录和字段迁移测试。保持为外部对照，不直接合并源码。 |
| [nikon-flexible-color-picture-control](https://github.com/ssssota/nikon-flexible-color-picture-control) | MIT，TypeScript 的 NP3 读写 | 生成自有参数的文件，双向读写，比较曲线节点和颜色编辑器，再由原厂导入验证。 |
| [NikonPictureControlsDev](https://github.com/horshack-dpreview/NikonPictureControlsDev) | NCP 曲线、线性响应实验思路 | 用自建灰阶和折线测高光、黑位、量化，单独检查预设的使用条件。 |
| [nikon-picture-control-matcher](https://github.com/gerard662/nikon-picture-control-matcher) | MIT，色卡色块、固定显影条件和参数扫描方法 | 其调用原厂渲染的方案依赖 macOS。Windows 单独采集 1.11.0 的原厂输出，结果按全图像素裁决。 |
| [NikonRawView](https://github.com/rayfalling/NikonRawView) | 利用真实 RAW 与相机 JPEG 配对分析颜色 | 现有十张同名 JPEG 来自内嵌图，不能充当独立直出对照。 |
| [LibRaw](https://github.com/LibRaw/LibRaw) 与 [RawSpeed](https://github.com/darktable-org/rawspeed) | 替代解码器和机型数据 | 逐张比较原始采样、行列、黑白电平、有效区域，遇到差异先核对对齐与缩放。 |
| [darktable camera-support](https://github.com/darktable-org/camera-support) 与 [img2nef](https://github.com/horshack-dpreview/img2nef) | 机型清单生成与合成 NEF 测试 | 合成图只定位算法差异，机型验收需要真实 RAW。 |

外部项目列入对照清单不代表其代码或素材已引入。引入新依赖前登记版本、许可证、来源和可复现测试。第三方预设、镜头数据库、色彩配置及相机样本各自核验。没有项目级授权时保留外部链接。

### 本轮实际使用的公开规格
根据 [ExifTool Nikon 标签表](https://exiftool.org/TagNames/Nikon.html)和[公开字段定义](https://github.com/exiftool/exiftool/blob/master/lib/Image/ExifTool/Nikon.pm)，独立读取明文拍摄信息。使用 MakerNote 内部 TIFF 字节序，读取白平衡模式（0x0005）、微调（0x003F，旧字段 0x000B）、自动色温（0x004F）、画幅（0x001B）、RAW 大小档位（0x003E）、有效区域（0x0045）及快门类型（0x0034）。标准曝光补偿来自 EXIF 0x9204。源元数据只读，未扩展导出白名单。用本机原片和原厂截图核对，未引入 ExifTool 代码或运行时。

[ExifTool Nikon AFInfo2V0300 字段表](https://exiftool.org/TagNames/Nikon.html#AFInfo2V0300) 给出了 AF 记录的参考画幅、中心坐标和区域宽高。此版只读已识别的明文字段，不使用 ExifTool 二进制或拷贝其实现；用本机 Z30 的 10 个 NEF 和方向映射测试核对。它解决的是元数据定位，不是工坊的色彩显影一致性。
