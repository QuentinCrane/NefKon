# NefKon Android 技术栈

[手机与平板使用指南](../../apps/android/README.md) · [后续路线图](ANDROID_TABLET.md) · [手势和性能验收](ANDROID_TOUCH_PERFORMANCE.md)

## 1.0.2 构建基线

| 模块 | 实际配置 |
| --- | --- |
| [Android 工程](../../apps/android/app/build.gradle.kts) | 单个 `:app` 模块。Android 11 起，最低 API 30、目标 API 37、编译 SDK 37.1 |
| 构建 | JDK 17、Gradle 9.5.1、AGP 9.3.1、Build Tools 36.0.0、NDK 28.2.13676358 |
| 界面 | 内置 Kotlin、Compose Compiler 插件 2.4.21、Compose BOM 2026.11.01、Activity Compose 1.13.0、Lifecycle 2.11.1 |
| [数据与任务](../../apps/android/app/src/main/java/io/github/quentincrane/nefkon) | ViewModel、StateFlow、Kotlin 协程、系统 SQLite、Storage Access Framework |
| [JNI](../../crates/android-bridge) | Rust 2024、NDK Bitmap API、`libnefkon_android.so`，一个 APK 同时提供 arm64-v8a 与 x86_64 |
| [Rust 显影](../../crates/core) | 共用桌面端的解码、调整配方、显影与 JPEG 输出，依赖版本由 [Cargo.lock](../../Cargo.lock) 锁定 |

## 界面和触摸

图库、审片、调整分别由 `MainActivity.kt`、`Review.kt` 和 `Editor.kt` 组织。布局依据可用窗口尺寸切换，竖屏时在画面下方调整参数，横屏宽度足够时使用侧栏。

缩放和平移由 Compose 画布更新视口。选择联动时，两个画布共用缩放中心和偏移量。画面适屏时左右滑动翻片，放大后滑动平移。按住临时检焦，松手恢复。手势冲突和性能目标见[验收清单](ANDROID_TOUCH_PERFORMANCE.md)。

## 从存储卡读取到导出

1. `Library.kt` 保存系统选择器授予的目录读取权限，递归扫描，分批更新索引。通过文件描述符读取缩略图和内嵌预览。
2. `Studio.kt` 将需要显影的原片暂存到应用目录，计算 SHA-256，用互斥锁串行执行重型任务。预览复用准备结果，检焦和原尺寸导出使用完整显影。
3. JNI 校验 Bitmap 尺寸、格式和行跨度，把显示像素写入 Kotlin 提供的缓冲区。原生图像计算留在 Rust。
4. `Archive.kt` 通过 SQLiteOpenHelper 保存来源、索引、评分、配方和任务进度。用户选择的离线原片与可重建缓存分开存放。
5. JPEG 先写入私有临时文件，再发布到系统相册或授权的目标目录。发布前后核对内容。批量任务在前台处理，中断后可继续。
6. `Transfer.kt` 将独立配方、相对路径和原片校验信息打包成 ZIP。在 Windows 或 macOS 放入对应原片后打开目录。原片单独传输。

## 回归验证

[打包脚本](../../scripts/android/package.ps1)核对应用图标、签名证书、ABI、ZIP 与 ELF 对齐以及依赖清单。模拟器覆盖手机横竖屏和大屏布局。真机验收包括 ARM64 运行、外接存储、连续手势、高刷新率与温升。后续性能采集计划使用 Macrobenchmark 和 Perfetto。
