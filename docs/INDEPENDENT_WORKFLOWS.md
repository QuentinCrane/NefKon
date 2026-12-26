# 独立工作流能力与验证清单

[返回首页](../README.md) · [上手指南](GUIDE.md) · [构建与测试](DEVELOPMENT.md) · [60 项验收表](PARITY_MATRIX.csv)

本页汇总 NefKon 不依赖任何原厂专有组件即可独立运行的端到端工作流，以及对应的 Windows 实机回归验证入口。

---

## 1. 独立工作流验证矩阵

所有脚本均在隔离副本或合成测试图上启动真实桌面窗口，并在结束后校验原片 SHA-256 未发生任何改动：

| 工作流 | 已验证能力 | 自动化验证脚本 |
| --- | --- | --- |
| **照片导入与模板套用** | 递归复制支持格式、跳过同名文件、保留目录层级、按参考 RAW 生成独立配方（不带入星级/标签）、套用 XMP 预设 | [check-utilities.ps1](../scripts/windows/check-utilities.ps1) · [check-menus.ps1](../scripts/windows/check-menus.ps1) · [check-xmp-presets.ps1](../scripts/windows/check-xmp-presets.ps1) |
| **文件管理与相册** | 新建文件夹、跨目录虚拟相册与重启恢复、独立保护拒绝重命名、复制与配方跟随改名、关键字筛选、另存为独立副本 | [check-utilities.ps1](../scripts/windows/check-utilities.ps1) · [check-albums.ps1](../scripts/windows/check-albums.ps1) · [check-menus.ps1](../scripts/windows/check-menus.ps1) |
| **多视图与连拍审片** | 六种主视图、全屏与返回、双/四图 100% 联动与独立平移、三屏原生副窗；连拍工作台时间分组、跨批固定、一键换候选、整组微调与 32 步整组撤销/重做 | [check-views.ps1](../scripts/windows/check-views.ps1) · [check-culling.ps1](../scripts/windows/check-culling.ps1) · [check-multi-monitor.ps1](../scripts/windows/check-multi-monitor.ps1) |
| **独立局部与色彩编辑** | 独立动态明暗、可复现种子颗粒、8 个局部羽化控制点与克隆斑点、白平衡预设、四通道自由曲线、CIE Lab/LCh、肤色调整、手动畸变/暗角/透视与对焦框坐标联动、裁切旁路、负片、具名版本与选择性粘贴 | [check-editor-local.ps1](../scripts/windows/check-editor-local.ps1) · [check-editor-advanced.ps1](../scripts/windows/check-editor-advanced.ps1) · [check-editor-geometry.ps1](../scripts/windows/check-editor-geometry.ps1) · [check-editor-focus.ps1](../scripts/windows/check-editor-focus.ps1) |
| **元数据与隐私保护** | 17 项 XMP/IPTC 本地保存与另存副本（保留未知 XML 与多语言）；可选 8 项标准拍摄 EXIF 白名单（机身/镜头/时间/ISO/快门/光圈/焦距，导出方向规范为 1，不复制 GPS、序列号与 MakerNote）；信息页 GPS 折叠后按需本地读取；本地 MP4/MOV/M4V 时长与画面尺寸读取 | [check-xmp-delivery.ps1](../scripts/windows/check-xmp-delivery.ps1) · [check-metadata-export.ps1](../scripts/windows/check-metadata-export.ps1) · [check-local-location-video.ps1](../scripts/windows/check-local-location-video.ps1) |
| **高级导出与容错队列** | JPEG 质量、TIFF 8/16 位与 LZW、长/短边缩放、嵌入 sRGB ICC、分层保留原目录、批次子目录、前缀与连续编号、临时文件原子防覆写提交、强制退出后重启手动续传与安全取消 | [check-preferences-export.ps1](../scripts/windows/check-preferences-export.ps1) · [check-export-folders.ps1](../scripts/windows/check-export-folders.ps1) · [check-export-queue.ps1](../scripts/windows/check-export-queue.ps1) · [check-export-recovery.ps1](../scripts/windows/check-export-recovery.ps1) · [check-batch-cancel.ps1](../scripts/windows/check-batch-cancel.ps1) |
| **幻灯片与打印样张** | 多选/筛选全屏放映、四种转场、单曲 WAV/MP3 配乐、循环与结束页重播、退出恢复原视图；A4/A5 选片联系样张 PDF、排版设置保存、过密拦截与系统打印对话框取消 | [check-slides.ps1](../scripts/windows/check-slides.ps1) · [check-print.ps1](../scripts/windows/check-print.ps1) |

---

## 2. 核心渲染单机基准参考

在本地 Z30 样片（`DSC_4301.NEF`，`5568 × 3712`）上运行 30 轮无界面纯 CPU 内存渲染基准（`nefkon-lab bench DSC_4301.NEF 30`，未清空系统磁盘缓存，不含文件编码与屏幕绘制开销）：

| 阶段 | 中位数 (p50) | 第 95 百分位 (p95) |
| --- | ---: | ---: |
| 重新准备预览管线 (`prepare preview`) | `351.5 ms` | `405.2 ms` |
| 热缓存预览渲染 (`warm preview render`) | `72.8 ms` | `75.0 ms` |
| 热缓存全尺寸 16 位 RGB 渲染 (`warm full RGB16`) | `655.7 ms` | `682.8 ms` |

桌面端 30 轮端到端操作与千张目录筛选性能见[预览版说明](PREVIEW.md#桌面响应性能基准)。

---

## 3. 隐私与交付安全边界

- **本地数据隔离**：添加/移除收藏夹即时落盘独立设置，其余偏好显式保存；全程不修改 NX Studio 自身偏好，未建立同步关联时绝不触碰原厂旁文件。
- **元数据脱敏默认**：高级导出默认关闭 XMP 嵌入，可选 EXIF 白名单默认剔除 GPS、序列号与 MakerNote；GPS 坐标仅在用户于信息页手动展开时本地读取，不写入普通日志、不发起任何网络请求。
- **原厂差距边界**：上述全部独立能力通过实测不代表达成 NX Studio 1:1 色彩与全参数互通，正式版门槛仍以 [PARITY_MATRIX.csv](PARITY_MATRIX.csv) 为准。
