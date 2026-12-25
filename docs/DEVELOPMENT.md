# 构建与复测

[首页](../README.md) · [打包](WINDOWS.md) · [严格验收](PARITY.md)

在 Windows x64 安装 Rust stable MSVC、Visual Studio C++ 构建工具和 Windows SDK。脚本用 PowerShell 7.2 或更高版本。自定义 SDK 位置可用环境变量 RC 指定 rc.exe。运行命令时位于仓库根目录。

```powershell
cargo build --workspace --release --locked
.\target\release\nefkon.exe --settings-dir "$env:TEMP\NefKonDemo" "D:\照片副本"
```

| 目录 | 责任 |
| --- | --- |
| [app](../crates/app/src) | 窗口、浏览器、审片、选中状态、预览代次和后台导出 |
| [core](../crates/core/src) | 解码、显影、目录配对、配方、元数据、导入与编码 |
| [desktop](../crates/desktop/src) | Windows 显示器工作区信息 |
| [packaging](../packaging/windows) | 应用资源、安装向导和离线上手说明 |

只需要本地代码的检查包括 fmt、test、clippy 和 check-parity。涉及照片的验收依赖未公开样片或本地环境，请先检查脚本参数并使用副本。GUI 脚本会启动真实窗口，逐个运行。部分脚本需要显式传入可执行文件路径。可用 `scripts/make-demo-images.py` 制作浏览演示图，不能用于 RAW 或机型验收。

[曝光往返测试](EXPOSURE_SYNC.md)需要 Z30 的 DSC_4301.NEF 及原厂 +1 EV 旁文件。回传参数使用同一记录在工坊保存 +0.75 EV 后生成的旁文件。脚本只在新建副本上写入。

[选片回归](../scripts/check-selection-sync.ps1)使用本机隔离副本和工坊保存的参照记录，均不随仓库分发。PowerShell 示例中各路径请指向自己的测试数据。

```powershell
.\scripts\check-selection-sync.ps1 -Source D:\测试\Z30 -ReferenceDirectory D:\测试\选片 -CombinedDirectory D:\测试\联合 -ReturnedSidecar D:\测试\回传\two.nksc
```

- 选片目录对应 DSC_4345.NEF。initial.nksc 为三星红色，label-N.nksc 的 N 取 0 至 9，标签号为 N，星级为 N 与 5 中的较小值。only5.nksc 仅五星，only8.nksc 仅 8 号标签。回传文件为工坊将五星 9 号标签改为两星的保存结果。
- 可选联合目录对应 DSC_4301.NEF。red.nksc、pink.nksc 和 one.nksc 均为 +1 EV，分别为三星红色、五星粉红和一星粉红。省略可选目录或回传文件时会跳过对应测试。脚本不会调用工坊。
- 命令行工具的 `nefkon-lab exchange-marks <NEF> <星级> <标签号> <新目录>` 用于制作测试副本。只支持符合条件的现有记录。

拆分改名回归用 PowerShell 运行 `.\scripts\check-pair-rename.ps1 -Source D:\测试\Z30`。需要 DSC_4345 的 NEF、JPG 以及 NKSC_PARAM 中两份同名记录。脚本在临时目录复制四份文件，核对改名、编辑和重启前后的哈希。

## 批量队列回归

在本机 samples 目录下准备 DSC_4301、DSC_4333、DSC_4335 和 DSC_4345 的 NEF。以下脚本只操作各自的临时副本。前两次会在首张成片登记后结束自己创建的测试进程，随后重启并手动恢复。普通队列还会在恢复前修改第四张的独立配方，用来验证原排队设置生效。

```powershell
.\scripts\check-export-recovery.ps1 -RawBatch
.\scripts\check-export-recovery.ps1
.\scripts\check-batch-cancel.ps1
.\scripts\check-export-queue.ps1
.\scripts\check-export-folders.ps1
.\scripts\check-gui-trial.ps1
```

递归回归需要 DSC_4301.JPG，在中文多级目录中混入上一批成片、临时离线的原片和挡住子目录的同名文件。另测与原片同目录导出时避开遗留配方。跨版本测试给 `check-export-recovery.ps1` 传入 `-PreviousExePath` 指向上个预览版的可执行文件，传入 `-ExePath` 指向待测版。

编码故障单测 `partial_writes_and_permission_failures_never_publish_truncated_photos` 通过受限写入器模拟拒绝写入、写入 47 和 511 字节后空间不足。覆盖 JPEG 和两种位深的 TIFF，TIFF 均测 LZW 开关。核对没有成片或临时残留并可原路径重试。未实际填满磁盘，未模拟设备拔出或最终同步时的故障。

## 连拍与打印回归

```powershell
cargo test -p nefkon --locked --release cull::
.\scripts\check-culling.ps1 -ExePath .\target\release\nefkon.exe
.\scripts\check-print.ps1 -CheckDialog
```

连拍回归先在四份照片副本上写入不同曝光，再同时调亮 0.25 EV。保留第一张并标记第二张待删除，在整组撤销和重做后逐张核对磁盘配方。第二组用六份相同时间的照片副本检查跨页比较。桌面脚本按测试进程与主窗口标题定位工作区，排除输入法浮窗。

打印回归生成两页 A4 和一页 A5 文件。加 `-CheckDialog` 时仅打开本次测试进程的打印窗口并请求关闭，核对应用收到取消结果。另有一项独立的虚拟打印测试，需要先确认 Microsoft Print to PDF 驱动和本地输出位置。常规测试不会向任何打印设备提交任务。

```powershell
$device = Get-Printer -Name 'Microsoft Print to PDF'
if ($device.DriverName -ne 'Microsoft Print To PDF' -or $device.PortName -ne 'PORTPROMPT:') { throw '需要本地 Microsoft Print to PDF' }
$env:NEFKON_TEST_PRINT_PDF = Join-Path $env:TEMP ("NefKon-" + [guid]::NewGuid().ToString('N') + ".pdf")
cargo test -p nefkon-desktop --locked --release virtual_output -- --ignored
```

## 幻灯片回归

在 Windows 桌面单独运行下列检查。音频测试需要可用的输出设备，使用静音 PCM 文件。另可用 `-SilentTrack` 传入测试用静音 MP3。不要与其他全屏脚本同时运行。

```powershell
cargo test -p nefkon-desktop --locked --release silent_pcm_play_pause_close -- --ignored
.\scripts\check-slides.ps1
```

脚本用蓝、红两张 JPEG 夹一张 Z30 NEF 副本，先按文件类型多选，再切换到当前筛选。用 PrintWindow 读取测试窗口的中点与两侧，核对淡入淡出时红蓝通道之和、推移和擦除方向、循环后的首帧。退出时核对两张照片及 100% 倍率。键盘和点击只投递给本次试验窗口。音乐测试核对 Windows 播放状态及句柄释放，不评估扬声器音质。

## XMP/IPTC

准备本地 DSC_4301.JPG、DSC_4301.NEF、DSC_4345.NEF 后依次运行。脚本使用独立的设置与照片副本。成片验证还通过 Windows PresentationCore 调用系统图像解码器，核对标题、关键词、机型、尺寸和位深。

```powershell
.\scripts\check-xmp-presets.ps1
.\scripts\check-xmp-delivery.ps1
.\scripts\check-metadata-export.ps1
.\target\release\nefkon-lab.exe embedded-xmp 'D:\测试\成片.tif'
```

[支持字段和边界](XMP.md)列出默认关闭的输出选项及未支持的扩展。TIFF 的 ICC 和 XMP 把标签长度与图像像素数量分开检查，避免小图的配置文件被误判为缺失。测试核对了 101 × 77 合成图开关 XMP 前后的像素与 ICC。严格原厂对照的零差异条件不变。

## 显影引擎

默认是完整独立的 Rust 引擎。右侧「显影引擎」可选择独立 Rust 或自动选择；本版本没有注册外部引擎，因此自动选择也会明确标注回退到 Rust，并生成完全相同的结果。“仅已授权外部引擎”在没有扩展时不可用。

编辑区包含独立风格、高级细节、亮度与色彩、曝光、白平衡、色阶与曲线和构图工具，均是独立算法，并非尼康原厂的同名算法，也不承诺原始高光恢复。零默认值保留本项目原来的显影结果，旧独立配方继续可读。

扩展接入边界、选择及回退原则见 [引擎契约](ENGINE_PROVIDER.md)。本项目不含尼康 SDK、文档、原厂专有库，也不搜索、调用这类库。

## 机内观感估算回归

参照[样片和对照方法](CAMERA_FIT.md)分别运行桌面测试、公开样片测试和双曝光 TIFF 对照。保留解码失败记录。正式对照追加 `-Formal`，像素或 ICC 不一致时失败。

## 复测

```powershell
cargo fmt --all -- --check
cargo test --workspace --locked --release
cargo clippy --workspace --all-targets --release --locked -- -D warnings
.\scripts\check-z30.ps1
.\scripts\check-gui-trial.ps1
.\scripts\check-rgb.ps1
.\scripts\check-export-queue.ps1
.\scripts\check-export-folders.ps1
.\scripts\check-export-recovery.ps1
.\scripts\check-large-gallery.ps1
.\scripts\benchmark-viewer.ps1 -Candidate .\target\release\nefkon.exe -Iterations 30 -FullJpeg
.\scripts\check-sidecar-review.ps1 -SidecarDirectory "D:\验收副本\NKSC_PARAM"
.\scripts\check-exposure-sync.ps1 -Source "D:\验收副本" -ReturnedSidecar "D:\工坊回传\NKSC_PARAM\DSC_4301.NEF.nksc"
.\scripts\check-engines.ps1
.\scripts\check-ui-scale.ps1
.\scripts\check-shooting-card.ps1
.\scripts\check-views.ps1
.\scripts\check-studio-ui.ps1
.\scripts\check-reference-ui.ps1
.\scripts\check-menus.ps1
.\scripts\check-editor-focus.ps1
.\scripts\check-utilities.ps1
.\scripts\check-editor-local.ps1
.\scripts\check-editor-advanced.ps1
.\scripts\check-preferences-export.ps1
.\scripts\check-culling.ps1 -ExePath .\target\release\nefkon.exe
.\scripts\check-parity.ps1
```

底层检查使用项目的 21 个私人样片，多图验收使用其中四张 NEF 的隔离副本，默认布局验收另测全部 21 个文件的配对和筛选。脚本创建唯一实验目录和独立副本，记录原片前后 SHA-256、传感器及预览尺寸、0 EV 与 +1 EV 两份 TIFF 和一次重复输出。原片、安装包、研究截图和参考输出均留在本机。清单与已测结果见[验证记录](STATUS.md)。

### 无界面工具

```powershell
$lab = '.\target\release\nefkon-lab.exe'
$icc = "$env:WINDIR\System32\spool\drivers\color\sRGB Color Space Profile.icm"
& $lab engines
& $lab render-with auto .\input\DSC_4301.NEF 0 .\auto.tif $icc
& $lab metadata .\input\DSC_4301.NEF
# 使用已保存的独立配方导出 RAW 或 RGB 照片
& $lab render-recipe .\input\example.jpg .\edited.tif $icc
& $lab recipe .\input\DSC_4301.NEF
& $lab probe .\input\DSC_4301.NEF
& $lab sidecar .\input\NKSC_PARAM\DSC_4301.NEF.nksc
& $lab render .\input\DSC_4301.NEF 1 .\plus-one.tif $icc
& $lab inspect .\reference.tif
& $lab compare .\reference.tif .\plus-one.tif
& $lab diagnose .\reference.tif .\plus-one.tif
```

比较工具仅接受 RGB 每通道 16 位 TIFF。缺少 ICC、ICC 字节不一致、方向或压缩标记不一致，或任一像素任一通道不等，命令都会失败。比较前需单独记录原片身份、编辑状态和环境。相同像素不保证所有元数据都一致。传入的配置文件只用于嵌入，当前计算按 sRGB 传递函数执行。
