# NefKon · Android Alpha 1

包名为 `io.github.quentincrane.nefkon`，调试版追加 `.debug`。支持 Android 11 及以上，构建包含 arm64-v8a 和 x86_64。界面位于 [app](app)，JNI 在 [crates/android-bridge](../crates/android-bridge)，NEF 读取复用 [nefkon-core](../crates/core)。

## 试用

通过系统文件选择器授权照片子目录，建议选择 DCIM。递归扫描 NEF、JPG 和 JPEG。可浏览系统已挂载且允许选择的外接存储。NEF 需要可寻址文件和支持的内嵌预览。网格按需读取 IFD0，点开使用较小的 JPEG，放大时读取较大的 JPEG，显示长边上限 3072 像素。双击切换适屏和两倍显示，双指缩放，放大后单指移动，适屏时左右滑动翻片。再点一次当前星级可清除。

目录授权和星级仅在本机保留。当前选择按 URI、大小和修改时间区分，尚不适用于跨卡身份确认或桌面同步。没有传感器显影、导出或写回原片。此版本的 Android 端暂用本地偏好保存星级，尚未引入项目数据库。预览能力与后续计划见 [平板路线图](../docs/ANDROID_TABLET.md)。

## Windows 构建

需要 JDK 17、PowerShell 7、Android SDK 37.1、Build Tools 36.0.0、NDK 28.2.13676358 和 Rust 1.100.1。使用系统的 ANDROID_HOME 和 GRADLE_USER_HOME。在本目录执行以下命令。

```powershell
rustup target add aarch64-linux-android x86_64-linux-android
.\gradlew.bat assembleDebug assembleRelease
```

Gradle 自动运行 [build-native.ps1](build-native.ps1)，两种构建都用优化过的 Rust 代码。输出位于 `app/build/outputs/apk/`。发布签名从用户目录的 `.nefkon/signing/release.properties` 或环境变量 `NEFKON_SIGNING_PROPERTIES` 指定的外部文件读取。需要 storeFile、storePassword、keyAlias 和 keyPassword 四项，证书路径使用绝对路径和正斜线。缺少配置时 release 仅为未签名包。请将密钥和密码离线备份，禁止放入仓库。

从仓库根目录执行 `cargo test --locked -p nefkon-core --test card`。仅在本机具有十张指定 Z 30 样片时追加 `-- --include-ignored`。样片不随 APK 分发。
