# NefKon 文档导航

[中文首页与下载](../README.md) · [English](../README.en.md) · [机型与格式](CAMERAS.md) · [媒体素材](PRESS.md)

## 安装与上手

| 平台 | 开始使用 | 构建入口 |
| --- | --- | --- |
| Windows x64 | [安装与升级](windows/README.md) · [桌面上手指南](GUIDE.md) | [安装包](../scripts/package-windows.ps1) · [便携包](../scripts/package-portable.ps1) |
| macOS · Apple 芯片 | [安装与快捷键](macos/README.md) · [性能实测](macos/README.md#性能与验证) | [应用与安装包](../scripts/package-macos.sh) · [复测](macos/README.md#复测) |
| Android 手机与平板 | [触控操作、离线选片和桌面配方包](../apps/android/README.md) | [Gradle 工程](../apps/android) · [APK 打包](../scripts/android/package.ps1) |

## 从原片到交付

- **选片**　[连拍审片工作台](GUIDE.md#连拍审片工作台) · [整组撤销与重做](GUIDE.md#整组撤销与重做) · [工作区与多显示器](WORKSPACES.md)
- **显影**　[编辑与对焦显示](EDITOR.md) · [从内嵌预览估算机内观感](CAMERA_FIT.md) · [macOS 高效率压缩 NEF](macos/README.md#高效率压缩-nef)
- **整理**　[Z 30 旁文件与 NX Studio 双向同步](EXPOSURE_SYNC.md) · [XMP / IPTC 预设与元数据](XMP.md) · [备份与迁移](GUIDE.md#数据文件备份与适用边界)
- **交付**　[按文件夹批量导出](GUIDE.md#按文件夹批量交付) · [PDF 选片样张](PRINTING.md) · [全屏幻灯片](GUIDE.md#全屏播放选片)

## 开发与设计

- [构建、调试与测试](DEVELOPMENT.md) · [显影引擎与扩展接口](ENGINE_PROVIDER.md) · [依赖与技术参考](OPEN_SOURCE.md)
- [Studio 工作区设计](STUDIO_DESIGN.md) · [编辑控件与交互](EDITOR_COMPONENTS.md) · [共享图标](../assets/icons/nefkon.svg)
- [Android 技术选型](android/ANDROID_STACK.md) · [移动端路线图](android/ANDROID_TABLET.md) · [触摸与性能验收](android/ANDROID_TOUCH_PERFORMANCE.md)

## 版本与验证

- [桌面版 0.1.0-preview.17](PREVIEW.md) · [进度与验收](STATUS.md) · [路线图](PLAN.md)
- [独立工作流验证](INDEPENDENT_WORKFLOWS.md) · [NX Studio 兼容性验收](PARITY.md) · [兼容性矩阵](PARITY_MATRIX.csv)
