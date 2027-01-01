# Apple Silicon 本地构建、原厂显影与智能蒙版

本分支保留 r38 智能蒙版、三种 AI 去杂色、独立 Rust 显影、Core Image、Metal 和相同的桌面/安卓蒙版数据格式。**历史 preview.17 PKG/ZIP 不是本次 r38 构建。** 本次应当从源码在 Mac 生成本地 APP/PKG。

## 1. 拉取与构建

原有 checkout 若有未提交内容，请先使用下方命令克隆一份新目录。需要 Apple Silicon、macOS 13+（AI wheel 的要求）、Xcode Command Line Tools、Rust stable 与原生 arm64 Python 3.11/3.12。未安装开发工具时，先按官方提示执行 `xcode-select --install`，Rust 使用 https://rustup.rs/ 。

```bash
git clone --branch MacOS --single-branch https://github.com/QuentinCrane/NefKon.git NefKon-r38-test
cd NefKon-r38-test
python3.12 scripts/macos/setup-r38-ai.py
bash scripts/package-macos.sh
bash scripts/macos/run-r38-test.sh "/absolute/path/to/test-photos"
```

若使用 Python 3.11，将 python3.12 改为 python3.11。模型直接从原始发布者固定版本获取，本地一并校验大小、SHA-256；再次运行自动跳过已验证文件。文件不会进入 Git。四个模型权重合计 309,962,009 字节（约 295.6 MiB），另有两个独立降噪辅助代码。配置与本地 venv 位于 `~/Library/Application Support/NefKonAI/r38-test`，启动脚本使用独立 app-settings，不改正常使用的 NefKon 配置。从 Finder 直接启动时，程序依次使用 NEFKON_AI_CONFIG、常规 NefKonAI/runtime.toml、r38-test/runtime.toml。可用 `--root` 改位置，并在启动时设置 `NEFKON_R38_TEST_ROOT` 为相同目录。

| 能力 | 权重 | 许可来源 |
|---|---:|---|
| 人物/主体/风景智能蒙版 | DETR Panoptic FP32 172,282,717B | Meta Apache-2.0 原模型，Xenova 固定 ONNX 转换 |
| 快速去杂色 | RawNIND 31,057,086B | [CC-BY-4.0](https://huggingface.co/pch/rawmakase-models/blob/b30064fadff9b0fcd86efbd547e5a7de7d188459/rawnind-utnet2-bayer/LICENSE) |
| 均衡去杂色 | Greycard 20,297,204B | GPL-3.0，其外部代码 GPL-3.0-or-later |
| 高质量去杂色 | Nonlocal 86,325,002B | MIT 权重；独立估算源码按其上游许可取得，本地转换为已验证的 NumPy NNLS 实现 |

固定下载源、权重与代码 SHA-256 在 [r38-ai-assets.json](../../scripts/macos/r38-ai-assets.json)。原始模型权重、专有 SDK 都不随公开仓库二次分发；每台设备从各自来源取得所需文件。Python、ORT 运行时依赖从公开包源下载安装，不复制 Windows Python/CUDA 环境。

## 2. 接入 Mac 版 Nikon Image SDK

使用你已获授权的 [Nikon Image SDK](https://sdk.nikonimaging.com/apply/selectcategory) 1.47.1。构建脚本接受外层 Nikon-distributions.zip 和原包 S-SDKNEF-001BF-ALLIN.zip，校验内层文件 SHA-256 后只提取 Mac 依赖。需要 Xcode 命令行工具及按 Nikon 手册安装的色彩配置。原厂依赖、模型和个人配置均留在本机。

在源码根目录运行以下命令。第二条命令输出适配器路径。

```bash
export PATH="$HOME/.cargo/bin:$PATH"
bash scripts/macos/build-local-provider.sh "$HOME/Desktop/Nikon-distributions.zip"
```

**日常使用**　进入「编辑 → 选项 → 处理与元数据 → 浏览适配器」，选择生成的 `nefkon-local-render`，确认本地授权，点「验证并接入」并重启。默认目录是 `~/Library/Application Support/NefKon/local-provider/nikon-1.47.1/`，可以在访达按 ⇧⌘G 粘贴。脚本拒绝覆盖已有目录，更新时可把新目录作为第二个参数传入，验证新适配器后再处理旧目录。

**隔离测试**　以下命令把 SDK 注册到单独的测试配置，启动时自动选择原厂显影。已注册的机器只需最后一行，也可在访达双击 scripts/macos/NefKon.command。

```bash
AI="$HOME/Library/Application Support/NefKonAI/r38-test"
ADAPTER="$HOME/Library/Application Support/NefKon/local-provider/nikon-1.47.1/nefkon-local-render"
cargo build --release --locked -p nefkon-core --bin nefkon-lab
target/release/nefkon-lab provider-register "$ADAPTER" "$AI/app-settings/preferences.toml"
target/release/nefkon-lab provider-check "$AI/app-settings/external-renderer.toml"
bash scripts/macos/run-r38-test.sh
```

- 「自动选择」先用原厂显影，蒙版等后处理在 Rust 中执行。不支持的参数会显示回退结果。纯外部引擎拒绝独立后处理。
- 「Core Image」单独保留，可使用蒙版。原厂优化校准、原厂白平衡等选项仅适用于 SDK。要改原厂锐度或对比度，请先选定具体优化校准。使用灵活颜色时先选择「最新系统」。
- 适配器采用独立的原生进程。宿主验证 Mach-O 架构、动态库版本、程序与 10 项依赖的指纹。SDK 1.47.1 的开发目录中两份 TBB 库未通过 arm64 签名验证，构建脚本从同一包经 Nikon 签名验证的发布示例中提取对应运行库。
- 在选项里断开 SDK 后，重启并改用独立显影即可。请保留仍在使用的本地适配器目录。

## 3. 智能蒙版和验证

安装脚本还会在原模型旁本地生成 `detr-selected.onnx`（约 164 MiB），原图和权重均无需上传。每次识别仍计算 100 个分类结果，只为可能入选的对象计算蒙版，恢复原始对象编号后检查候选完整性。缺少优化模型时仍可用原模型。

从「蒙版工具」点「识别照片对象」，选取人物、主体、天空等实际候选。默认 CPU。连续处理多张照片可以选择 Core ML，首次初始化可能较慢。切到 Core Image 后，识别使用该引擎的正向缩略图。旁文件和同目录的 NefKon Masks 需要一起保留。纯外部显影模式下请先切换到自动模式。

用有明显主体或风景的 NEF 副本验证保存重开和全尺寸 TIFF。第二次运行需先完成上面的测试配置注册。

```bash
export NEFKON_BENCH_NEF="/absolute/path/to/landscape.NEF"
cargo test --release --locked -p nefkon macos_smart_mask_round_trip -- --ignored --nocapture
NEFKON_BENCH_PROVIDER="$AI/app-settings/external-renderer.toml" cargo test --release --locked -p nefkon macos_smart_mask_round_trip -- --ignored --nocapture
"$AI/venv/bin/python" scripts/macos/check-smart-mask.py "$AI/smart-mask/detr-panoptic.onnx" /path/to/rgb/*.png
```


先看运行时可用的 provider（安装可用不代表图中实际运行在 GPU/ANE）：

```bash
AI="$HOME/Library/Application Support/NefKonAI/r38-test"
PY="$AI/venv/bin/python"
export NEFKON_AI_CONFIG="$AI/runtime.toml"
"$PY" scripts/check_ai_manifest.py --runtime-config "$NEFKON_AI_CONFIG" --probe-provider cpu
"$PY" scripts/check_ai_manifest.py --runtime-config "$NEFKON_AI_CONFIG" --probe-provider coreml
```

智能蒙版：在实际显影界面分别选 CPU 和 CoreML（若可用），使用同一照片进行首轮、会话热复用（换图后回到同图需区别结果缓存）、空闲后冷启动、快速切图取消；保存蒙版后重开、导出，检查旧任务不覆盖当前照片。记录按钮至可见蒙版耗时、照片/蒙版 SHA-256、错误、内存峰值；CoreML 不是 ANE 的证明。

去杂色：使用一份有授权的 Nikon Z30 NEF 复制件，分别测试模型 ID 0/1/2（RawNIND、Greycard、Nonlocal）：

```bash
RAW="/absolute/path/to/test-copy.NEF"
bash scripts/macos/check-ai-runtime.sh "$PY" "$RAW" cpu 0
bash scripts/macos/check-ai-runtime.sh "$PY" "$RAW" coreml 0
# 将最后一位改为 1 / 2，获得另外两种模型的同源对照。
```

实际 CoreML 图执行记录比 provider 名更重要；macOS 使用统一内存，不将其写为独显 VRAM。可另运行 `NEFKON_BENCH_NEF="$RAW" bash scripts/check-macos.sh` 进行原有平台构建、测试及包检查。读写与保存编辑建议始终使用复制照片目录。

本次 M4 实测覆盖原厂显影、蒙版和对象识别。去杂色的三种模型须分别验证，不能从智能蒙版的测试结果推断去杂色速度。
