# AI 去杂色跨平台运行时与 SOTA 回归

## 当前状态

Windows 真实 RTX 4060 Laptop 上已验证 RawNIND / Greycard / Nonlocal；同图缓存、CPU RawNIND、全尺寸原片不变。主程序已有 macOS 原生 Metal 渲染基础；本轮把 AI 推理入口和配置共享化，未切换或改动 `MacOS` 分支，不产生未实测的 macOS 安装包。用户 MacBook Air 当时离线。Apple Silicon CoreML EP 是待实机验证路径，不是已承诺的 ANE/GPU 加速。

### 配置路径和后端

- Windows `%LOCALAPPDATA%/NefKonAI/runtime.toml`，默认 `cuda`（旧 `cpu=true` 和 `NEFKON_AI_CPU=1` 仍兼容）。
- macOS `~/Library/Application Support/NefKonAI/runtime.toml`，尚未验证前默认 `cpu`，可显式选择 `coreml`。
- Linux `$XDG_CONFIG_HOME/NefKonAI/runtime.toml` 或 `~/.config/NefKonAI/runtime.toml`，默认 CPU，未测试。
- 所有平台可用 `NEFKON_AI_CONFIG` 指定配置绝对路径，`NEFKON_AI_BACKEND=cpu|cuda|coreml` 明确覆写。不要配置不存在的 Python / 模型；缺资源、EP不支持、模型哈希不符均明确错误。AI关闭时不需要该运行时，因此基础应用可以独立启动。

Mac 示例（按实际文件绝对路径替换，不必一次下载全部模型）：

```toml
python = '/Users/your-name/.venvs/nefkon-ai/bin/python'
backend = 'cpu'
rawnind_model = '/Users/your-name/Library/Application Support/NefKonAI/models/rawnind.onnx'
greycard_model = '/Users/your-name/Library/Application Support/NefKonAI/models/greycard-v20.onnx'
greycard_code = '/Users/your-name/Library/Application Support/NefKonAI/models/greycard_denoise_raw.py'
nonlocal_model = '/Users/your-name/Library/Application Support/NefKonAI/models/nonlocal.onnx'
nonlocal_noise = '/Users/your-name/Library/Application Support/NefKonAI/models/nonlocal_noise.py'
```

建议 Python 3.11/3.12 独立 venv 与 NumPy + 官方 `onnxruntime==1.22.0`，与 Windows 本次验证版本对齐；该 Mac wheel 为 macOS 13+（https://pypi.org/project/onnxruntime/1.22.0/），因此不能把基础应用历史 macOS11+ 最低版本扩张为 AI 的最低版本。可根据硬件和版本升级进行新基线。Mac CoreML EP 官方说明 https://onnxruntime.ai/docs/execution-providers/CoreML-ExecutionProvider.html 。权重、CLI路径及许可证见 `scripts/ai_model_manifest.json`：模型/外部文件均从合法来源单独获得并按 SHA-256 验证；当前没有重新打包/发版/分发权重。Greycard GPL外部CLI和Nonlocal外部噪声拟合文件的校验值是当前本机验证版本；更新需先重新核验完整许可与回归。

### CoreML 验证

CoreML 路线使用 ORT CoreMLExecutionProvider / MLProgram，FP32要求，默认 `MLComputeUnits=ALL`；可用 `NEFKON_AI_COREML_UNITS=CPUAndGPU|CPUAndNeuralEngine|CPUOnly|ALL` 比较。可选 `NEFKON_AI_COREML_CACHE` 为用户指定的编译缓存目录（隔离模型SHA、ORT版本、系统和EP选项；不会自动清理，默认不创建）。实际CoreML节点和CPU分区须读取ORT profile，不接受仅available_providers的结果；若没有 CoreML 节点执行，明确报错，不做无声CPU或模型降级；芯片内实际ANE/GPU排程仍由CoreML负责，节点EP不是 GPU 单元证明。

在Mac连线且有合法本地授权 RAW 后：

```bash
bash scripts/macos/check-ai-runtime.sh /absolute/python3 /absolute/test.NEF cpu 0
bash scripts/macos/check-ai-runtime.sh /absolute/python3 /absolute/test.NEF coreml 0
bash scripts/macos/check-ai-runtime.sh /absolute/python3 /absolute/test.NEF coreml 1
bash scripts/macos/check-ai-runtime.sh /absolute/python3 /absolute/test.NEF coreml 2
```

运行 `scripts/check_ai_manifest.py` 校验所有已配置权重，输出 `last-provider.json` 最近一次实际推理的请求后端、注册provider、版本及节点profile统计。`NEFKON_AI_PROFILE=1` 可以对CUDA/CPU也产生节点统计；默认仅CoreML必须记录profile以减少开销。缓存命中不重新推理，不改写最近一次真实provider日志。此脚本已在Windows端写入，但没有实际Mac执行或编译。

Apple Silicon 统一内存不能把显存当固定独显显存；建议测进程RSS与系统内存压力、Metal推荐工作集 https://developer.apple.com/documentation/metal/mtldevice/recommendedmaxworkingsetsize，不能用Metal设备 allocated size冒充CoreML worker用量。现有单AI worker串行、模型输出单槽最多256MiB、可禁用 `NEFKON_AI_CACHE=0`；尚无系统memory-pressure自动撤销/任务取消机制。Greycard动态H/W CoreML可能需要固定tile派生 ONNX，Nonlocal复杂算子可能有CPU分区；派生权重需单独记录SHA、合同及性能，不能直接替换当前校验资产；原始权重与MAC CPU路径保持可复验。若CoreML图分区过碎、精度或性能低于CPU，请保留CPU作为诚实选项；未来原生CoreML转换或Rust ORT C API/Metal推理可评估，不在当前版本假装实现。

## SOTA维护策略

`scripts/ai_model_manifest.json` 固定稳定模型ID、版本/来源、权重和外部代码SHA、尺寸、输入输出域/CFA/噪声预处理、tile、许可、平台支持、测试结果。`scripts/check_ai_manifest.py` 检查该清单与生产代码一致、配置资产完整且provider已安装。`scripts/ai_quality_gate.py` 对已通过同源控制验证的质量CSV检查固定样本数、PSNR/色噪/边缘误差预算（默认PSNR增益0.1dB，残余色噪和边缘误差至多1%增加）；通过仅进入真实样片/资源与人工视觉评审，不能自动提升推荐档。现 Nonlocal 通过相对Greycard的合成初筛，但因成本高，保留质量慢速档。新的论文分数不直接等于NefKon效果。未来候选必须进行同一RAW同一渲染器、等色噪、100%纹理/肤色/夜景/高光/边缘/接缝、跨平台冷/热/P95与峰内存，实机验证后才改变推荐策略。

Windows 本轮共享后端实测 RawNIND CUDA profile 2700 个CUDA节点事件，CPU profile 2430 个CPU节点事件；两个后端均完整全幅、缓存逐像素相同、独立纹理有效、来源哈希不变。Greycard和Nonlocal同样通过共享CUDA后端实图与缓存校验（本次未开节点profiler以免引入开销；前一轮显存采样证明GPU实际工作）。Windows请求CoreML明确失败并列举已安装provider，没有静默CPU回退。181个核心测试通过、0失败、23个本地fixture/profiling忽略；release Windows构建成功。Mac目前仍需实机验证。
