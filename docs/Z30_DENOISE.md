# Z30 去杂色实验

在仓库根目录运行。本工具保留离线比较；桌面新增独立 AI 去杂色入口，默认关闭且无模型依赖。用户界面中「去杂色」指 AI 联合去马赛克与降噪，「手动降噪」指显影后的独立调节。现有插值前的传统 RAW 降噪单独列出。

## 复现

使用 Python 3.12、NumPy、tifffile 和 onnxruntime-gpu。Windows 实测使用 ONNX Runtime 1.22.0、CUDA 12.4 和 cuDNN 9.5.1，所需 DLL 放入当前进程的 PATH。CPU 验证可安装 onnxruntime 并传入 --cpu。避免在同一个环境混装两种运行时。

模型为 Benoit Brummer 和 Christophe De Vleeschouwer 的 [RawNIND UTNet2](https://github.com/trougnouf/rawnind_jddc)，采用 [RAWmakase 发布的 Bayer ONNX 版本](https://huggingface.co/pch/rawmakase-models/tree/main/rawnind-utnet2-bayer)，见目录中的 LICENSE 和 NOTICE。仓库不打包权重。推理前检查 SHA-256，所有照片在本地处理。

```powershell
cargo build --release --locked -p nefkon-core --features denoise-lab --example z30-denoise
curl.exe -fL https://huggingface.co/pch/rawmakase-models/resolve/main/rawnind-utnet2-bayer/model_bayer.onnx -o target/model_bayer.onnx
$photos = @(Get-ChildItem samples -Filter *.NEF | ForEach-Object FullName)
$run = "target/z30-" + [guid]::NewGuid().ToString('N')
python scripts/z30_denoise.py target/model_bayer.onnx $run @photos --check-tiles
python scripts/z30_report.py $run @photos
```

每张照片使用唯一文件名，目录已存在时拒绝覆盖。12 位公开样片需单独追加到 $photos。打开输出目录中的 index.html，整份目录一起移动。每张约 0.6 GB，另留 1 GB 中间文件空间。不要把需要长期保留的结果放在 cargo clean 的清理范围内。

## 实验条件

- 仅支持裁剪后为 RGGB 的整数 Z30 文件。验证传感器有效区域和黑白电平，按 R、G1、G2、B 顺序打包，模型之前不应用白平衡。
- 每次输入 512 × 512 四通道，输出 1024 × 1024 相机 RGB。分色镜像延拓，默认重叠 384 像素，每块只保留中央 640 × 640。用整张图的 Bayer 加权平均匹配增益。--overlap 64 和 128 保留原余弦加权拼接方式以便回归。
- A 关闭，B 是传统 RAW 降噪 50，C 是模型全强度，D 是实验性去杂色 50。D 在校准后的线性 RGB 中恢复 30% 的普通显影亮度残差，在极暗处限制增益。该曲线尚未经过 Lightroom 标定。四组共用下游默认显影，未复现截图里的锐化 40。
- metrics.json 记录原片哈希、模型哈希和耗时。inference_s 为逐块 session.run 合计，restore_s 包含读入中间数据、分块、推理、拼接和增益匹配。comparison_s 包含两次 NEF 解码、四张 16 位 TIFF 和四张 8 位 PNG 写入，排除会话初始化、额外网格交叉验证和原片校验。
- checks.json 的 seam_ratio 是重叠中心线绿通道相邻像素差与邻近线的比值，仅用于排查异常。DSC_4356 暗区指标为 8 位等效尺度上 R−B 的横向差分标准差除以 √2，区域从 (2576,1750) 起 128 × 128。低值也可能来自细节损失，不能单独判定画质。

## 首轮结果

RTX 4060 Laptop GPU，11 张 Z30 NEF（10 张 14 位和 1 张 12 位，ISO 250 至 2000），每张 35 块。推理中位 0.81 秒，整个模型处理阶段中位 2.23 秒，生成整套对照中位 5.60 秒。另测一张 DSC_4356 的 64 像素重叠方案，24 块，模型处理 1.81 秒。两种重叠下全强度 TIFF 的通道平均绝对差约 0.038 个 8 位灰阶，个别像素最大差约 70，需继续检查局部极值。

尚未对比同源 Lightroom 成片。下一轮固定锐化和色彩条件，分开评价噪声抑制、纹理、偏色和接缝，增加真实高感照片和低感配对参考。

## 分块稳定性与高光复测

首轮记录对应旧版。原先有通道跨过线性 1.0 时，显影会直接切换到另一种颜色映射。修订版仅在实验的 C、D 组使用连续的高光过渡，保留超过 1 的亮度余量，逐渐向中性色靠近。D 组混入的亮度残差也使用这条曲线。A、B 继续保留桌面现有显影，可用来检查回归。高光饱和度因而会在组间变化，不能把高光差异全部归因于模型。

用同一可执行文件、模型和输入列表分别指定 --overlap 64 和 --overlap 128，输出到不同的空目录。然后运行

```powershell
python scripts/z30_stability.py $run64 $run128 target/stability.csv
```

检查两组源文件、权重、运行时、后端和尺寸是否一致，以及 A、B 控制组 TIFF 像素是否完全一致。mean 是全图各通道平均绝对差，peak 是最大通道绝对差。x、y 是从零开始的峰值坐标。pixels_gt_10 统计至少一个通道偏差大于 10 的像素，单位均按 16 位差值除以 257 折算。

同一张 DSC_4356 的去杂色 100，峰值由 69.74 降至 11.66，大于 10 的像素从 112 降至 1，平均绝对差从 0.03800 变为 0.03794。去杂色 50 对应峰值从 65.30 降到 11.84，超过 10 的像素数从 108 降到 1。主要改善在极值。修订后全部 11 张的去杂色 50 和 100 分别有 4 和 15 个像素超过 10，最大差 15.50，出现在 DSC_4387 的 (4790,2538)。这衡量的是分块稳定性，未测量真实颜色误差或 Lightroom 差距。

## 中央有效区与双网格测试

在 DSC_4387 的 (4790,2538) 处，原 64 像素重叠方案中一块的预测靠近右边界。把同一处移至模型输入中央，输出与这块的边缘预测不同。即使拼接权重连续，预测仍然会受边界上下文影响。

新默认方案从每块 1024 × 1024 输出的四周各舍弃 192 像素，保留 640 × 640，逐像素只写一次。保持 Bayer 相位和网格对齐，画幅四周按各采样平面独立镜像延拓。运行 python -B scripts/test_z30_tiles.py 可用模拟输出检查边缘无效值隔离、图像小于单块和末块不完整等情况。

--check-tiles 会用每边舍弃 224 像素的第二套网格重算，比较整幅增益校正后、颜色矩阵前的浮点 RGB。metrics.json 记录额外耗时 check_s、差值绝对值最大值 max_delta 和不相等通道值数 different_channels。选择 384 和 448 的依据来自 Z30 样片，其他模型或硬件需要再验证。

本机 CUDA 对 11 张 NEF 分别以 54 块与 70 块重建，共比较 682057728 个浮点通道值，最大绝对差为 0。默认网格单张推理时间中位数 1.15 秒，含分块、拼接与增益匹配的模型阶段中位数 1.91 秒。四组对比文件生成中位数 7.15 秒，不含第二套网格。此实验衡量分块稳定性，无法量化原始细节是否被过度平滑。

## 桌面接入（可选本地运行时）

在 Windows 通过 `scripts/windows/start-ai-denoise.ps1 -Python <python.exe> -Model <model_bayer.onnx> -Dependencies <可选依赖目录>` 启动（CPU 安装可加 `-Cpu`）。模型哈希固定，推理在本机且仅交换临时传感器数据；缺少模型、运行时或不支持相机时显示错误，不静默伪装成传统降噪。编辑面板「去杂色（AI / Z30）」0–100，与传统 RAW 降噪互斥，保存为独立的非破坏性 `ai_denoise` 调整，原片保持不变。预览和导出共用同一全尺寸推理管线。当前为 Z30 RGGB 14/12位实验模型，其他机型需单独验证。尚未标定 Lightroom 强度曲线。

2026-12-30：进一步评测及双模型接入见 [AI_DENOISE_MODEL_COMPARISON.md](AI_DENOISE_MODEL_COMPARISON.md)。Windows 可使用用户自己的本地 `NefKonAI/runtime.toml` 配置各运行时/模型路径，并按图保存模型选择。Greycard v20 的 8 张合成噪声对照优于 RawNIND，尚未完成 Lightroom 实际验收。

## 当前生产路径与跨平台复验
最新实际三模型、真实配对、显存/耗时和缓存结果见 [AI_DENOISE_MODEL_COMPARISON.md](AI_DENOISE_MODEL_COMPARISON.md)。Mac运行时、CoreML实际EP验证和SOTA回归门槛见 [macos/AI_DENOISE_RUNTIME.md](macos/AI_DENOISE_RUNTIME.md)。前文单RawNIND实验仍是历史记录，不代表现有三档默认/推荐模型和资源需求。
