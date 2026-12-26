# NefKon 安卓平板版技术栈决策

[实施计划](ANDROID_TABLET.md) · [触摸与性能验收](ANDROID_TOUCH_PERFORMANCE.md)

**首版采用原生 Kotlin / Jetpack Compose，Rust 继续负责照片处理，通过 JNI 连接。** 本文保留整体选型。[Android 1.0.1 构建和使用说明](../../apps/android/README.md)列出已落地的子集。

## 1. 工具链与版本

| 位置 | 选定版本 | 约定 |
| --- | --- | --- |
| 系统 | 最低 Android 11（API 30），目标 API 37，编译 SDK 37.1 | 最低版本是首版产品取舍。先覆盖 64 位平板，暂不设 RAM 或处理器型号门槛 |
| Gradle Kotlin DSL | JDK 17、Gradle Wrapper 9.5.1、Android Gradle Plugin 9.3.1、Build Tools 36.0.0 | 单独的 `apps/android/` 工程，用 `gradle/libs.versions.toml` 统一声明版本 |
| Kotlin | Kotlin 2.4.21、Compose Compiler 插件 2.4.21、KSP2 插件 2.3.13 | 启用 AGP 内置 Kotlin，通过 Compose 插件对齐 Kotlin 版本。KSP 仅用于 Room |
| UI | Compose BOM 2026.11.01、Activity Compose 1.13.0、Lifecycle 2.11.1 | 本机 BOM 映射为 UI / Foundation 1.13.0、Material 3 1.5.0。由 BOM 管理这三项 |
| 并发与数据 | Kotlin Coroutines 1.11.0、Room 2.8.5、Preferences DataStore 1.3.0 | Room 编译器与运行库同版，保存数据库迁移测试及结构快照 |
| 原生编译 | Rust 1.100.1、Edition 2024、NDK 28.2.13676358、JNI 接口库 `jni` 0.22.5 | 沿用仓库 Cargo 工作区与锁文件，安卓桥接库独立编译为 `libnefkon_android.so` |
| 测试 | Compose UI Test 随 BOM、AndroidX Macrobenchmark 1.5.0、Perfetto | 功能测试与性能测试分开，性能用接近发布配置的可分析构建 |

**版本选择依据**。本机缓存的 Compose UI 与 Foundation 1.13.0 的 AAR 元数据要求编译 SDK 37.1。[Android 工具兼容表](https://developer.android.com/build/releases/about-agp)列出 37.1 对应的最低 AGP 为 9.3.1。[AGP 9.3 的要求](https://developer.android.com/build/releases/agp-9-3-0-release-notes)与 [Kotlin 2.4.21 的完整支持范围](https://kotlinlang.org/docs/gradle-configure-project.html)均覆盖选定组合。Gradle 9.5.1 已在本机缓存。具体接入遵循 [内置 Kotlin 版本选择](https://developer.android.com/build/migrate-to-built-in-kotlin)、[Compose BOM](https://developer.android.com/develop/ui/compose/bom)和 [KSP 发布记录](https://github.com/google/ksp/releases/tag/2.3.13)。首次构建仍需解析缺少的插件和依赖。

## 2. 每一层负责什么

| 首版模块 | 技术选择 | 职责 |
| --- | --- | --- |
| `apps/android/:app` 界面 | 单 Activity、Compose Material 3、LazyVerticalGrid、LazyRow | 图库、单图、双图、调色面板共享一次拍摄会话。模式切换保留选片和缩放状态 |
| 触摸与画布 | Compose Foundation 的 pointerInput、Canvas、graphicsLayer | 自定义手势判定、双图联动、图层变换、裁切框和对焦标记。首版使用安卓硬件加速绘制 |
| 会话状态 | ViewModel、StateFlow、单向数据流、构造函数注入 | 保存当前照片、筛选、基准、调整版本和任务状态。逐帧手势数据留在画布内，手势结束才提交最终视口 |
| 存储与任务 | Storage Access Framework、ContentResolver、协程、Room | 外接介质只读、渐进索引、缓存、离线复制与导出。按照片记录进度，退出后重新打开续做 |
| `crates/android-bridge/` | Rust cdylib、JNI、Android NDK Bitmap API | 处理描述符、显影会话句柄和像素缓冲区。隔离平台相关及必须使用 unsafe 的代码 |
| `crates/core/` | 现有 Rust 核心、rawler 0.8.0、image 0.25.10、tiff 0.11.3、Rayon 1.12.0 | 预览定位、传感器解码、CPU 显影、参数验证和 sRGB JPEG 编码。保留核心禁止 unsafe 的约束 |
| 跨端项目文件 | Rust 统一读写，Serde + TOML 0.8.23，SHA-256 核对原片 | 版本化增量，首版扩展名 `.nefkon`。Windows 与安卓共用解析和校验，桌面独立配方仍按现有规则保存 |
| `apps/android/:benchmark` | Macrobenchmark、UI Automator、Perfetto | 重放切图、双图捏合、调色和导出操作，定位读取、显影、纹理上传和掉帧耗时 |

首版安卓工程只有应用和基准测试两个模块。应用内部按图库、画布、编辑、数据、原生接口分包。Windows 继续使用现有桌面界面。安卓不引入 Flutter、桌面 egui、第二套 RAW 引擎或独立 C++ 项目。

## 3. 触摸、显影和文件读取各走哪条路径

### 移动手指时

每个画布持有自己的视口和已显示图层。双指中心、缩放和偏移在本地计算，两个画布共享联动坐标。把频繁变化的属性放进 [graphicsLayer](https://developer.android.com/develop/ui/compose/graphics/draw/modifiers) 的变换逻辑，标记和裁切框独立绘制。每次手指移动都可以立刻更新已显示的图层，无需等待 JNI、重读文件或重做显影。

当可见区域或目标画质变化时，后台只保留最新请求。若稳定复现超时帧，先用跟踪确认瓶颈。只有绘制或上传成为主要耗时，才原型验证分块纹理或专用渲染表面。首版不写 Vulkan 显影管线。

### 画面需要新像素时

1. **输入**。Kotlin 负责 [SAF 授权](https://developer.android.com/training/data-storage/shared/documents-files)与[只读描述符](https://developer.android.com/reference/android/content/ContentResolver)。每个读取任务独立打开，JNI 同步调用期间借用描述符，返回后由 Kotlin 关闭，Rust 不留存。顺序流和可随机定位的文件分别按实施计划处理。
2. **准备**。Kotlin 在后台工作线程调用少量粗粒度 JNI 接口，分别用于索引、获取预览、准备 RAW、渲染、导出及释放。完整 RAW 先按需暂存单张再复用现有路径入口。Rust 用带代次的句柄表保存线性图，跨语言只传 ID 和参数。取消、断连和失效结果不提交到画布。
3. **输出**。Kotlin 分配尚未显示的可写 ARGB_8888 Bitmap。桥接层通过 [NDK Bitmap API](https://developer.android.com/ndk/reference/group/bitmap) 核对格式、尺寸与行跨度，锁定后写入 sRGB 显示像素，再解锁发布。测试红蓝通道、透明度、横竖方向和行尾填充。禁止改写仍在显示的图像。全尺寸浮点 RGB 和 RGB16 留在 Rust。
4. **并发**。主线程只处理输入与显示。目录和外接读取由 IO 协程调度，重型 RAW 队列首版只运行一张，Rayon 负责这一张内部的并行计算。快速预览独立排队，交互优先。取消协程后仍按任务代次检查原生返回值，耗时阶段间检查取消信号。

### 哪些数据能清除

[Room](https://developer.android.com/jetpack/androidx/releases/room) 存项目、来源、照片索引、评分、配方变化、离线副本清单和逐张任务进度。[DataStore](https://developer.android.com/jetpack/androidx/releases/datastore) 只存惯用手、手势偏好和缓存上限。内存缓存按字节计量，磁盘缓存只存可再生数据。用户选择带走的原片独立保存，不参与缓存淘汰。首版按前台会话加持久队列实现，不承诺后台无人值守导出。

## 4. 开工时的首批检查

- **构建**。使用既有 Android SDK、Gradle 缓存和 JDK。新增 [Rust 安卓目标](https://doc.rust-lang.org/rustc/platform-support/android.html) 后，由 Gradle 任务调用 Cargo 和 NDK Clang，按构建变体和 ABI 输出到构建目录。只编译桥接库及其依赖。核对 APK 中的原生库及 [16 KB 页对齐](https://developer.android.com/guide/practices/page-sizes)。
- **设备**。发布目标为 `arm64-v8a`，调试额外构建 `x86_64`，复用本机 API 36 的 `medium_phone` 顺序跑基础回归。真实 ARM64 平板负责读卡器、硬盘、双手握持、高刷新率和温升验收。最低系统版本还要单独覆盖。
- **正确性**。同一横图和竖图分别在 Windows 与安卓核对方向、尺寸、选片记录、基础调整和编码前像素差异。用坏文件、权限失效、拔盘和取消任务检查句柄及临时文件释放。
- **性能**。用 [Macrobenchmark](https://developer.android.com/jetpack/androidx/releases/benchmark) 与 [Perfetto](https://developer.android.com/topic/performance/tracing) 跑[触摸与性能验收表](ANDROID_TOUCH_PERFORMANCE.md)。记录应用内存、原生内存和图形资源，分别报告首次准备与缓存命中结果。

1.0.0 已编译 ARM64 和 x86_64 并通过模拟器加载。桥接使用 JNI 原生 ABI 和 NDK Bitmap API，持久层使用系统 SQLite，尚未引入 jni crate、Room、KSP 或基准测试模块。ARM64 真机、读卡器与持续性能仍待验证。
