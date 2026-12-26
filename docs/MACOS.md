# NefKon macOS 开发版

[返回首页](../README.md) · [显影引擎](ENGINE_PROVIDER.md) · [机型记录](CAMERAS.md)

本分支基于 0.1.0-preview.17。已在 Apple M4、16 GB 内存、macOS 27.3 上构建并运行。Windows 版的机型记录可用于选择测试样片，macOS 版的实机验证范围见下文。

## 构建与启动

安装 Xcode Command Line Tools 和 Rust stable，在仓库根目录运行以下命令。

```sh
./scripts/package-macos.sh
open artifacts/NefKon.app
```

脚本会按本机 Rust 工具链架构生成应用包，重复执行会替换上次的构建。应用使用本地临时签名，未用 Developer ID 签名或公证。构建产物不进 Git。

想用独立设置测试照片副本，可以从终端直接运行程序。将最后一个参数改为照片或目录路径。

```sh
artifacts/NefKon.app/Contents/MacOS/NefKon \
  --settings-dir "$(mktemp -d)" "$HOME/Pictures"
```

## 在 Mac 上审片

- 默认打开“图片”目录。用 `Cmd+O` 选择文件夹，`Cmd+L` 输入路径，也可以把文件夹拖进窗口。左栏“磁盘”展开 `/Volumes`，插入存储卡后再点一次即可刷新。点文件夹名才会切换图库。
- `Option+0` 和 `Option+9` 切换图库和单图，`Cmd+1–5` 评星，`Cmd+0` 清除星级。用 `Cmd+Z` 撤销，`Cmd+Shift+Z` 重做，`Cmd+S` 保存配方，`Cmd+E` 导出。
- 在“照片”菜单中用 `Cmd+Shift+C` 复制调整，用 `Cmd+Shift+V` 应用到另一张照片，保留目标照片的星级。窗口关闭和 `Cmd+Q` 都会尝试保存最近的编辑。
- 窗口初始大小按屏幕可用区域计算。用 `Cmd++`、`Cmd+-` 调整界面比例，`Cmd+Shift+0` 恢复到 100%。在照片上捏合缩放，放大后双指滑动平移。检焦时用查看器的 1:1 按钮。
- 配置、相册和导出队列默认保存在 `~/Library/Application Support/NefKon/`。配方、版本、元数据和导出文件沿用照片所在目录下的 NefKon 子目录。扫描和导入会跳过以 `._` 开头的 AppleDouble 文件。
- 导出时可嵌入系统 ColorSync 的 sRGB 配置。选片样张用系统中文字体生成 PDF，可在“预览”中打开后按 `Cmd+P` 打印。幻灯片支持本地 WAV 和 MP3。
- “其他应用”接受应用包的绝对路径，例如 `/System/Applications/Preview.app`。访达、视频和指定应用通过系统的 `open` 命令启动。

## 高效率压缩 NEF

默认使用 Rust 独立显影。遇到独立引擎无法解码的 NEF，画布上方会标明当前显示的是内嵌预览。macOS 12 及以上可点“切换到 Core Image”，也可在右侧“调整 → 优化校准”的引擎菜单选择 Core Image。只有系统支持对应机型和压缩格式时才能显影。损坏文件可直接切换到下一张。

Core Image 影响本次会话后续的 RAW 预览、比较和导出。它提供经过系统显影的 16 位 sRGB 像素，随后应用 NefKon 调整。它与独立显影的初始色彩和高光表现可能不同。机内观感估算需要使用独立引擎。重启后想按同样方式查看配方，请再次选择 Core Image，或用以下命令启动。

```sh
open -n artifacts/NefKon.app --args --engine=core-image "/path/to/photo.NEF"
```

## Apple 芯片加速

使用原生 arm64 Rust 工具链构建时，以下优化默认启用。

- **Metal 预览**。独立显影在首次解码 RAW 时并行准备计算管线。单图适窗预览只涉及曝光、白平衡或原始画面时，GPU 一次完成线性增益、显示转换和 EXIF 转向。点开底部“状态”，看到 `[Metal]` 就表示这张预览使用了 GPU 计算。调参时复用统一内存中的输入和输出缓冲区，切换照片、显影引擎或进入 1:1 时释放。
- **ARM NEON**。16 位 RGB 竖片分块旋转，直接处理三个通道。原尺寸检焦和导出保留 16 位渲染流程。
- **Accelerate 和 ImageIO**。内嵌 JPEG 缩小后由 vImage 将竖片直接转入界面像素缓冲区。Core Image 显影后的 RGBA16 在原缓冲区内压缩成 RGB16。
- **系统调度**。当前照片的预览线程使用 macOS 的 `userInitiated` 服务质量，由系统选择性能核或能效核。

Metal 计算仅处理至少 262144 像素、长边不超过 2048 的适窗图。裁切、曲线、局部调整等操作及无法使用 Metal 的情况自动走原渲染流程。要对照 CPU 预览，可从终端执行以下命令。这个开关只影响 RAW 预览计算，界面仍可使用 Metal。

```sh
NEFKON_DISABLE_METAL_PREVIEW=1 artifacts/NefKon.app/Contents/MacOS/NefKon "/path/to/photo.NEF"
```

## 性能与验证

文件夹扫描和配方读取在后台执行。等待系统访问权限期间可以取消打开或切换目录。图库中的 JPEG 用 ImageIO 按 EXIF 方向缩小解码。RAW 载入期间会先显示内嵌 JPEG，竖片和大于 2500 万像素的内嵌图优先缩小解码后再转向。独立显影、原尺寸检焦和导出始终使用所选引擎的输出。显式开启“查看内嵌预览”时，查看器显示相机预览。

单图适窗调整时，应用最多缓存一张不超过 192 MiB 的已解码栅格图。曝光、色温和独立通道曲线等调整按原始色深查表，先调整再缩小。跨通道和空间处理继续走完整渲染。尺寸不变的单图可复用 Metal 纹理，固定参考图和对比图保留独立纹理。应用按设备能力申请最高 16384 像素的纹理边长。

以下为上述 M4 的 release 构建实测，磁盘缓存未清空。曝光拖动从最后一次输入计时到预览提交给 egui，包含 Metal 计算和直方图统计，不含界面纹理上传和屏幕刷新。

| 测试 | 结果 |
| --- | --- |
| 6000 × 4000 合成 JPEG 的图库缩略图 | 两条路径交替运行各 11 次，中位数从 37.15 ms 降到 11.81 ms |
| 同一 JPEG 连续调整曝光 | 11 次中位数从 135.38 ms 降到 5.01 ms，抽查首帧、第一次和最后一次调整的全部显示像素 |
| Z 30 竖片内嵌预览 | 同轮对比 5 次，中位数从 97.28 ms 降到 42.43 ms |
| Z 30 已解码竖片全尺寸 RGB16 渲染 | 3 组各 7 次，取组内中位数的中位数。从优化前的 108.44 ms 降到 51.77 ms，不含编码和写盘 |
| Z 30 独立显影曝光拖动 | CPU 与 Metal 交替运行，各 3 组 × 30 轮，每轮 10 次请求。中位数从 7.82 ms 降到 6.11 ms，P95 从 8.92 ms 降到 7.74 ms，逐轮核对全部显示像素和直方图 |
| 1000 条图库记录 | 首批 40 张 9.33 ms，跳到最后 40 张 10.59 ms，全量 178.29 ms。使用 4 份 RAW 的硬链接，主要验证任务调度和缓存上限 |

Z 30 使用样片 5812。单独指定 `-C target-cpu=apple-m4` 的全尺寸结果为 51.91 ms，因此打包保留通用 arm64 编译目标。独立引擎重新解码并准备预览仍需约 165 ms，期间可先看内嵌图。使用打包应用打开 Z 30 后，静置 10 秒，每两秒采一次进程 CPU 用量，5 次均为 0.0%，常驻内存约 836 MiB。

[raw.pixls.us](https://raw.pixls.us/) 的公开样片编号与[机型记录](CAMERAS.md)对应。独立引擎对 Z 30、Z 6、Z 50、A1000、1 J1、D90 和两份 D700 样片分别用优化前的 `e73da2a` 和当前版本以 +0.75 EV 输出 TIFF。8 组 16 位像素、方向、压缩方式及 ICC 均一致。另用 Z 30 和 A1000 验证独立显影，用 Z 30 和 Z 8 高效率压缩样片验证 Core Image。四次工作流均包括调整、撤销、重做、保存、重开、1:1 检焦及 TIFF 回读，导出的显示像素与原尺寸预览一致，原片内容未变。

实际应用窗口还验证了评星后立即退出、复制粘贴调整、打开和取消系统文件夹选择、切换显影、8256 × 5504 原尺寸纹理、全尺寸 JPEG 导出和五种布局组合。触控板捏合使用事件回放验证。外接存储卡、多屏切换和 Intel Mac 仍需实机验证。

## 复测

在有图形会话的 Mac 上运行 `./scripts/check-macos.sh`。脚本会执行格式和 Clippy 检查、工作区测试、合成 JPEG 基准、打包、签名验证和临时目录下的应用截图检查。arm64 上还会在真实 GPU 上核对八种 EXIF 方向和显示取整边界。可选环境变量使用绝对路径，按需提供其中任意几项。

```sh
NEFKON_BENCH_NEF="/path/to/Z30.NEF" \
NEFKON_CORE_IMAGE_RAW="/path/to/Z8.NEF" \
NEFKON_GALLERY_DIR="/path/to/at-least-1000-raw-files" \
./scripts/check-macos.sh
```

第一项需独立引擎可解码、带内嵌 JPEG 的 NEF。第二项需 macOS 可显影的 RAW。调整和导出测试使用临时副本。静音播放测试另行运行 `cargo test -p nefkon-desktop --release --locked silent_pcm_play_pause_close -- --ignored`。
