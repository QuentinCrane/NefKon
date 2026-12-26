# NefKon Android 1.0.2

独立安装包适用于 Android 11 及以上的 64 位 ARM 手机、平板和 x86_64 设备。包名为 `io.github.quentincrane.nefkon`，版本代码为 4，沿用原签名证书。覆盖安装会迁移同一目录下可识别的旧评分。无需电脑、网络或账号。

[移动端路线图](../../docs/android/ANDROID_TABLET.md) · [技术选型](../../docs/android/ANDROID_STACK.md) · [手势与性能验收](../../docs/android/ANDROID_TOUCH_PERFORMANCE.md) · [仓库导航](../../docs/README.md)

![手机双击检焦与平板调节曝光](../../docs/media/android.png)

## 手机横竖屏

竖屏时在照片下方调整参数，按住 A/B 对比区查看基准图。横屏可用宽度达到 560 dp 且高度较小时，图库将目录入口移到左侧，审片可并排对比，修图面板移到右侧。工具较多时可横滑工具行，右侧面板可上下滚动。

在同一次会话内转屏可保留多选、对比基准与未保存参数。退出前仍需点「保存」。

## 从相机卡到成片

1. 连接 SD 读卡器或移动硬盘。先在系统文件应用确认可见，再在 NefKon 中选择 DCIM 下的拍摄目录。应用只读扫描子目录内的 NEF、NRW 和 JPEG，不写回原片或尼康旁文件。RAW 和 JPEG 保持独立。具体解码能力取决于相机与文件格式，目前样片覆盖 Nikon Z 30。
2. 双指缩放网格，点照片查看，长按缩略图多选。可按星级、淘汰、调整、格式、色标或文件名筛选。批量操作默认处理当前筛选结果，已有多选时只处理选中项。操作前复核弹窗张数。
3. 单图左右滑动换片，双击缩放，放大时单指平移。长按画面临时放大。对比时 A 固定，B 换片。横屏宽窗口并排显示，窄屏按住查看 A。可关闭联动、替换基准或从胶片条跳转。点当前星级清零。淘汰只做标记，撤销限当前目录会话。
4. 点「调整」读取传感器数据或 JPEG，选择曝光、白平衡、明暗、色彩、细节、旋转和四边裁切。滑块调整采用预览，点「1:1」并选位置从完整显影结果取原尺寸局部。保存写入本机数据库。普通审片按标注显示内嵌预览或调整预览，内嵌图不代表最终显影效果。
5. 准备拔卡时，选好照片并点「带走离线原片」。等待校验完成再断开，之后从「离线原片」继续工作。副本保存在应用私有目录，卸载或清除数据会丢失副本和本机记录。请另行备份原片。
6. 原尺寸或长边不超过 2048 像素的 JPEG 会保存至系统相册的 `Pictures/NefKon`。也可选择其他可写目录输出原尺寸 JPEG。输出使用已保存的调整，画质 95，不复制定位等 EXIF。大批量任务请保持应用在前台。暂停会等当前一张处理完。中断后重启点「继续」。目标无法回读时请检查文件，重试只核验已有外接目标，确认后可跳过该项。
7. 「导出桌面配方包」生成 ZIP，包含 v2 TOML 配方和原片 SHA-256 清单，不含原片。请解压到新的空目录，按清单放入对应原片副本再用桌面版打开。它提供完整配方快照，不执行已有桌面修改的冲突合并。

## 工程与发布

- [app](app) 包含 Kotlin、Compose、SQLite 索引及持久任务队列。[JNI](../../crates/android-bridge) 和 [Rust 核心](../../crates/core) 负责预览、显影和编码。CPU 串行处理重任务，缩略图最多并行两张。单张暂存文件上限 512 MiB，JPEG 显影限制 6400 万像素。高像素 RAW 需要足够的内存和暂存空间。
- Windows 构建需要 JDK 17、PowerShell 7、Android SDK 37.1、Build Tools 36.0.0、NDK 28.2.13676358 和 Rust 1.100.1。使用已配置的 ANDROID_HOME 和 GRADLE_USER_HOME。
- 签名从用户目录的 `.nefkon/signing/release.properties` 或环境变量 `NEFKON_SIGNING_PROPERTIES` 指定的外部文件读取。需要 storeFile、storePassword、keyAlias 和 keyPassword，路径用绝对路径及正斜线。密钥和密码应单独备份，禁止入库。

在仓库根目录执行以下命令。

```powershell
Set-Location apps/android
rustup target add aarch64-linux-android x86_64-linux-android
.\gradlew.bat assembleDebug
pwsh -File ../../scripts/android/package.ps1
```

发布脚本运行 lint、核对证书、检查 APK 与 ELF 页对齐，将单一 APK 及 SHA-256 文件放入 `artifacts/android/local/`。调试版使用独立的 `.debug` 包名。[第三方依赖说明](../../docs/OPEN_SOURCE.md)列出显影组件和构建工具。

## 验证范围

API 36 的 x86_64 模拟器覆盖竖屏与横屏大窗口、目录授权、旧版升级、单图与双图、评级撤销、RAW 局部、编辑、离线副本、系统相册与自选目录导出、进程重启恢复及桌面配方交接。Windows 的 `crates/core/tests/android_delivery.rs` 可使用本机样片和模拟器导出结果复核。测试数据不打进 APK。

尚未在 ARM64 平板、实际读卡器和移动硬盘上测量兼容性、温升、持续性能或真实双指手感。[移动端路线图](../../docs/android/ANDROID_TABLET.md)与[手势性能目标](../../docs/android/ANDROID_TOUCH_PERFORMANCE.md)保留后续验收范围。
