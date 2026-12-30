# NefKon Windows AI 去杂色：2026-12-30 模型选型与验收

## 交付
- Windows EXE：`target/release/nefkon.exe`，本地已配置 `%LOCALAPPDATA%/NefKonAI/runtime.toml`。无需打开终端。AI 去杂色默认关闭，面板选择 Greycard v20（推荐）/RawNIND，0–100 强度。模型选择、强度作为非破坏性编辑数据保存；传统 RAW 降噪互斥，不修改原始 NEF；预览与导出使用同一模型和同一完整尺寸流程。模型缺失、不支持 RAW、错误哈希、CUDA 不可用均显示错误而非装作成功。当前验证限 Nikon Z30 RGGB。
- 运行时是独立本地 Python/ONNX Runtime CUDA，未将 GPL 模型或外部 GPL CLI 源码加入 Git、公共安装包或上传；仅配置本机。模型由原作者许可控制，需保留来源和许可证。本机两个模型是可复现的固定 SHA256，禁止静默替换。未验证 DirectML/其他硬件。
- 179 个 Core 单元测试通过，23 个忽略；额外真实 RawNIND、Greycard 两项全尺寸 GPU 渲染重复结果一致、原片哈希不变，通过。两个真实测试总27.33秒（含重复推理和传统显影），Windows release 构建通过。

## 真实模型与来源
- RawNIND UTNet2： https://github.com/trougnouf/rawnind_jddc （原始权重 GPL3/CC-BY4.0 双重许可；本地预先验证的 ONNX https://huggingface.co/pch/rawmakase-models/tree/main/rawnind-utnet2-bayer，模型 SHA256 5111f19a66a9377002e2ff4ca87de8e3303085b33e6dc11746e42ce811bf6cc1）。20.7MP 完整模型阶段代表性约1.76秒；稳定双网格。
- Greycard best v20: https://huggingface.co/jessolmstead/greycard-denoise/resolve/39bced6/denoise-v20.onnx （GPL3-or-later，20,297,204 bytes，SHA256 c20aed71a45b2a984570e09d8456c54ce8eff43a334b54c7ebb480c21518f9be）。外部原始 CLI https://github.com/agriggio/greycard-denoise-raw ，本次源码 SHA256 023c69ee1009cd3e1d40a39d7c8ef2d615d6bdc9353e7dac7711db12a53a50eb。本产品独立启动本地进程前验证两者，不复制第三方 GPL 源码到 NefKon；VST/噪声估计、自适应联合去马赛克+降噪；实测约6.2–6.9秒/张（噪声估计与模型阶段）。
- Okeinla 1.0/1.1： https://github.com/darktable-org/darktable-ai/blob/master/models/rawdenoise-okeinla/README.md 与 https://huggingface.co/AyedaOk/okeinla （GPL3-only）。负预测均值需依照官方 signed gain；1.1 作者 SHA 验证通过。全图 gain 复用旧模型流程严重色偏；八张双网格不同通道几乎全幅，最大浮点差达0.6645。逐块 gain/重叠校正前三张 PSNR 41.39、39.85、36.30 dB，第三张低于 RawNIND 38.09。故保留实验，不上线。作者最新版1.2仍使用1.1 Bayer 权重，另加线性 RGB 模型。
- 其他候选：Nonlocal MatchFilter MIT RAW→RAW https://github.com/MIA-UIB/nonlocal-matchfilter ，第三方 ONNX https://huggingface.co/sheldonxxxx/RapidRAW-Nonlocal-Denoise 须重新验证噪声图/解码与DML，未接入；DualDn https://github.com/OpenImagingLab/DualDn 非商业许可限制，YOND https://fenghansen.github.io/publication/YOND/ 部分加密模块，均未接入。未知更强商业模型不能据公开跑分冒充 Lightroom 对照。

## 同种子噪声 8 张 NIKON Z30 参照实验
低感 NEF 的原始解码开发结果是参照，对 RAW 副本内存注入可复验 signal-dependent 合成噪声。每张原始哈希、种子和模型哈希记录，参考与控制图片逐像素一致；无原片写入。指标在16位TIFF实际已编码 sRGB 上计算，强边缘幅值比1为参照，色度残差为平坦候选横向参考梯度下的R−B误差。此实验仅说明模拟噪声泛化，不是实际高感低感配对、更不是 Lightroom 对照。中位数如下：

| 方法 | PSNR dB ↑ | 强边缘幅值比（趋近1） | 边缘 RMSE ↓ | 平坦区色度 RMSE ↓ |
|---|---:|---:|---:|---:|
| 传统RAW50 | 33.38048 | 0.75985 | 0.02111 | 0.03308 |
| RawNIND | 39.12775 | 0.44346 | 0.02021 | 0.01613 |
| Greycard | 39.87882 | 0.48918 | 0.01828 | 0.01504 |
| Okeinla全局gain | 24.60430 | 0.47784 | 0.01924 | 0.03100 |

Greycard v20 的 PSNR 每张均比 RawNIND 高0.29–1.43dB；每张边缘幅值比更接近参照，平坦色度误差也更低。因此推荐 Greycard v20 作为当前小样本优胜者，不宣传已达商业标准。较强降噪仍有细纹损失，建议看100%和具体照片决定强度。

## 真实公开 ISO6400 夜景
源 https://www.dkamera.de/testbericht/nikon-z-30/beispielaufnahmen.html ，公开下载 NEF 06，ISO6400/1/25s/F5.6。SHA256 44158af88690593c5f05d221e2fbf8bf18fa0af03bd2b3eb91812143da586ab5，三种模型在RTX4060上均完成。100%裁剪显示原始彩噪明显，RawNIND较平滑，Greycard保留文字边缘但阴暗墙面仍有少量纹理/彩噪，Okeinla局部gain仍无法保证所有图一致。无真实配对低感参考，不能做PSNR或MTF真值比较。

- 对照：`target/Z30-HighISO-RawNIND/compare-100percent.png`；缩略全图 `compare-overview.jpg`。各模型16位TIFF在 `target/Z30-HighISO-RawNIND/`、`target/Z30-HighISO-Okeinla/`、`target/Z30-HighISO-Greycard/`。同一原片副本留在本地 `target/Adobe-Reference/inputs/`，不随Git发布。
- 合成质量表 `target/Z30-Greycard-Texture/quality.csv`、`target/Z30-Okeinla11-Signed/quality.csv`。`scripts/z30_quality.py` 可复验，`scripts/z30_greycard_lab.py` 外部 GPL CLI 哈希校验；勿分发第三方样片或模型。

## Lightroom / Adobe验收门槛（未通过）
本机 D:/Adobe 已安装 Lightroom Classic 14.4、Photoshop 26.8、Camera Raw 17.3.1。尝试以 Photoshop 打开公开真实高感 NEF 独立副本，进程存在但没有可访问窗口、CUA两次超时；未进行 Adobe 登录、安装或设置改动，不把本机模型效果冒充 Adobe 输出。隔离 Lightroom catalog 需要实际桌面窗口才能安全建立，不打开/覆盖用户既有目录。须下一次实际 UI 可用时建新 catalog，导入 `target/Adobe-Reference/inputs`，对同一 NEF 保存无 AI 与 AI Denoise 25/50/75/100 或残余色噪匹配，统一16位TIFF sRGB、原尺寸、无额外锐化、色彩曲线或缩放；分别比较同一渲染器开关差异，再做对齐和盲看纹理、暗部色噪、伪影、颜色稳定与耗时。补拍固定光线、脚架和焦距 ISO100/800/3200/6400/12800 的真实低高感成对RAW（至少人像/织物/文字/暗部等不同场景），不使用有运动/曝光不一致的样片做真值。发布“持平Lightroom”前必须达到相同残余色噪下纹理/边缘不逊、无额外色偏/瓦片接缝、重复试验且用户盲看验收。官方说明 https://helpx.adobe.com/lightroom-classic/desktop/process-and-develop-photos/enhance-details.html

## Windows GUI 复测
使用 `scripts/windows/check-ai-denoise.ps1` 在隔离副本和独立临时设置启动最终 Windows EXE，实际 UIA 渲染状态为 `RAW 显影 · 实验 Z 30 5600 × 3728 14 bit +0.00 EV [Greycard AI]`，AI 去杂色滑杆和两个模型选择均可见，原片及本地配方 ai_model=1 保留。未自动点击全部导出菜单，核心全尺寸导出测试另已通过。证据目录 `E:/Dev-tmp/Temp/NefKon-ai-fffc83d5fdd547f6912f5d57fe93a34c`。

## 2026-12-30 第二轮：开放模型质量、速度及显存评估

用户当前无法打开 Lightroom，因此改为开放模型对照；下列结果不宣称已经达到 Adobe 效果，也不是全世界所有开放模型穷举排名。

### 新模型和现场现象
- Nonlocal MatchFilter（MIT 上游权重/转换包）原论文 https://arxiv.org/html/2604.17453v1 ，项目 https://github.com/MIA-UIB/nonlocal-matchfilter ，已测试转换版 https://huggingface.co/sheldonxxxx/RapidRAW-Nonlocal-Denoise/resolve/af6bf36/onnx/model.onnx ，86,325,002 bytes，SHA256 ba788a97f247058ea03d14bbf2f289adc8f4666039f27d0d530e6f67d23dd73c。RGBG（R,G_R,B,G_B）四通道 RAW + 四通道信号相关噪声标准差图，packed 320，40 halo/core240，输出 RGBG 四通道 RAW，再经 NefKon PPG 原生去马赛克。实际 Windows CUDA ORT 1.22.0，禁图优化/TF32。外部参考噪声拟合文件来源 https://github.com/sheldonxxxx/RapidRAW/blob/main/denoise/rapidraw_denoise/noise.py ，本机单独文件改用二变量非负最小二乘解决 SciPy 不完整依赖，SHA256 ac5faab5f82c49dda9bd71a390e007a32e78fa8b92a0941a109816991b03ae12；不在 Git 内复制该外部代码，不随安装包分发。模型/代码路径分别为 runtime.toml `nonlocal_model` / `nonlocal_noise`。
- Okeinla 1.2 linear 官方 https://huggingface.co/AyedaOk/okeinla/resolve/main/onnx/model_linear.onnx ，117,167,539 bytes，SHA256 7c995403fe1791d70d8ddf7b13c345fa260fa4425e6e263abbafbe62de53e598，GPL3-only。按线性 Rec.2020 3×512×512 输入、浮点输出及全幅 signed gain，三张 Z30 合成样本 PSNR 25.69/25.36/22.32 dB，需约24–25秒/张；当前解码/模型合同组合未能胜过其它方案，不接入生产。未声称其网络本身必然差。
- 本机私有对照目录 `C:/Users/CyanCrane/NefKon-open-model-lab` 保存完整局部实验脚本、来源校验、公开配对数据和输出，模型及照片没有上传。

### 8张同源合成 Z30、相同控制/相同种子（PSNR/边缘/色噪不是人工盲评）
| 模型 | PSNR dB 中位 | 强边缘幅值比（1为参照） | 强边缘RMSE | 平坦色噪RMSE |
|---|---:|---:|---:|---:|
| RawNIND |39.12775|0.44346|0.02021|0.01613|
| Greycard v20 |39.87882|0.48918|0.01828|0.01504|
| Nonlocal |40.11340|0.49217|0.01820|0.01494|
| Greycard+15%独立亮度纹理 |39.60662|0.55221|0.01735|0.01524|

Nonlocal 在 8/8 张的 PSNR 比 Greycard 略高（约0.01–0.60 dB），但色噪非每张更低（3/8 张更低）；约30.6–31.4秒模型阶段，不是免费的质量增益。RawNIND 与 Greycard 25/50%双模型融合、独立色度交换、边缘/低频纹理恢复共11种变体已做同图测试；没有足够证据推荐双模型串联。Greycard 15%亮度恢复的边缘比0.489→0.552、边缘误差降低，PSNR牺牲约0.27dB、色噪略升，作为独立“亮度纹理恢复”滑杆保留，默认0以不更改历史配方。实验在反解 sRGB 的 TIFF 上测得，实际生产在色彩映射后原生线性域执行，差别来自编码裁切。Nonlocal 常规网格480像素边界跳变/邻近位置跳变比8张合成+1张真ISO6400在0.954–1.052间，无明显总体边界凸增；此统计不足以证明所有图像均无局部接缝。

### 一场真实成对公共 RAW（不是生产支持 Sony 的承诺）
数据 https://huggingface.co/datasets/AyedaOk/rawbench-dataset ，CC-BY-SA 4.0，AyedaOk RawBench, Scene_0001；Sony ILCE-7CM2 7008×4672，同场 ISO6400 1张和ISO100 3张，参考为3张线性均值，WB均为[1.5126953,1,2.890625]；实际高低感亮度并非完全相同，统一曝光对齐增益1.017405、候选±4px最佳平移(0,0)，粗采样亮度相关0.9137，同一公共输入上所有模型使用共同对齐，未逐模型优化；边缘切8px。训练集可能与 Okeinla 项目重叠，单场不是独立泛化或 Nikon 结论。
| 模型 | PSNR dB | 强边缘比 | 强边缘RMSE | 平坦色噪RMSE |
|---|---:|---:|---:|---:|
| RawNIND |44.3610|0.61930|0.01283|0.00832|
| Greycard |40.1719|0.76726|0.00979|0.01603|
| Nonlocal |44.7528|0.73723|0.01022|0.00835|
| Okeinla linear |35.4915|0.66720|0.01144|0.01253|

Nonlocal 是这组 Nikon 合成与 Sony 真实配对的综合高质量候选；RawNIND 在真实配对色噪略优且速度快，Greycard 在本组边缘恢复略优、但残余色噪更高，所以保留全部三档。真实公开 Nikon Z30 ISO6400 100%图 `target/Open-Denoise-Benchmark/Z30-ISO6400-four-models-100percent.png` 可直观检查：Nonlocal 边缘/砖纹相对清楚，Greycard 留下一些细粒色噪，RawNIND更平滑。该 Nikon 图无同场低感，不能直接测PSNR。

### 功能与资源
Windows 三档模型分别为 RawNIND 快速、Greycard v20 日常推荐、Nonlocal 高画质慢速；三者独立选择，不串联。AILocal runtime 按模型/外部代码 SHA256 校验，缺失/错误模型明确报错，CUDA不可用不无证据悄悄切换。详细纹理滑杆只补回亮度残差，不补色噪，0–100独立调节；历史配方默认0。源NEF只读。模型结果内存单槽缓存，key 为模型/请求 backend/资产路径和修改时间/准确的有效 RAW 样本及传感器标定，最多256MiB，切换图或模型即释放；不写磁盘缓存，`NEFKON_AI_CACHE=0` 可禁用。缓存透明复用，重启后重新推理；同图换强度和纹理不再重复跑ONNX。底层 Python worker仍不支持立即逐tile取消、没有通用DirectML路径，也未验证低显存设备。

同一真实 Nikon Z30 ISO6400（5568×3712、20.67MP），RTX 4060 Laptop 8188MiB；release Windows实际代码 `cargo build --release --locked -p nefkon-core --example ai-profile`，`target/release/examples/ai-profile.exe RAW MODEL_ID`。每模型单独启动进程（冷模型/冷应用进程，非冷操作系统磁盘缓存），首次全幅准备+渲染，原图同模型复用全幅，改变纹理15%复用2048预览及全幅，重复结果逐像素一致且原 RAW SHA256 不变。WDDM `GPU Process Memory / Dedicated Usage` 对本次 Python 子进程采样，`nvidia-smi` 全卡含其它进程；短任务采样可能低估瞬时峰值，nvidia-smi每进程返回N/A。

|模型|模型文件|首次全幅 s|复用全幅 s|复用纹理预览 s|复用纹理全幅 s|子进程专用显存采样峰 MiB|父/子峰值工作集 MiB|
|---|---:|---:|---:|---:|---:|---:|---:|
|RawNIND GPU|约31 MB|4.573|0.325|0.343|0.332|617（2个样本，低界）|898 / 92（子采样低界）|
|Greycard GPU|20.30 MB|9.182|0.336|0.348|0.309|3241（6个样本）|775 / 1112|
|Nonlocal GPU|86.33 MB|33.424|0.462|0.483|0.467|5897（15个样本）|927 / 1617|
|RawNIND CPU|同一权重|16.348|0.326|0.375|0.351|不使用CUDA|未采样|

全卡 GPU 开始时0MiB（独显空闲），RawNIND短采样全卡未捕获有效峰值；Greycard 3241、Nonlocal 5897 MiB 全卡采样峰。父/子进程 RAM 峰值在不同时间，不相加称为严格同时峰；独立工作集是操作系统物理内存统计，非专用显存。源推理的冷预览也需要全幅模型一致处理，未另外测冷预览；热预览实现为全幅相同AI数据的缩放，不是快速假降噪。CPU显式 `NEFKON_AI_CPU=1` 测试通过；不宣称其它CPU/核显/DirectML速度，也未验证低显存GPU，对6GB卡Nonlocal余量很少，对4GB卡建议RawNIND或CPU；Greycard约3.2GiB实测采样，需留给桌面其他应用余量。现有默认记录 ai_model=0 保留快速/兼容 RawNIND，界面标记Greycard为日常推荐。原有recipe显式保存的模型选择不被修改。所有 GPU 模型均为按需执行一条路线。

证据 `target/Open-Denoise-Benchmark/profile-summary.csv`、`profile-samples.csv`、各stdout log、CPU log、Nonlocal-quality.csv、composition.csv、nonlocal-seam.json、100%对比PNG。完整本地对照目录不进入Git。实际物理显存分配依赖ORT和工作负载，当前表格不是最低显存硬性需求。
Windows UI 复验：`scripts/windows/check-ai-denoise.ps1 -Model 2`（独立settings及RAW副本，长模型等待100秒）实际显示 `RAW 显影 · 实验 Z 30 5600 × 3728 14 bit +0.00 EV [Nonlocal AI]`，源文件哈希及副本不变、配方 `ai_model=2` 保留。证据 `E:/Dev-tmp/Temp/NefKon-ai-7825987bb2fb4777a1bc695606204624`。最终稳定Windows快照 `target/Open-Denoise-Benchmark/nefkon-windows-verified.exe`，SHA256 4b27d59db8500f4932d95eb5ec9935f97bc45236ee7e7c1e2d0e66f135e1f458，29,801,472 bytes；不包括模型/运行时，仍依赖本机已配置 runtime。

## 跨平台后端复验
详见 `docs/macos/AI_DENOISE_RUNTIME.md`、`scripts/ai_model_manifest.json`、`scripts/check_ai_manifest.py`、`scripts/ai_quality_gate.py`、`scripts/macos/check-ai-runtime.sh`。Windows共享backend三模型全幅运行成功；RawNIND CUDA/CPU开启ORT profile分别证明2700/2430请求EP节点事件，Windows不支持CoreML时明确报错而非fallback。181通过/0失败/23忽略。Mac离线，未改MacOS分支或生成新PKG。最新Windows裸EXE 29,837,312 bytes，SHA256 af05dcb8974971910e43e5ae2fe2627f78b0dfcbea56e3ae33f0f0b071845ed。本机正式旧Preview.17 Windows setup 9.89MB / portable 25.49MB；macOS预览17 PKG/APP ZIP约10.30MB；没有生成新安装包，不应拿裸EXE当安装包。全部三模型137.68MB、Windows当前额外运行时1.213GB（复用现有Python，未计Python），Mac同版本官方ORT wheel约34.3MB下载，Mac真实安装大小待测。按需配置，基础应用保持独立。

最新共享backend Windows GUI 隔离复验：`check-ai-denoise.ps1 -Model 1` 实际显示 `RAW 显影 · 实验 Z 30 5600 × 3728 14 bit +0.00 EV [Greycard AI]`，原始 RAW 与副本哈希及模型配方完整。证据 `E:/Dev-tmp/Temp/NefKon-ai-6176ab1696964de6bb96573466495b52`。此试验验证实际渲染状态，不把折叠面板的未展示控件当作已人工操作验证。Mac smoke script未在Mac运行，Windows端无Git Bash可验证shell语法。
