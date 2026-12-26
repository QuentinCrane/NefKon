# NefKon 目录与文档

| 平台 | 使用与构建 | 源码和资源 |
| --- | --- | --- |
| Android | [安装与导出](../apps/android/README.md) · [技术栈](android/ANDROID_STACK.md) · [手势与性能](android/ANDROID_TOUCH_PERFORMANCE.md) · [路线图](android/ANDROID_TABLET.md) | [应用](../apps/android/app/src/main) · [Rust JNI](../crates/android-bridge) |
| Windows | [打包](../windows/README.md) · [开发环境](WINDOWS.md) · [使用指南](GUIDE.md) | [桌面应用](../crates/app) · [系统集成](../crates/desktop) · [安装资源](../windows/packaging) |
| macOS | [移植计划](../macos/README.md) | 预留目录，暂无安装包 |

## 图像处理与桌面功能

- [共享 Rust 核心](../crates/core) · [相机样片](CAMERAS.md) · [相机适配](CAMERA_FIT.md) · [显影引擎](ENGINE_PROVIDER.md) · [预览](PREVIEW.md)
- [工作区](WORKSPACES.md) · [界面设计](STUDIO_DESIGN.md) · [编辑器](EDITOR.md) · [编辑组件](EDITOR_COMPONENTS.md) · [曝光同步](EXPOSURE_SYNC.md)
- [独立工作流](INDEPENDENT_WORKFLOWS.md) · [XMP](XMP.md) · [打印](PRINTING.md) · [宣传资料](PRESS.md)
- [开发说明](DEVELOPMENT.md) · [进度](STATUS.md) · [规划](PLAN.md) · [功能对照](PARITY.md) · [对照表](PARITY_MATRIX.csv) · [开源依赖](OPEN_SOURCE.md)

## 构建与本地文件

[脚本目录](../scripts)包含桌面打包、回归测试和依赖清单工具。Android 从 [package.ps1](../scripts/android/package.ps1) 构建。

| 本地路径 | 内容 |
| --- | --- |
| `artifacts/android/` | 正式 APK 和同名 SHA-256 校验文件，历史包放在 `archive/` |
| `artifacts/` | 各平台交付物、运行日志与测试截图 |
| `samples/`、`research/` | 私有样片与研究材料 |
| `target/`、`apps/android/app/build/` | Rust 与 Android 构建产物 |

以上本地目录由 Git 忽略。签名文件保存在仓库外，配置方式见 [Android 构建说明](../apps/android/README.md)。
