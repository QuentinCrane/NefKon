# 构建、调试与测试指南

[返回首页](../README.md) · [macOS 构建和安装](macos/README.md) · [Windows 打包](windows/README.md) · [Android 构建](../apps/android/README.md) · [兼容性验收](PARITY.md) · [项目进度](STATUS.md)

本文档面向参与构建、调试与回归测试的开发者，说明本地开发环境、Cargo 工作区结构、`nefkon-lab` 命令行工具以及各模块的自动化验证入口。

---

## 1. 环境要求与快速构建

在 **Windows x64** 上准备以下环境：
- **Rust stable (MSVC)** 与 Cargo
- **Visual Studio C++ 构建工具**与 **Windows SDK**（如需指定自定义 `rc.exe` 位置，可设置环境变量 `RC`）
- **PowerShell 7.2+**（用于执行 `scripts/` 下的回归与打包脚本）

在仓库根目录编译并启动测试实例（使用临时设置目录，避免污染日常配置）：

```powershell
cargo build --workspace --release --locked
.\target\release\nefkon.exe --settings-dir "$env:TEMP\NefKonDemo" "D:\照片副本"
```

---

## 2. 工作区结构

| 目录 | Crate / 职责 |
| --- | --- |
| [apps/desktop](../apps/desktop) | `nefkon` 桌面应用：三套界面外观、目录浏览器、连拍工作台、多图比较、选中状态、预览代次调度与后台导出 |
| [apps/android](../apps/android) | Android 手机和平板界面、目录授权、离线副本与导出队列 |
| [crates/android-bridge](../crates/android-bridge) | `nefkon-android` 负责 JNI、文件描述符读取和显示像素传递 |
| [crates/core](../crates/core) | `nefkon-core` 与 `nefkon-lab`：RAW/RGB 解码、独立显影管线、目录配对、本地配方与版本、XMP/EXIF 元数据、导入、PDF 排版与图像编码 |
| [crates/desktop](../crates/desktop) | `nefkon-desktop`：Windows 和 macOS 系统接口，负责窗口、音频、打印等桌面功能 |
| [crates/apple](../crates/apple) | Apple 芯片专用的 Metal 和 NEON 加速 |
| [assets/icons](../assets/icons) | 桌面应用与各平台打包流程共用的图标 |
| [packaging/macos](../packaging/macos) | 应用元数据、安装配置和中英文引导 |
| [packaging/windows](../packaging/windows) | Windows ICO、NSIS 安装向导脚本与离线上手说明 |
| [scripts](../scripts/) | 根目录保留桌面打包和检查入口。实现按 `macos/`、`windows/`、`android/` 和 `common/` 分组 |

Windows 和 macOS 共用桌面工程，Android 使用 Kotlin 和 Compose。三端从同一份 `Cargo.lock` 构建 Rust 核心。Android 构建会从 Gradle 调用 NDK，运行 `pwsh -File scripts/android/package.ps1` 可生成签名 APK。

`artifacts/<平台>/` 存放首页提供的安装包。本地打包默认输出到对应平台的 `local/` 子目录，日常编译不会覆盖已发布文件。更新品牌资源见[媒体素材](PRESS.md)。

---

## 3. 基础静态检查与单元测试

仅依赖仓库源码即可运行的检查（无需私人样片）：

```powershell
cargo fmt --all -- --check
cargo test --workspace --locked --release
cargo clippy --workspace --all-targets --release --locked -- -D warnings
.\scripts\windows\check-parity.ps1
```

> 说明：GUI 回归脚本会启动真实 Windows 窗口并通过 UI Automation 操作，请**逐个顺序运行**，且始终指向隔离的照片副本。可用 `scripts/common/make-demo-images.py` 生成不含隐私的浏览演示图（不用于 RAW 显影或机型兼容验收）。

---

## 4. `nefkon-lab` 无界面诊断工具

`nefkon-lab.exe` 与桌面端共享核心显影、元数据与编码实现，适合脚本化排查与严格像素比对：

```powershell
$lab = '.\target\release\nefkon-lab.exe'
$icc = "$env:WINDIR\System32\spool\drivers\color\sRGB Color Space Profile.icm"

# 查询引擎与独立显影
& $lab engines
& $lab render-with auto .\input\DSC_4301.NEF 0 .\auto.tif $icc
& $lab render .\input\DSC_4301.NEF 1 .\plus-one.tif $icc
& $lab render-recipe .\input\example.jpg .\edited.tif $icc

# 探测元数据、配方、旁文件与内嵌 XMP
& $lab probe .\input\DSC_4301.NEF
& $lab metadata .\input\DSC_4301.NEF
& $lab recipe .\input\DSC_4301.NEF
& $lab sidecar .\input\NKSC_PARAM\DSC_4301.NEF.nksc
& $lab embedded-xmp 'D:\测试\成片.tif'

# 机内观感估算与曝光、选片、曲线交换副本
& $lab estimate-camera .\samples\DSC_4301.NEF
& $lab exchange-copy "D:\实验\DSC_4301.NEF" 0.5 "D:\实验\对照半档"
& $lab exchange-marks "D:\实验\DSC_4345.NEF" 5 9 "D:\实验\选片副本"
& $lab exchange-curves "D:\实验\DSC_4333.NEF" "D:\实验\曲线副本"

# 两个工坊输出除曲线外的设置须完全相同
& $lab verify-curves "D:\实验\直线.tif" "D:\实验\曲线.nksc" "D:\实验\曲线.tif"

# 同一画面和配方的 RGB16 TIFF，检查从 sRGB 到指定配置的转换及嵌入
& $lab verify-icc "D:\实验\sRGB.tif" "D:\实验\目标.icc" "D:\实验\转换后.tif"

# 16 位 RGB TIFF 严格像素比对与误差诊断
& $lab inspect .\reference.tif
& $lab diagnose .\reference.tif .\plus-one.tif
& $lab compare  .\reference.tif .\plus-one.tif
```

> **`compare` 严格规则**：仅接受 16 位 RGB TIFF；若缺少 ICC、ICC 字节不同、方向/压缩标记不同，或任意像素任意通道差值非零，均返回失败。`diagnose` 仅输出编码数值误差统计，不替代色差评价。

---

## 5. 按模块分类的桌面回归测试

所有涉及真实 RAW 的脚本均会创建独立临时目录与副本，校验原片前后 SHA-256 不变，不会修改源文件或仓库外目录。

### 核心显影、引擎与机内观感估算
```powershell
.\scripts\windows\check-z30.ps1
.\scripts\windows\check-engines.ps1
.\scripts\windows\check-camera-fit.ps1 -AllSamples
.\scripts\windows\check-camera-reference.ps1 -ReferenceRoot 'D:\测试\工坊参考'
.\scripts\windows\check-camera-matrix.ps1 -ReferenceRoot 'D:\测试\工坊矩阵'
.\scripts\windows\check-camera-matrix.ps1 -ReferenceRoot 'D:\测试\工坊矩阵' -OutputProfile 'D:\实验\目标.icc' -Formal
.\scripts\windows\check-export-profile.ps1 -OutputProfile 'D:\实验\目标.icc'
.\scripts\windows\check-camera-samples.ps1 -Source 'D:\测试\公开样片' -EstimateCamera
.\scripts\windows\check-camera-info.ps1 -Source 'D:\测试\公开样片'
```

信息面板回归按 SHA-256 识别[机型清单](CAMERAS.md)中除 6616 以外的 12 份可解码样片。将 11 份 NEF 与 1 份 NRW 放在同一目录。脚本在临时副本中切换照片，检查有效尺寸、画幅、拍摄优化校准和对焦区域，退出后复核原件与副本。

### 工作区、视图、菜单与界面缩放
```powershell
.\scripts\windows\check-views.ps1
.\scripts\windows\check-viewer-interactions.ps1
.\scripts\windows\check-reference-ui.ps1
.\scripts\windows\check-studio-ui.ps1
.\scripts\windows\check-ui-scale.ps1
.\scripts\windows\check-menus.ps1
.\scripts\windows\check-shooting-card.ps1
.\scripts\windows\check-labels.ps1
.\scripts\windows\check-multi-monitor.ps1 -ExePath .\target\release\nefkon.exe
```

### 编辑工具、相册与普通图像
```powershell
.\scripts\windows\check-gui-trial.ps1
.\scripts\windows\check-rgb.ps1
.\scripts\windows\check-editor-focus.ps1
.\scripts\windows\check-editor-local.ps1
.\scripts\windows\check-editor-advanced.ps1
.\scripts\windows\check-editor-geometry.ps1
.\scripts\windows\check-albums.ps1
.\scripts\windows\check-utilities.ps1
.\scripts\windows\check-local-location-video.ps1
```

### 连拍审片、幻灯片与打印样张
```powershell
# 连拍审片与整组撤销/重做
cargo test -p nefkon --locked --release cull::
.\scripts\windows\check-culling.ps1 -ExePath .\target\release\nefkon.exe

# 全屏幻灯片（需可用音频输出设备，勿与其他全屏脚本并行）
cargo test -p nefkon-desktop --locked --release silent_pcm_play_pause_close -- --ignored
.\scripts\windows\check-slides.ps1

# 选片样张 PDF 与系统打印对话框取消检查
.\scripts\windows\check-print.ps1 -CheckDialog
```

如需额外验证 Windows `Microsoft Print to PDF` 虚拟打印输出（不会触发任何实体打印机）：

```powershell
$device = Get-Printer -Name 'Microsoft Print to PDF'
if ($device.DriverName -ne 'Microsoft Print To PDF' -or $device.PortName -ne 'PORTPROMPT:') {
  throw '需要本地 Microsoft Print to PDF'
}
$env:NEFKON_TEST_PRINT_PDF = Join-Path $env:TEMP ("NefKon-" + [guid]::NewGuid().ToString('N') + ".pdf")
cargo test -p nefkon-desktop --locked --release virtual_output -- --ignored
```

### 批量导出队列、故障恢复与 XMP/IPTC
需要在 `samples/` 中准备 `DSC_4301`、`DSC_4333`、`DSC_4335`、`DSC_4345` 的 NEF 及 `DSC_4301.JPG`（脚本仅操作独立副本）：

```powershell
.\scripts\windows\check-preferences-export.ps1
.\scripts\windows\check-export-queue.ps1
.\scripts\windows\check-export-folders.ps1
.\scripts\windows\check-export-recovery.ps1 -RawBatch
.\scripts\windows\check-export-recovery.ps1
.\scripts\windows\check-batch-cancel.ps1
.\scripts\windows\check-xmp-presets.ps1
.\scripts\windows\check-xmp-delivery.ps1
.\scripts\windows\check-metadata-export.ps1
```

- 跨版本队列升级测试可向 `check-export-recovery.ps1` 同时传入 `-PreviousExePath` 与 `-ExePath`。
- 单元测试 `partial_writes_and_permission_failures_never_publish_truncated_photos` 覆盖 JPEG 与 8/16 位 TIFF（含 LZW 开关）共 15 种拒写/截断写入故障，验证不产生损坏成片或残留临时文件。

### Windows 批量调色

运行 `scripts/windows/check-batch-grade.ps1`。脚本在临时目录创建四张 NEF 的副本，验证记录样片、多选、跳过保护、整批撤销、仅套用曝光、重启和原片哈希。单元测试另核对撤销时保留后续选片和其他参数组的修改。

### 尼康旁文件核对、双向同步、拆分改名与移动
以下脚本依赖本机合法保存的 NX Studio 1.11.0 旁文件对照数据（均不随仓库分发）：

```powershell
# 旁文件差异核对
.\scripts\windows\check-sidecar-review.ps1 -SidecarDirectory 'D:\验收副本\NKSC_PARAM'

# 曲线导入和写回。可选的回传文件须符合 EXPOSURE_SYNC.md 中两点样本的约定
.\scripts\windows\check-curve-sync.ps1 -SidecarDirectory 'D:\验收副本\NKSC_PARAM' -ReturnedSidecar 'D:\工坊回传\NKSC_PARAM\DSC_4333.NEF.nksc'

# 曝光往返同步（DSC_4301.NEF + 工坊回传 +0.75 EV 旁文件）
.\scripts\windows\check-exposure-sync.ps1 -Source 'D:\验收副本' -ReturnedSidecar 'D:\工坊回传\NKSC_PARAM\DSC_4301.NEF.nksc'

# 9 款机身的曝光、选片和联合往返。样片编号、曝光值和目录结构见 EXPOSURE_SYNC.md
$env:NEFKON_EXPOSURE_CASES='D:\验收\多机型曝光'
cargo test --release --locked -p nefkon-core --lib round_trip_across_verified_cameras -- --ignored --test-threads=1
foreach ($scope in 'Exposure', 'Selection', 'Both', 'InitialSelection', 'InitialBoth', 'InitialGainOnly') {
    .\scripts\windows\check-camera-exposure.ps1 -Cases $env:NEFKON_EXPOSURE_CASES -Scope $scope
}

# 星级与九色标签同步（参照文件命名约定：DSC_4345 的 initial / label-0..9 / only5 / only8 及工坊回传 two.nksc；可选联合目录 DSC_4301 的 red / pink / one）
.\scripts\windows\check-selection-sync.ps1 -Source 'D:\测试\Z30' -ReferenceDirectory 'D:\测试\选片' -CombinedDirectory 'D:\测试\联合' -ReturnedSidecar 'D:\测试\回传\two.nksc'

# 已关联照片改名或移动后的自动接收。只对副本操作
cargo test --release --locked -p nefkon-core --lib and_resume_across -- --ignored
.\scripts\windows\check-camera-exposure.ps1 -Cases $env:NEFKON_EXPOSURE_CASES -Scope Both -Rename
.\scripts\windows\check-camera-exposure.ps1 -Cases $env:NEFKON_EXPOSURE_CASES -Scope Both -Move
.\scripts\windows\check-batch-move.ps1 -Cases $env:NEFKON_EXPOSURE_CASES

# 当系统本地临时目录与测试工作目录位于不同 NTFS 分区时
$env:NEFKON_OTHER_VOLUME=Join-Path $env:LOCALAPPDATA 'Temp'
cargo test --release --locked -p nefkon-core --lib cross_volume -- --include-ignored
.\scripts\windows\check-batch-move.ps1 -Cases $env:NEFKON_EXPOSURE_CASES -DestinationRoot $env:NEFKON_OTHER_VOLUME

# 拆分配对后仅重命名 NEF 及其旁文件
.\scripts\windows\check-pair-rename.ps1 -Source 'D:\测试\Z30'
```

### 性能基准测试

Windows x64 的缓存显影、曝光滑杆延迟和 sRGB 编码一致性测试见[显影耗时与复测命令](windows/RENDER_BENCH.md)。

```powershell
.\scripts\windows\check-large-gallery.ps1
.\scripts\windows\benchmark-viewer.ps1 -Candidate .\target\release\nefkon.exe -Iterations 30 -FullJpeg
```
