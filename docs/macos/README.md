# NefKon macOS 开发版

[返回首页](../../README.md) · [显影引擎](../ENGINE_PROVIDER.md) · [机型记录](../CAMERAS.md)

在 Mac 上浏览存储卡、并排比较连拍、调整 RAW 并批量导出。桌面端共用 Rust 显影核心，Apple 芯片机型还可以用 Metal 加速预览。

本分支的原厂 SDK、Core Image 蒙版和本地对象识别需要[按源码版指南重新构建](R38_TEST_SETUP.md)。下方历史发布包未包含这些改动。

## 安装与升级

**Apple Silicon · 0.1.0-preview.17**　安装包要求 macOS 11.0 或更高版本。选择一种安装方式，在 GitHub 文件页点「Download raw file」下载。

| 下载 | 使用方式 | SHA-256 |
| --- | --- | --- |
| [PKG 安装包](../../artifacts/macos/NefKon-0.1.0-preview.17-arm64.pkg) | 双击并按提示授权，安装到「应用程序」 | `30336fc2edcba50663a3308fc02cf45f08c451ad2bf428aa7e5310b4ff51e9e3` |
| [APP ZIP 便携版](../../artifacts/macos/NefKon-0.1.0-preview.17-arm64.app.zip) | 在访达里解压，打开 `NefKon.app` | `03903e81b70e54c88dc13f07aa68ab077903ff90b5c9a5e81c86e6b68c902f5a` |

2026-12-30 根据源码 `fe4850c` 重新打包，版本号仍为 preview.17。两种格式包含同一份应用。预览版使用本地临时签名，PKG 未签名，尚未通过 Apple 公证。macOS 可能限制打开下载的副本。

- **升级**前保存编辑并退出 NefKon。安装器只更新 `/Applications/NefKon.app`。便携版可直接替换原来的应用。
- **卸载**时退出并将应用移到废纸篓。个人配置与照片旁的调整记录会保留。

## 构建与启动

在装有 Xcode Command Line Tools 和 Rust stable 的 Mac 上，从仓库根目录运行以下命令。

```sh
./scripts/package-macos.sh
open artifacts/macos/local/NefKon.app
```

本机构建写入 `artifacts/macos/local/`，包含应用、`NefKon-<版本>-<架构>.pkg` 和 `NefKon-<版本>-<架构>.app.zip`。目录由 Git 忽略。重新打包会更新本机副本，保留上一级目录里的预览包。脚本从可执行文件读取处理器架构和最低系统版本。

Dock 和访达使用 [NefKon.icns](../../packaging/macos/NefKon.icns)，包含 16 到 1024 像素的图标。维护者更改[三端共享的矢量原稿](../../assets/icons/nefkon.svg)后，可在装有 Node.js 和 librsvg 的 Mac 上运行 `node scripts/common/make-icons.mjs` 更新三端图标和宣传横幅。日常构建直接使用仓库里的图标文件。

正式分发时，先在钥匙串中配置两张 Developer ID 证书和公证凭据。将下面三个值替换为本机证书名称与已有的 notarytool 配置名。两张证书分别用于签署应用和安装包。配置公证凭据后，脚本会提交 PKG 给 Apple，等待结果并装订、验证 PKG 的公证票据。

```sh
NEFKON_APP_IDENTITY='Developer ID Application: NAME (TEAMID)' \
NEFKON_INSTALLER_IDENTITY='Developer ID Installer: NAME (TEAMID)' \
NEFKON_NOTARY_PROFILE='nefkon-notary' \
./scripts/package-macos.sh
```

想用独立设置测试照片副本，可以从终端直接运行程序。将最后一个参数改为照片或目录路径。

```sh
artifacts/macos/local/NefKon.app/Contents/MacOS/NefKon \
  --settings-dir "$(mktemp -d)" "$HOME/Pictures"
```

## 当前源码版的窗口与设置

- 现代 NefKon 使用 macOS 的标题栏、系统菜单和可自定义的工具栏。点标题栏中的图库、单图、对比或按 `⌥⌘1`、`⌥⌘2`、`⌥⌘3` 切换视图。用 `⌥⌘T` 隐藏或显示工具栏。「显示 → 自定义工具栏…」可调整快捷操作，省略号按钮可展开完整菜单。
- 对比区用并排双框、四格和半边填充的图标区分双图选片、四图选片和同图前后。锁形按钮固定参考图，链条按钮切换联动缩放。窗口较窄时，悬停可查看按钮名称，筛选与排序收在省略号中。
- 用「NefKon → 设置…」或 `⌘,` 打开独立窗口。也可沿用 `⌘K`。四个分类沿用 Windows 版的名称和设置项。用「处理与元数据」配置本地 SDK 和记录保存方式。「工作区」中可以直接打开工具栏自定义面板。
- 设置窗口内按 `⌘S` 保存，按 `⌘W` 或 Esc 关窗。外观、界面比例和减少动态效果沿用即时保存逻辑。启用 VoiceOver 或切换控制时沿用主窗口内带有辅助功能支持的设置面板。

## 在 Mac 上审片

- 默认打开“图片”目录。用 `Cmd+O` 选择文件夹，`Cmd+L` 输入路径，也可以把文件夹拖进窗口。左栏“磁盘”展开 `/Volumes`，插入存储卡后再点一次即可刷新。点文件夹名才会切换图库。
- `Option+0` 和 `Option+9` 切换图库和单图，`Cmd+1–5` 评星，`Cmd+0` 清除星级。用 `Cmd+Z` 撤销，`Cmd+Shift+Z` 重做，`Cmd+S` 保存配方，`Cmd+E` 导出。
- 在当前源码版的“编辑”菜单中用 `Cmd+Shift+C` 复制调整，用 `Cmd+Shift+V` 应用到另一张照片，保留目标照片的星级。窗口关闭和 `Cmd+Q` 都会尝试保存最近的编辑。
- 窗口初始大小按屏幕可用区域计算。用 `Cmd++`、`Cmd+-` 调整界面比例，`Cmd+Shift+0` 恢复到 100%。在照片上捏合缩放，放大后双指滑动平移。检焦时用查看器的 1:1 按钮。
- 配置、相册和导出队列默认保存在 `~/Library/Application Support/NefKon/`。配方、版本、元数据和导出文件沿用照片所在目录下的 NefKon 子目录。扫描和导入会跳过以 `._` 开头的 AppleDouble 文件。
- 导出时可嵌入系统 ColorSync 的 sRGB 配置。选片样张用系统中文字体生成 PDF，可在“预览”中打开后按 `Cmd+P` 打印。幻灯片支持本地 WAV 和 MP3。
- “其他应用”接受应用包的绝对路径，例如 `/System/Applications/Preview.app`。访达、视频和指定应用通过系统的 `open` 命令启动。

## 高效率压缩 NEF

默认使用 Rust 独立显影。遇到独立引擎无法解码的 NEF，画布上方会标明当前显示的是内嵌预览。macOS 12 及以上可点“切换到 Core Image”，也可在右侧“调整 → 优化校准”的引擎菜单选择 Core Image。只有系统支持对应机型和压缩格式时才能显影。损坏文件可直接切换到下一张。

Core Image 影响本次会话后续的 RAW 预览、比较和导出。它提供经过系统显影的 16 位 sRGB 像素，随后应用 NefKon 调整。它与独立显影的初始色彩和高光表现可能不同。机内观感估算需要使用独立引擎。重启后想按同样方式查看配方，请再次选择 Core Image，或用以下命令启动。

```sh
open -n artifacts/macos/local/NefKon.app --args --engine=core-image "/path/to/photo.NEF"
```

## Apple 芯片加速

使用原生 arm64 Rust 工具链构建时，以下优化默认启用。

- **Metal 预览**。独立显影在首次解码 RAW 时并行准备计算管线。预览线程跨照片复用命令队列，使用 NEON 将线性 RGB 复制到统一内存，同时检查非有限值。单图适窗预览只涉及曝光、白平衡或原始画面时，GPU 一次完成线性增益、显示转换、EXIF 转向和 RGB 直方图统计。每组线程先统计 16 × 128 像素区域，再将非空色阶合并到整张图。点开底部“状态”，看到 `[Metal]` 就表示这张预览使用了 GPU 计算。调参时复用当前照片的输入和输出缓冲区，切换照片、显影引擎或进入 1:1 时释放。
- **ARM NEON**。16 位 RGB 竖片分块旋转，直接处理三个通道。原尺寸检焦和导出保留 16 位渲染流程。
- **Accelerate 和 ImageIO**。内嵌 JPEG 缩小后由 vImage 将竖片直接转入界面像素缓冲区。Core Image 显影后的 RGBA16 在原缓冲区内压缩成 RGB16。
- **16 位色彩转换**。像素数达到 1,048,576 的照片复用约 2.63 MiB 的 sRGB 表。每 256 个相邻的正浮点值记录一次输出和进位边界，保留原算法的取整结果。
- **细节调整**。锐化、降噪、清晰度及皮肤平滑所需的高斯滤波改为分块并行，保留边缘像素、计算顺序和中间舍入。每个工作线程只暂存当前图块的浮点值，省去两张全尺寸浮点中间图。
- **顺序预读**。单图适窗使用独立引擎时，当前预览完成后按浏览方向提前准备一张 RAW。前台线程使用 macOS 的 `userInitiated` 优先级，预读使用 `utility`。切图时会比对文件身份、修改时间、大小、配方和纹理限制。预读结果只供适窗预览使用，跳过符号链接和标记为未下载的文件。

预读会额外读取相邻照片，解码时也会暂时增加内存和 CPU 使用。使用慢速存储或需要省电时，可以用 `NEFKON_DISABLE_READ_AHEAD=1 artifacts/macos/local/NefKon.app/Contents/MacOS/NefKon` 关闭。

Metal 计算仅处理至少 262144 像素、长边不超过 2048 的适窗图。裁切、曲线、局部调整等操作及无法使用 Metal 的情况自动走原渲染流程。要对照 CPU 预览，可从终端执行以下命令。这个开关只影响 RAW 预览计算，界面仍可使用 Metal。

```sh
NEFKON_DISABLE_METAL_PREVIEW=1 artifacts/macos/local/NefKon.app/Contents/MacOS/NefKon "/path/to/photo.NEF"
```

## 性能与验证

本次重建包含的 Metal 预览优化见 [M4 性能对照](M4-2026-12-29.md)。Mac 版工坊的版本、星级、色标和曝光字段见 [NX Studio 旁文件实测](NX-STUDIO-2026-12-29.md)。

文件夹扫描和配方读取在后台执行。等待系统访问权限期间可以取消打开或切换目录。图库中的 JPEG 用 ImageIO 按 EXIF 方向缩小解码。RAW 载入期间会先显示内嵌 JPEG，竖片和大于 2500 万像素的内嵌图优先缩小解码后再转向。独立显影、原尺寸检焦和导出始终使用所选引擎的输出。显式开启“查看内嵌预览”时，查看器显示相机预览。

单图适窗调整时，应用最多缓存一张不超过 192 MiB 的已解码栅格图。曝光、色温和独立通道曲线等调整按原始色深查表，先调整再缩小。跨通道和空间处理继续走完整渲染。尺寸不变的单图可复用 Metal 纹理，固定参考图和对比图保留独立纹理。应用按设备能力申请最高 16384 像素的纹理边长。

下表记录了 0.1.0-preview.17 在 Apple M4、16 GB 内存、macOS 27.3 上的 release 构建实测，磁盘缓存未清空。曝光拖动从最后一次输入计时到预览提交给 egui，包含 Metal 计算和直方图统计，不含界面纹理上传和屏幕刷新。

| 测试 | 结果 |
| --- | --- |
| 6000 × 4000 合成 JPEG 的图库缩略图 | 两条路径交替运行各 11 次，中位数从 37.15 ms 降到 11.81 ms |
| 同一 JPEG 连续调整曝光 | 11 次中位数从 135.38 ms 降到 5.01 ms，抽查首帧、第一次和最后一次调整的全部显示像素 |
| Z 30 竖片内嵌预览 | 同轮对比 5 次，中位数从 97.28 ms 降到 42.43 ms |
| Z 30 已解码竖片全尺寸 RGB16 渲染 | 48.51 → 16.89 ms |
| Z 6 已解码横片全尺寸 RGB16 渲染 | 51.14 → 13.11 ms |
| 单图顺序切换 RAW | 关闭预读时 151.52 ms，开启且命中时 3.20 ms。每张完成后停留 400 ms，共 8 次切换，最慢一次命中为 4.43 ms |
| Z 30 独立显影曝光拖动 | 两版各 120 轮，包含 90 轮专项测试和 30 轮整套回归，每轮 10 次请求。中位数 6.49 → 4.37 ms，P95 为 8.40 → 6.70 ms。逐轮核对全部显示像素和直方图 |
| 5568 × 3712 合成图的锐化滤波与混合 | 5 次中位数 159.25 → 15.27 ms，σ = 1.25 |
| 同尺寸清晰度滤波与混合 | 5 次中位数 267.04 → 34.78 ms，σ = 4 |
| 1000 条图库记录 | 首批 40 张 9.33 ms，跳到最后 40 张 10.59 ms，全量 178.29 ms。使用 4 份 RAW 的硬链接，主要验证任务调度和缓存上限 |

全尺寸渲染和拖动与上一版 `5f2d029` 对比。全尺寸使用 Z 30 样片 5812 和 Z 6 样片 3582，交替运行 3 组，每组 7 次，取组内中位数的中位数，不含解码、编码或写盘。滤波单独对照原图像库的高斯模糊与混合，计时不含其他显影步骤。

首次打开和快速跳到未预读的照片仍需解码。Z 30 从 RAW 准备独立显影预览的中位数为 163.16 ms，Z 6 为 193.64 ms。顺序切图的成绩取决于上一张停留的时间和存储速度，不能用作首次打开时间。

[raw.pixls.us](https://raw.pixls.us/) 的公开样片编号与[机型记录](../CAMERAS.md)对应。独立引擎对 Z 30、Z 6、Z 50、A1000、1 J1、D90 和两份 D700 样片分别用 `5f2d029` 和当前版本以 +0.75 EV 输出 TIFF。8 组 16 位像素、方向、压缩方式及 ICC 均一致。另用 Z 30 和 A1000 验证独立显影，用 Z 30 和 Z 8 高效率压缩样片验证 Core Image。四次工作流均包括调整、撤销、重做、保存、重开、1:1 检焦及 TIFF 回读，导出的显示像素与原尺寸预览一致，原片内容未变。

实际应用窗口还验证了评星后立即退出、复制粘贴调整、打开和取消系统文件夹选择、切换显影、8256 × 5504 原尺寸纹理、全尺寸 JPEG 导出和五种布局组合。触控板捏合使用事件回放验证。外接存储卡、多屏切换和 Intel Mac 仍需实机验证。

## 复测

回归脚本在临时目录内打包，结束时自动清理。运行 `./scripts/package-macos.sh` 可在 `artifacts/macos/local/` 保留一份本地构建。

在有图形会话的 Mac 上运行 `./scripts/check-macos.sh`。脚本会执行格式和 Clippy 检查、工作区测试、合成 JPEG 基准、打包、安装选项与升级路径检查，并解开 PKG 和 ZIP，核对两者包含的应用、签名、安装包本地化资源和十份多分辨率图标。图标回归通过 AppKit 比较访达与渲染首帧后的运行图标。截图测试直接启动解包后的应用并验证签名，不实际写入“应用程序”。arm64 上还会穷举测试 sRGB 表覆盖的 176,160,768 个浮点输入，对照高斯滤波结果，并在真实 GPU 上核对八种 EXIF 方向、显示取整边界和直方图。可选环境变量使用绝对路径，按需提供其中任意几项。

```sh
NEFKON_BENCH_NEF="/path/to/Z30.NEF" \
NEFKON_CORE_IMAGE_RAW="/path/to/Z8.NEF" \
NEFKON_GALLERY_DIR="/path/to/at-least-1000-raw-files" \
./scripts/check-macos.sh
```

第一项需独立引擎可解码、带内嵌 JPEG 的 NEF。顺序切图默认复制此样片到临时目录，也可另设 `NEFKON_READ_AHEAD_DIR` 指向包含多张可独立显影 NEF 或 NRW 的目录。第二项需 macOS 可显影的 RAW。调整和导出测试使用临时副本。提供相应的 RAW 路径时，脚本还会用解包后的应用打开隔离副本，检查截图生成并逐字节核对原片。静音播放测试另行运行 `cargo test -p nefkon-desktop --release --locked silent_pcm_play_pause_close -- --ignored`。
