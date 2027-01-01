# r38 Apple Silicon 真机测试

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

若使用 Python 3.11，将 python3.12 改为 python3.11。模型直接从原始发布者固定版本获取，本地一并校验大小、SHA-256；再次运行自动跳过已验证文件。文件不会进入 Git。四个模型权重合计 309,962,009 字节（约 295.6 MiB），另有两个独立降噪辅助代码。配置与本地 venv 位于 `~/Library/Application Support/NefKonAI/r38-test`，启动脚本使用独立 app-settings，不改正常使用的 NefKon 配置。可用 `--root` 改位置，并在启动时设置 `NEFKON_R38_TEST_ROOT` 为相同目录。

| 能力 | 权重 | 许可来源 |
|---|---:|---|
| 人物/主体/风景智能蒙版 | DETR Panoptic FP32 172,282,717B | Meta Apache-2.0 原模型，Xenova 固定 ONNX 转换 |
| 快速去杂色 | RawNIND 31,057,086B | [CC-BY-4.0](https://huggingface.co/pch/rawmakase-models/blob/b30064fadff9b0fcd86efbd547e5a7de7d188459/rawnind-utnet2-bayer/LICENSE) |
| 均衡去杂色 | Greycard 20,297,204B | GPL-3.0，其外部代码 GPL-3.0-or-later |
| 高质量去杂色 | Nonlocal 86,325,002B | MIT 权重；独立估算源码按其上游许可取得，本地转换为已验证的 NumPy NNLS 实现 |

固定下载源、权重与代码 SHA-256 在 [r38-ai-assets.json](../../scripts/macos/r38-ai-assets.json)。原始模型权重、专有 SDK 都不随公开仓库二次分发；每台设备从各自来源取得所需文件。Python、ORT 运行时依赖从公开包源下载安装，不复制 Windows Python/CUDA 环境。

## 2. Nikon SDK 在 Mac 上的区别

NefKon 现有 Nikon 外部原厂桥接实际验证的是 Windows 的 x64 EXE/DLL、PE 版本与文件指纹，不能作为 macOS 的 dylib 或本机可执行程序使用。Mac 上可以立即测试独立 Rust、Apple Core Image（系统 RAW 支持）以及 AI 的 CPU/CoreML 路径。若确需尼康原厂 SDK，请在 [Nikon 官方 SDK 申请入口](https://sdk.nikonimaging.com/apply/selectcategory) 选择 NEF/NRW RAW image 类别并按平台对应授权获取；本分支尚未提供经过验证的 macOS Nikon 原厂适配器，不用 Windows SDK 假装支持，也不将专有 DLL 或资源上传至公开 GitHub。

已有授权 SDK 压缩包的开发者可直接保留官方原包 `S-SDKNEF-001BF-ALLIN.zip`（264,195,000B；SHA-256 `01b07712283e28e6fd1b5d09036e79b56776623d957a319fc67dc9650fabe4e2`）。对本地该包的只读检查表明，Mac 版 release `Image SDK/Library/Mac/Sample/Lib/release/libImgSDK.dylib` 和 MiniSDK 都包含 arm64 与 x86_64 两种 Mach-O 架构。可在目标机对官方包先做 `shasum -a 256`，解压后 `lipo -archs` 核实架构，并检查官方 Sample Xcode 工程。此处仅说明可用的原厂开发素材，不代表 NefKon 已实现 Mac 原厂显影。

## 3. 验证 AI 后端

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

r38 目前在 Windows 实机和 Mac ARM64 交叉检查已验证；以上真机 Mac 脚本仍需在目标机上执行验收，不能依据 Windows 推理速度承诺 Mac 性能。
