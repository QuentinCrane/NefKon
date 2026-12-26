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
  --settings-dir "$PWD/target/mac-settings" "$HOME/Pictures"
```

## 在 Mac 上审片

- 默认打开“图片”目录。用 `Cmd+O` 选择文件夹，`Cmd+L` 输入路径，也可以把文件夹拖进窗口。左栏“磁盘”展开 `/Volumes`，插入存储卡后再点一次即可刷新。点文件夹名才会切换图库。
- `Option+0` 和 `Option+9` 切换图库和单图，`Cmd+1–5` 评星，`Cmd+0` 清除星级。用 `Cmd+Z` 撤销，`Cmd+Shift+Z` 重做，`Cmd+S` 保存配方，`Cmd+E` 导出。
- 窗口初始大小按屏幕可用区域计算。用 `Cmd++`、`Cmd+-` 调整界面比例，`Cmd+Shift+0` 恢复到 100%。检焦时用查看器的 1:1 按钮。
- 配置、相册和导出队列默认保存在 `~/Library/Application Support/NefKon/`。配方、版本、元数据和导出文件沿用照片所在目录下的 NefKon 子目录。扫描和导入会跳过以 `._` 开头的 AppleDouble 文件。
- 导出时可嵌入系统 ColorSync 的 sRGB 配置。选片样张用系统中文字体生成 PDF，可在“预览”中打开后按 `Cmd+P` 打印。幻灯片支持本地 WAV 和 MP3。
- “其他应用”接受应用包的绝对路径，例如 `/System/Applications/Preview.app`。访达、视频和指定应用通过系统的 `open` 命令启动。

## 性能与验证

图库中的 JPEG 由 ImageIO 直接缩小解码，按 EXIF 方向生成 sRGB 缩略图。无法生成时回退到原 Rust 解码器。单图调整时，如果预览尺寸不变，wgpu 会更新现有 Metal 纹理。变更尺寸或进入比较模式时仍分配独立纹理。RAW 显影、100% 检焦和导出不使用图库缩略图。

在上述 M4 上，用同一张 6000 × 4000 合成 JPEG 交替运行两种解码路径，分别预热一次后取 11 次中位数。生成 200 × 133 图库图像的耗时从 37.33 ms 降至 11.80 ms。计时包含文件读取、解码、缩放及转换为 egui 像素，不包含 GPU 上传或显示。磁盘缓存未清空，结果仅反映该 JPEG 测试。

```sh
cargo fmt --all -- --check
cargo clippy --workspace --release --all-targets --locked -- -D warnings
cargo test --workspace --release --locked
cargo test -p nefkon --release --locked macos_gallery_benchmark -- --ignored --nocapture
cargo test -p nefkon-desktop --release --locked silent_pcm_play_pause_close -- --ignored
```

已通过应用包启动 Studio 图库、单图和四图对比，以及 Classic 双图和工坊单图。另验证了 JPEG 方向、缩略图解码回退、纹理更新、JPEG/TIFF 导出配置回读、静音 WAV 播放和单屏窗口定位。真实 NEF/NRW、外接存储卡、多屏切换和 Intel Mac 仍需实机验证。

有可用的 NEF 副本时，可运行现有的曝光拖动测试。测试会复制样片到临时目录，核对连续调整的预览像素并报告耗时。

```sh
NEFKON_BENCH_NEF="/path/to/photo.NEF" cargo test -p nefkon --release --locked \
  exposure_drag_latency -- --ignored --nocapture
```
