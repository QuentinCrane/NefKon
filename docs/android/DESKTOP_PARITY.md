# NefKon 桌面与安卓工作区差异及修缮记录

基线为主分支 7ee4880 的 Windows、macOS preview.17 和 Android 1.0.2。平板在 Android 1.1.0（5）改用多栏工作区。Android 1.2.0（6）将同一工作区扩展到手机，并统一两种设备的 Studio 控件。当时按已有 Studio 截图和源码核对，未重新运行 Windows 或 macOS。下方桌面示意图随后更新为采用新版标志的 macOS 工作区。

| 桌面单图 | 安卓平板单图 |
| --- | --- |
| ![桌面工作区](../media/workspace.png) | ![平板工作区](../media/android-tablet.png) |

[平板竖屏](../media/android-portrait.png) · [平板四图](../media/android-compare.png) · [原版安卓调整界面](../media/android.png) · [桌面四图](../media/compare.png)

## 1.4.0 四阶段 Android 完善记录（versionCode 11）

- **第一阶段（稳定性与无损交接）**：
  - 新增 [`ThermalBudget.kt`](../../apps/android/app/src/main/java/io/github/quentincrane/nefkon/ThermalBudget.kt)、[`SessionRecovery.kt`](../../apps/android/app/src/main/java/io/github/quentincrane/nefkon/SessionRecovery.kt) 与 [`EditHistory.kt`](../../apps/android/app/src/main/java/io/github/quentincrane/nefkon/EditHistory.kt)，消除拖动滑杆时的主线程全量 TOML 编解码开销，支持 64 步会话内编辑撤销/重做、切后台草稿落盘恢复及按内存/温度档位自适应预览预算（导出始终全精度）。
  - 升级 [`Archive.kt`](../../apps/android/app/src/main/java/io/github/quentincrane/nefkon/Archive.kt)（SQLite v3：新增 `favorite` 收藏与 `presets` 表）、[`Library.kt`](../../apps/android/app/src/main/java/io/github/quentincrane/nefkon/Library.kt) 与 [`Transfer.kt`](../../apps/android/app/src/main/java/io/github/quentincrane/nefkon/Transfer.kt)：扫描目录同步载入桌面端 `NefKon Edits/`、`NefKon Versions/` 与 `NefKon Metadata/`（修复未改照片二次桌面同步不刷新的问题）；补齐双向 ZIP 配方包导入（SHA-256 校验、防路径穿越、本地修改冲突保护）和直接写入桌面侧车目录。
- **第二阶段（显影辅助、降噪与色彩管理）**：
  - 升级 [`crates/android-bridge/src/lib.rs`](../../crates/android-bridge/src/lib.rs) 并拆分 [`cancel.rs`](../../crates/android-bridge/src/cancel.rs) 与 [`tone_assist.rs`](../../crates/android-bridge/src/tone_assist.rs)，新增 `developTomlEx`、`exportTomlEx`、`cancelDevelop`、`validateIcc`、`parseXmp`、`analyzeTone` JNI 入口；在 [`crates/core/src/color.rs`](../../crates/core/src/color.rs) 补充确定性 `srgb_icc()` 与 `Target::from_bytes`。
  - 新增 [`ColorManagement.kt`](../../apps/android/app/src/main/java/io/github/quentincrane/nefkon/ColorManagement.kt) 与 [`DenoiseAdvisor.kt`](../../apps/android/app/src/main/java/io/github/quentincrane/nefkon/DenoiseAdvisor.kt)：广色域屏幕可开启 Display P3 预览；JPEG / 8&16 位 TIFF 导出支持 sRGB、Display P3、Adobe RGB (1998) 及自选矩阵/曲线 RGB ICC 并嵌入；新增高光/暗部溢出警示叠层、自动影调、按 ISO 推荐降噪参数与可中断回滚的 `DenoiseTransaction`。
- **第三阶段（专业工作流与全局交互）**：
  - 新增 [`LocalGeometry.kt`](../../apps/android/app/src/main/java/io/github/quentincrane/nefkon/LocalGeometry.kt)，精确复现 `crates/core/src/render.rs::local_position` 与 `CameraFit::map`，在 [`Review.kt`](../../apps/android/app/src/main/java/io/github/quentincrane/nefkon/Review.kt) 实现画布直接拖拽控制点与克隆源/目标手柄及羽化蒙版叠层开关。
  - 新增 [`ColorGradingPanel.kt`](../../apps/android/app/src/main/java/io/github/quentincrane/nefkon/ColorGradingPanel.kt)、[`Presets.kt`](../../apps/android/app/src/main/java/io/github/quentincrane/nefkon/Presets.kt)、[`QueueDialog.kt`](../../apps/android/app/src/main/java/io/github/quentincrane/nefkon/QueueDialog.kt)、[`SettingsDialog.kt`](../../apps/android/app/src/main/java/io/github/quentincrane/nefkon/SettingsDialog.kt) 与 [`Motion.kt`](../../apps/android/app/src/main/java/io/github/quentincrane/nefkon/Motion.kt)，升级 [`Inspector.kt`](../../apps/android/app/src/main/java/io/github/quentincrane/nefkon/Inspector.kt)、[`CurveEditor.kt`](../../apps/android/app/src/main/java/io/github/quentincrane/nefkon/CurveEditor.kt)、[`PhoneWorkspace.kt`](../../apps/android/app/src/main/java/io/github/quentincrane/nefkon/PhoneWorkspace.kt)、[`TabletWorkspace.kt`](../../apps/android/app/src/main/java/io/github/quentincrane/nefkon/TabletWorkspace.kt) 与 [`MainActivity.kt`](../../apps/android/app/src/main/java/io/github/quentincrane/nefkon/MainActivity.kt)：实现常用/全部/原厂三层参数、三向色轮分级、曲线背景直方图与坐标提示、内置与自定义预设、具名版本重命名与并排对照、百张级批量任务队列管理器、五页设置弹窗、统一可中断过渡动画与平板外接键盘快捷键。
- **第四阶段（工程与自动化回归）**：
  - 新增 [`scripts/android/check-android.ps1`](../../scripts/android/check-android.ps1) 与 [`scripts/android/soak-android.ps1`](../../scripts/android/soak-android.ps1)，并在 [`Phase1To4SuiteTest.kt`](../../apps/android/app/src/test/java/io/github/quentincrane/nefkon/Phase1To4SuiteTest.kt) 与 [`crates/core/tests/android_delivery.rs`](../../crates/core/tests/android_delivery.rs) 中建立跨语言局部坐标参考向量、色彩 ICC 往返、Z 30 NEF 显影+降噪+取消+P3 导出及百张批量同步回归测试。
  - **1.4.0 实测验证**：`cargo check --locked -p nefkon-android`（`arm64-v8a` + `x86_64`）0 警告通过；Rust 桥接与核心相关测试 23/23 通过（含跨语言 TOML 双向往返）；Android JVM 单元与互操作测试 46/46 通过；Kotlin 编译 0 警告、`lintDebug` 0 错误；双 ABI `app-debug.apk`（59,076,353 字节）通过 `zipalign -c -P 16 4` 与 16 KB ELF 页对齐校验。实体 ARM64 手机/平板 30 分钟长测、读卡器热插拔与物理屏 P3 观感仍待实机连接后通过 `soak-android.ps1` 验收。

## 1.3.0 与 Windows 版本内容同步（versionCode 8）

- **协议与核心升级**：将 [Android 原生桥接](../../crates/android-bridge/src/lib.rs) 与 [Recipe.kt](../../apps/android/app/src/main/java/io/github/quentincrane/nefkon/Recipe.kt) 从 30 项位置参数升级为与桌面完全一致的 **v2 TOML 协议**（复用 `crates/core/src/recipe.rs` 的 `decode_toml` / `encode_toml`），完整兼容 1.0.x 与 1.2.x 旧 SQLite 配方与导出队列；支持 NEF、NRW、JPEG、TIFF 与 PNG（含内嵌 RGB ICC → sRGB 转换），扫描目录时可自动只读载入同目录桌面 `NefKon Edits/*.toml`。
- **完整编辑能力与双布局**：在 [Inspector.kt](../../apps/android/app/src/main/java/io/github/quentincrane/nefkon/Inspector.kt)、[CurveEditor.kt](../../apps/android/app/src/main/java/io/github/quentincrane/nefkon/CurveEditor.kt) 与 [PhoneWorkspace.kt](../../apps/android/app/src/main/java/io/github/quentincrane/nefkon/PhoneWorkspace.kt) 中同步了 Windows 的**尼康工坊 / Lightroom 双面板布局**、工具搜索、自定义工具排序、本机常用工具推荐、总旁路与分组旁路开关；补齐 8 种白平衡预设 / 色温 K / 画面灰点吸管、快速锐化 / 中等锐化（纹理）、交互式四通道自由/平滑样条曲线与色阶、色相旋转、肤色色域、传统 Bayer RAW 降噪、颗粒种子、8 控制点 / 8 克隆补丁画面点选、比例预设裁剪（单边 95%）、顺/逆时针旋转、矫正角度、水平/垂直透视、**机内观感估算（CameraFit 全部子开关）**、负片转换、具名版本与 17 项 XMP / IPTC。
- **审片、叠层与交付**：在 [Review.kt](../../apps/android/app/src/main/java/io/github/quentincrane/nefkon/Review.kt)、[Dialogs.kt](../../apps/android/app/src/main/java/io/github/quentincrane/nefkon/Dialogs.kt)、[TabletWorkspace.kt](../../apps/android/app/src/main/java/io/github/quentincrane/nefkon/TabletWorkspace.kt) 与 [MainActivity.kt](../../apps/android/app/src/main/java/io/github/quentincrane/nefkon/MainActivity.kt) 中补齐网格/列表视图、同名 RAW + JPEG 配对、Windows 十色标签、保护标记、组合筛选、多选批量打标与撤销、拍摄信息卡、AFInfo2 对焦框、参考网格、图上直方图、固定快照对比、选择性粘贴、批量调色及撤销、连拍审片工作台，以及可调质量 JPEG / 8&16 位 TIFF（含 Lanczos3 缩放、白名单 EXIF、嵌入 XMP）和带版本与 XMP 的桌面配方包。
- **1.3.0 实测验证**：
  - `cargo test --locked -p nefkon-core`（含新增的 `android_v2_toml_recipe_decodes_cleanly_in_desktop_core`）183 项通过、0 失败；Android `testDebugUnitTest` 全部通过（覆盖 1.0.x/1.2.x 旧配方迁移、全字段 v2 TOML + CameraFit 往返、自然三次样条、选择性粘贴与批量调色撤销、95% 裁切约束、拍摄信息卡、连拍分组与导出选项）。
  - `scripts/android/package.ps1` 构建并校验 `NefKon-1.3.0-android.apk`（`lintRelease` 0 错误，通过原发布证书 SHA-256、`arm64-v8a` + `x86_64`、16 KB APK 与 ELF 对齐检查），已发布至 `artifacts/android/NefKon-1.3.0-android.apk`。
  - 在 Android x86_64 模拟器实测：1.0.2 → 1.3.0 覆盖升级、PNG + Nikon Z 30 NEF/JPG 与桌面端 `NefKon Edits/DSC_4305.JPG.toml` 自动只读同步、RAW+JPEG 配对、手机竖屏与平板 1280×800 dp 双布局切换、拍摄信息卡 + AFInfo2 对焦框 + 网格、四通道曲线、Z 30 NEF 机内观感估算（自动识别 `[PT] 人像` 并启用色调/精细颜色/低对比人像鲜艳补偿）、连拍审片工作台、组合筛选，以及原尺寸 5568×3712 JPEG 导出（8.65 MB，回读验证白名单 EXIF 含机型/镜头/时间/NefKon 软件标记且不含定位），全程 `logcat` 零崩溃。
  - **仍留待真机或桌面专属边界**：依赖外部 Python/ONNX 运行时的 AI 降噪（安卓端保留导入的桌面字段并安全忽略本地 AI 执行）、尼康 `.nksc` 旁文件写回、多显示器与打印/幻灯片、以及 ARM64 实机外接读卡器续航与多指触控手感。

## 1.2.1 控件与触屏

- 对齐 [Windows 工具栏](../../apps/desktop/src/studio.rs) 和 [参数行](../../apps/desktop/src/components.rs)。普通按钮静止时只显示线条图标或文字，按下时显示圆角底。面板开关分列两端，模式居中，画布操作和缩放分组。选中的工作区和手机调整分组都使用橙色短下划线。
- [公用控件](../../apps/android/app/src/main/java/io/github/quentincrane/nefkon/Inspector.kt)将 48 dp 按钮触控范围与图形尺寸分开。数值框用深底和等宽数字，滑块直径平时为 10 dp，拖动时放大并显示外圈。点数值归零，平板参数行有至少 288 dp 可用宽度时另显示单项复位图标。
- 平板的照片风格选择框占满可用宽度，默认展开曝光补偿。手机保留单行微调和底部或侧边工具区。图标保留中文读屏名称。
- 本页的新版安卓截图来自 1.2.1 调试包。API 36 x86_64 模拟器上用同一组照片核对了手机与平板横竖屏、双图与四图、滑杆拖动、单项复位、换片提示和保存后返回。五项单测通过，发布构建通过原签名、双架构和 16 KB 对齐检查，lint 为 0 错误、12 警告。ARM64 真机的多指操作仍待验证。

## 1.2.0 手机工作区

[手机竖屏](../media/android-phone.png) · [手机横屏](../media/android-phone-wide.png) · [基准对比](../media/android-phone-compare.png)

- 手机与平板共享筛选、当前照片、显影、保存提示和历史记录。手机把 30 个数值控件分成七组。竖屏按可见高度分配预览和滑杆空间，短窗口使用下拉分组。横屏工具在右侧，手机双图支持按住 A 的标题临时查看基准。
- 1.2.0 在 API 36 模拟器实测手机 1080 × 2400、2400 × 1080、840 × 1493 像素和两种平板方向。五项单测通过，含手机分组覆盖及画布空间检查。发布版 lint 检查为 0 错误、12 警告。未验证 ARM64 实机多指手感。

## 1.1.0 平板交付与仍有差异的操作

下表以用户可执行的操作为单位。桌面自身尚无实现的菜单占位（如像素变化合并）不列为安卓缺口。仓库原有 PARITY_MATRIX.csv 记录的是与 NX Studio 的比较，统计口径不同。验收结果单列于文末，未列为实测的条目来自代码对照。

| 操作 | 电脑端 | 安卓 1.0.2 → 1.1.0 | 后续验收重点 |
| --- | --- | --- | --- |
| 工作区 | Studio 三栏，左右约 17.6% 与 25% | 三个独立页面 → 同栏切换图库、单图和对比，长竖屏下置调整区 | 实机分屏、字体放大、手势导航遮挡 |
| 外观与设置 | 多主题、独立缩放、工具栏及面板定制 | 单一主题 → 桌面色系、选中下划线、可收起两栏 | 保存布局和拖动分隔条，重启后检查 |
| 导航 | 卷、目录树、前后退、收藏和相册 | 系统授权、离线和最近目录 → 增加导航预览及授权树内子目录筛选 | 嵌套目录、失效授权、超大目录和相册持久化 |
| 图库 | 网格、列表、自定信息、组合筛选与排序 | 网格、单类目与单色标 → 新增 11 种排序，含文件修改时间、大小、评级和格式 | 安卓的修改时间不能替代 EXIF 拍摄时间，需验证空值与同名稳定顺序 |
| 选片 | 批量标记、保护、星级和色标 | 星级、淘汰、九色标 → 底部常驻标记栏，目录会话可撤销及重做 | 补保护和批量标记，验证多选范围与批次撤销 |
| 比较 | 双图、四图、活动格、固定快照 | A/B → 固定基准与三张候选，联动或独立缩放，点选后可切回单图调整 | 仍缺快照和格内直接编辑，检验四张高像素 RAW 的内存峰值 |
| 调整前后 | 并排对照、倍率联动 | 临时看原图 → 新增调整前后同屏、共用视口 | 裁切旋转前后的同点匹配需另测 |
| 检焦 | 源像素 1:1、各格状态、倍率提示 | 适窗相对缩放和局部检焦 → 提供适窗、加减、双击、长按和 1:1 入口 | 1:1 仍只取全尺寸结果中最大 1280 × 1280 的局部，普通审片倍率相对适窗 |
| 直方图及信息 | RGB、通道、拍摄信息、AF 框、网格、GPS | 简单文件信息 → 预览 RGB 与单通道直方图、信息页 | 完整 EXIF、AFInfo2 几何变换及叠层，查验旋转与无数据照片 |
| 胶片和手势 | 胶片、键鼠、独立面板 | 手动开启胶片，调整时消失 → 默认显示，轻触换片、点画面全屏、48 dp 常用按钮 | 真机双指缩放、掌缘误触、触控笔及外接键盘 |
| 调整参数 | 完整 Edits、自由曲线、局部精修 | 14 → 30 个数值控件，增加中间调、亮度、去雾、色彩增强、动态范围、颗粒、畸变、暗角、黑白场、LCh 及主曲线三点 | 仍缺白平衡预设和 K 值、灰点、色相、肤色、负片、快锐、中锐、颗粒种子、色阶、分通道和自由曲线、机内观感、局部点与克隆 |
| 几何 | 比例框选、拉直、透视、旋转 | 旋转和四边滑杆，每边最多 47% | 桌面单边可达 95%，需同步处理对边和旋转后的坐标 |
| 参数操作 | 数值输入、搜索、分组旁路、选择性粘贴 | 单滑杆 → 平板分组、加减微调、数值归零、整份调整复制粘贴 | 增加选择性粘贴，验证裁切、星级、色标互不覆盖 |
| 保存 | 配方、具名版本、自动保存 | 本机 SQLite 显式保存 → 换片前可保存继续、放弃或留下，兼容旧照片及队列配方 | 仍缺自动保存及版本；进程被杀后未保存草稿不保证恢复 |
| 连拍 | 时间分组、固定跨页、整组调整和独立撤销 | 新增四图比较，尚无连拍工作台 | 先验证拍摄时间，再做分组、批量微调和冲突拦截 |
| 格式 | NEF、NRW、JPEG、TIFF、PNG；支持同名配对 | NEF、NRW、JPEG 各自独立，单张暂存限 512 MiB，JPEG 限 6400 万像素 | 补 TIFF、PNG 时逐项验证浏览、显影、导出及内存；配对应保持各自身份 |
| 文件管理 | 导入、拷贝、重命名、保存副本及层级 | 目录只读、校验后带走离线原片 | 保持原片只读默认，单独验证可写目标授权及中断恢复 |
| 跨端交接 | 照片旁 TOML、版本、元数据 | 单向 ZIP → 新参数随 v2 TOML 和清单导出，不带原片 | 缺桌面导入及冲突合并；先做未知字段保护和无损往返测试 |
| 尼康旁文件 | 已验证 Z30 NEF 的曝光、评级、色标同步和冲突备份 | 无旁文件读写 | 先做只读核对，写入前单独验证授权、备份和恢复 |
| XMP / IPTC | 字段、预设、旁文件及嵌入 | 不管理 XMP，JPEG 不复制定位等 EXIF | 验证预设、隐私开关和重导入 |
| 成片 | 可调 JPEG、TIFF 8/16 位、ICC、尺寸、命名及目录映射 | JPEG 质量 95，原尺寸或 2048 长边，系统相册或自选目录 | 先做尺寸、命名和质量，进一步验证色彩、位深及元数据 |
| 队列 | 分阶段显示，多类队列及续传 | 本机单队列，逐张暂停、重试、跳过、恢复和回读校验 | 断卡、空间不足、重启不重复写入，测量剩余时间 |
| 其他交付 | 幻灯片、音乐、PDF 样张、打印、系统播放器及外部应用 | 暂无相同入口 | 分别验证系统分享、PDF 分页、打印和媒体权限 |
| 平台 | 键鼠快捷键、多显示器；macOS 另有 Core Image 和 Metal | Compose 触控、Android 目录授权、离线副本、Rust CPU 显影 | 单列桌面专属技术，优先实测 ARM64、USB 存储、温升和续航 |

## 继续修缮的依赖顺序

1. **真机与大图库**。用 8 至 13 英寸平板、读卡器、混合横竖片和高像素文件验证换片、暂停、拔卡、重连、转屏和多指误触，记录内存峰值与响应时间。先修阻断选片和丢失调整的问题。
2. **浏览和连拍**。补拍摄信息及方向、配对、组合筛选、批量标记和分组。以调整与评级分别撤销、固定图跨页不变作为验收条件。
3. **高级调整及配方**。先把现有位置参数升级为可扩展的版本化协议，并测试旧库、队列快照和未知字段。再接入完整曲线、白平衡、几何和局部工具，用同源 RAW 与 JPEG 对比桌面结果。
4. **交接和输出**。按配方冲突保护、XMP、色彩管理、TIFF、可配置导出、样张与外部协作推进。涉及写回的能力要有明确目标、回读和恢复路径。

## 1.1.0 验收证据

- API 36 x86_64 模拟器，调试包实测横屏 1280 × 800、800 × 600 dp 和竖屏 720 × 1100 dp。核查四图激活、调整前后、跨片复制粘贴、未保存时换片提示与保存后继续。开发期间还验证了窄至 410 dp 的手机界面保留 0.62 EV 草稿。
- 从 1.0.2 调试包覆盖升级后读取 0.41 EV，微调到 0.42 EV。Z30 的 DSC_4301.NEF 可显影并进入原尺寸局部。未做真机性能测量。
- 01_Dawn.jpg 以 0.42 EV、中间调 0.24 导出原尺寸 JPEG，再把安卓导出的 TOML 放在同名原片旁，由桌面核心加载并重新渲染。两张解码图像的通道平均绝对误差为 0。单一样片结论不涵盖全部参数与机型。
- 在 apps/android 运行 gradlew.bat testDebugUnitTest，三项测试覆盖旧记录、旋转、参数范围与 TOML。跨端复核需指定 NEFKON_TABLET_SOURCE 为放好配方的原图路径、NEFKON_TABLET_JPEG 为安卓导出图，运行 cargo test -p nefkon-core --test android_delivery tablet_jpeg -- --ignored --nocapture。
- 发布脚本校验原签名、ARM64 与 x86_64、APK 及 ELF 对齐，发布版 lint 为 0 个错误、14 个警告。安装包放在 artifacts/android/local 下，未更新线上下载。

## 源码索引

- [安卓入口及图库](../../apps/android/app/src/main/java/io/github/quentincrane/nefkon/MainActivity.kt)、[工作区](../../apps/android/app/src/main/java/io/github/quentincrane/nefkon/TabletWorkspace.kt)、[直方图与调整栏](../../apps/android/app/src/main/java/io/github/quentincrane/nefkon/Inspector.kt)、[存储及预览](../../apps/android/app/src/main/java/io/github/quentincrane/nefkon/Library.kt)。
- [安卓配方](../../apps/android/app/src/main/java/io/github/quentincrane/nefkon/Studio.kt)、[跨端导出](../../apps/android/app/src/main/java/io/github/quentincrane/nefkon/Transfer.kt)、[原生桥接](../../crates/android-bridge/src/lib.rs)、[核心参数与校验](../../crates/core/src/catalog.rs)、[跨端测试](../../crates/core/tests/android_delivery.rs)。
- [桌面工作区](../../apps/desktop/src/main.rs)、[Studio 样式](../../apps/desktop/src/studio.rs)、[桌面调整](../EDITOR.md)、[工作区与快捷操作](../WORKSPACES.md)、[元数据](../XMP.md)、[旁文件](../EXPOSURE_SYNC.md)、[打印](../PRINTING.md)。


### 1.3.1 平台同步测试候选（本地）

- RAW 显影可选「独立显影」和「机内基准」（共享 Rust 估算，而非原厂 SDK），手机查看菜单和平板调整面板可切换，设置持久化，预览、双图/四图对照、原尺寸局部和新入队导出使用同一模式。旧入队任务默认独立显影。
- 预览身份使用完整源 SHA-256、显影模式、Bayer 参数；配方缓存使用完整规范 TOML 摘要与图库代次。重新扫描清除暂存；导出/离线复制重新校验原片内容，失败不覆盖已有输出。
- 桌面 v2 原厂字段的合法显式零保留，非法、未知或超 64KiB 的旁文件由共享 Rust 严格校验，不再交给宽松 Kotlin 解析器。Android 无原厂 SDK；原厂参数按可用独立近似显示，原厂混色/分级等仅保留，桌面 AI 参数保留但本机不执行。
- Windows 上锁定离线 Gradle debug 真实构建 arm64-v8a/x86_64 两套 JNI、18 个单元测试通过、lintDebug 通过；最新共享 Rust 配方回归通过。测试 APK 使用独立 `.debug` 包名，不使用生产签名密钥。
- 新候选独立 Android 模拟器 ADB 无法连通时不能把构建成功等同于实机 UI 或 JNI 运行；ARM64、OTG、触控性能和真实安卓显影导出仍需设备验收。


后续 1.3.1 同步候选又加入了同 URI、大小和修改时间但内容变化的独立 source-hash 版本：旧配方不覆盖，重新扫描识别为新照片，避免按旧文件名继承侧车。缓存同时包含源与配方完整摘要。实际第四轮和隔离全新构建均通过 18 个单元测试、lint 与双 ABI 构建；全新 APK 57,733,689 字节（增量产物 69,936,557 字节存在过期 ZIP 空隙），可通过 `NEFKON_ANDROID_BUILD_DIR` 使用独立新目录构建。局部模式只在设备可用后做系统验收：测试专用 Android 36 模拟器已启动但 ADB 传输无法连接，未声称真机 GUI/JNI 运行。

### r38 智能蒙版互操作

- Android 本地对象识别实现与桌面相同固定 DETR 模型，使用官方 ONNX Runtime Android CPU，按需加载，复用会话、协作取消、18秒空闲释放，未启用未经实机验证的NNAPI。
- 共享 `[edits.masks]` / `NefKon Masks/<原片>/<内容SHA>.nkmask`，模型生成后的资产绑定原片SHA；无模型仍可显影与导出。直接sidecar及ZIP导入/导出保留配方、命名版本和引用的资产；异源复制须在目标照片重新识别。
- 实际r37b桌面原片、配方和alpha的JVM/Rust跨语言往返通过，Android新生成资产可被Rust验证。实体Android与隔离AVD实际推理、SAF/ZIP界面完整交接仍待可用设备验收；不以交叉编译或JVM替代硬件测量。