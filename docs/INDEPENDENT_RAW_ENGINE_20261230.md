# NefKon 独立 RAW 显影兼容实现与验收（2026-12-30）

## 目标与边界

用 Rust 实现完整、可独立运行的 RAW 显影功能，并用同一原片和用户自行导出的公开软件可见结果逐项验证。NefKon 的接口不是 Nikon SDK ABI；本项目不包装、翻译或分发 Nikon SDK 二进制、专有源码、LUT、内部调试符号或协议限制的文档。以下矩阵来自公开 NX Studio 用户手册和现有 NefKon 自有实现，不把公开 UI 功能目录冒充 SDK 私有 API 清单。

- [尼康 SDK FAQ](https://sdk.nikonimaging.com/information/en/) 与 [申请流程](https://sdk.nikonimaging.com/apply/guide) 规定下载使用受协议约束。2026-12-30 只读核实的官方网站 NEF/NRW 类别现行日文协议标识 Image-SDK-JP-Web-01（2025-05-15）：第2条第3/4款禁止未经书面事先同意修改、逆向工程、反编译、反汇编和生成派生作品；第2条第5款另有 NEF 技术相关限制，第7条涉及保密及独立开发例外，第12/13条载明日本法及东京法院。未接受条款、未下载新 SDK、未核实所有历史实际许可。非商业或改写语言不自动解除合同约束。日本文化厅关于软件分析的[公开问答第12问](https://www.bunka.go.jp/seisaku/chosakuken/hokaisei/h30_hokaisei/pdf/r1406693_17.pdf#page=18)区分著作权限制例外与合同关系；上线前仍应确认法律、依赖许可与第三方权利。
- 原厂行为仅作为功能和效果验收方向。本轮算法基于早在本项目已有的 RAW 解码、每张照片自带内嵌 JPEG 的独立测量、原有色调/颜色/镜头估算；运行时完全没有原厂参考 TIFF。
- 编码值差异不是感知色差。照片拥有者自行创作的 TIFF 与其嵌入 ICC 仅在本地验收；不提交照片、原厂 ICC、SDK 或原厂资源。

## 正式实现

- `engine::Mode::CameraMatched`：首次选中同一 RAW 时从其内嵌预览推断机内色调，保持用户曝光 0 EV 的含义，原始 RAW 重新显影。
- 新模式通过已有 `Registry/Prepared` 接口参与预览、原尺寸与单独或批量导出。使用经完整文件哈希校验的至多 32 项测量缓存；原片变化不复用旧测量。
- 原独立色调模式保留。用户保存了显式机内观感估算时优先使用其配方。Windows 默认新模式，macOS 默认政策暂保持原样，尚未实机回归。当前已有配方格式不增加自动推断字段，加载时不自动编辑用户原片或配方；偏好中可保存模式，命令行可指定 `--engine=rust` / `--engine=camera`。
- r13 自动模式只使用色调和颜色，镜头偏移与色噪保留显式操作；r14 对可靠估算同时使用原片的径向/色噪基准。显示帧专门带实际有效参数，焦点和局部编辑坐标跟随实际几何，用户配方与 AI 请求身份独立。明确开启 AI 时自动色噪平滑不叠加。
- 开关关闭时，主动调节曝光的控件同时重新启用曝光组；单纯打开照片仍保持原有开关状态。

## 独立全流程功能覆盖矩阵

公开菜单来源：[调整分类](https://www.nikonimglib.com/nxstdo/onlinehelp/en/the_adjustments_tab_20.html)、[色彩风格工具](https://www.nikonimglib.com/nxstdo/onlinehelp/en/the_picture_controls_tool_22.html)、[白平衡](https://www.nikonimglib.com/nxstdo/onlinehelp/en/the_white_balance_tool_25.html)、[降噪](https://www.nikonimglib.com/nxstdo/onlinehelp/en/the_noise_reduction_tool_35.html)、[镜头校正](https://www.nikonimglib.com/nxstdo/onlinehelp/en/the_lens_corrections_tool_44.html)、[无损保存](https://www.nikonimglib.com/nxstdo/onlinehelp/en/save_76.html)。

| 范围 | NefKon 独立实现和证据 | 仍未完成的验收 |
|---|---|---|
| 原片读入、传感器尺寸、方向、位深、压缩 | `decode`, `decode::nef`, `render::bayer`；本地压缩样片与公开样片的真实解码已有记录 | 每机型每位深/压缩组合；特殊高效率压缩授权与支持 |
| 预览和保留原片 | `decode::preview`，原传感器重显影，原片哈希检查 | 低纹理、低分辨率及损坏预览的合理回退 |
| 拍摄时色调 | `calibration` 与自动引擎模式；双曝光和额外机型验收 | 非本地样片上与 NX Studio 的独立全尺寸参考 |
| 曝光与白平衡 | 浮点线上调整、EV、色温/色调、灰点和自动估计 | 固定照明色卡下所有档位、边界、灰点与不同机型误差 |
| 色彩风格及高级调节 | 现有标准/柔和/鲜艳/单色和多项独立细节控制；特定人像基础的鲜艳映射已有本地对照 | 完整相机模式/自定义风格/Flexible Color；不能把既有四个预设称为原厂所有 Picture Control |
| 动态范围、亮暗、去朦胧 | 独立亮度、对比度、局部明暗和高光恢复 | 逐档动态 D-Lighting 与高反差压缩；保持线性高光可恢复信息 |
| 色阶及曲线 | RGB/master 曲线、节点、黑白端点、独立样条与直方图 | 全部控制组合和越界/预设；专项色阶对比 |
| LCH/颜色混合与饱和度 | 现有 LCH 和色彩强化参数 | 每色相范围的独立选择模型和分级、互换矩阵 |
| 人像修整 | 现有肤色、柔化参数 | 肤色以外区域、不同肤色、亮度/色相范围；不可冒称真实原厂人像算法 |
| 降噪、锐化、颗粒 | 独立 Bayer/显示域及可选 AI 降噪、多尺度细节控制 | 各 ISO 原厂参考、亮度/色彩独立通道、边缘/天文模式 |
| 局部编辑 | 控制点、克隆补丁与非破坏性编辑 | 自动修复对应效果、全参数、边缘遮罩质量 |
| 构图 | 裁剪、旋转、透视与局部坐标映射；r14 自动几何与显示参数一致 | 大变形、不同方向和多种画幅跨行程的专门截图 |
| 镜头/相机缺陷修正 | 原片自估计径向、边角亮度及用户手动参数 | 轴向/横向色差、衍射、红眼、莫尔纹、除尘参考数据等逐项实现及验收 |
| SDR/HDR/HLG | 当前 SDR 管线 16 位；有类型检查 | 真正的宽色域 HDR、HLG 转换和高亮输出，不用 SDR 假装 |
| 多帧合成/像素移位 | 尚未完成完整 NEFX 独立工作流 | 运动、合成、真实图像格式支持与专利许可 |
| 元数据、缩略图 | `photo`、`decode`、`xmp`、`catalog` | 特定 MakerNote 版本及无效输入校验 |
| 显示色彩管理 | sRGB 16 位，明确目标 RGB ICC 转换 | 非 sRGB 显示实机校正、宽色域兼容 |
| 持久编辑和版本 | `recipe` 独立无损配方、撤销/重做、快照、导出 | 不承诺专有 Capture NX 历史完全对等 |
| 输出 | `output` JPEG/TIFF，ICC转换及元数据安全 | 全部官方支持格式、HEIF/HDR、跨平台实机 |
| 用户界面、原生平台 | 既有 Windows、macOS 界面、共享引擎 | r14 Mac ARM64/Intel 实机；不冒称所有硬件一致 |

## 验收方法

- 已有 10 张同场景 Z30 原片和 0/+1 EV 用户参考 TIFF；每次只复制 RAW，不复制配方，不从参考导出推断运行时参数。由同一程序在 `rust` 与 `camera` 模式分别以 -1/0/+1 EV 显影。
- `scripts/windows/check-camera-match.py` 使用真实目标 ICC 转换（不是仅为图像添加配置标签），核对 RGB16、方向、尺寸、压缩、配置哈希。计算逐通道绝对误差、每像素最大通道 P95 和本引擎相对自己 0 EV 的 +1 EV 响应差。-1 EV 缺少同档工坊参考，只验证亮度响应单调，不虚构误差。
- 额外真实样片使用独立相机自带 JPEG 比较，自动与显式同估算逐像素对照；分开报告无法可靠估算时回退，避免将同一场景校准看成所有相机跨场景泛化。
- `target/Open-Denoise-Benchmark/CameraMatch-20261230-r13` 及 `r14` 保存本机 CSV、汇总、实际截图和可执行版本 SHA。证据有私有照片，不进入公共仓库。
- 每轮发布检查：单元和整机验证，原始文件字节与配方不被默认读取修改，渲染模式一致、撤销和批量时相同，参考图必须在渲染后读取，不能混在输入库或模型资源内。只有项目自有代码及许可允许的依赖进入发布包。

## 已核实 r13 数字

10 张全尺寸 16 位原片、40 组 0/+1 EV 比对；另20组 -1 EV 响应，全部60次完成。未统一 ICC，以下是 0–65535 的编码值 MAE，不是感知色差。

- 平均 0 EV：8525.85 → 973.26（-88.6%）
- 平均 +1 EV：9576.17 → 1293.36（-86.5%）
- +1 相对本身 0 EV 的响应差：2026.41 → 619.87（-69.4%）
- DSC_4405 0 EV：8026.06 → 789.96；+1 EV：9308.14 → 1061.07。
- 全部20个照片/引擎的 -1/0/+1 平均亮度严格递增。原片和测试副本 SHA 全部不变、没有用户配方写入。
- Windows GPU 实际界面默认与原独立模式的 0.00 EV 截图均保存，未操作用户鼠标。r13 完整回归 377 通过、0失败、45项未跑；额外真实照片专项1项通过。
- r13 验收临时副本及 TIFF 已清理约8.36 GB，保留证据及独立可执行文件。

## r14 完整验收

r14 新版已编译与回归通过，实际曝光 UIA 证明原配方 `ev=0.10, disabled_groups=4` 的照片可主动调至 +1.00 EV，曝光组启用，隐式拟合未写入用户配方，原片/副本哈希不变。实际同 ICC 矩阵 60/60 完成。10 张 Z30、0/+1 EV 各两引擎，全部原寸 RGB16、LZW、方向与 ICC 一致；实际从 sRGB 转换到参考 ICC，非插入标签。原片校验不变，无 sidecar。另20次−1 EV只验证相对自身0/+1的亮度单调。

| 同ICC编码值误差 | 独立基线 | r14自动机内基准 | 降低 |
|---|---:|---:|---:|
| 平均 0 EV MAE | 8,521.32 | 712.51 | 91.64% |
| 平均 +1 EV MAE | 9,572.73 | 991.82 | 89.64% |
| +1 相对各自0EV的响应差 | 2,027.41 | 579.24 | 71.43% |
| 4405 0 EV MAE | 约8,022 | 664.02 | — |
| 4405 +1 EV MAE | 9,305.14 | 897.54 | — |

新增几何和色噪估算在4301改善明显（r13未统一ICC约2068，r14统一ICC约812，不把不同ICC的差值冒充严格同条件）；原尺寸仍有像素差，饱和高光单点误差较大。速度包含目标 ICC 转换、编码和并行测试争用，不可直接与 r13 的单独过程比较。

额外14张（12个公开样片、DKAMERA Z30 ISO6400、本地 DSC_4529）：全部自动16位显影成功；13张实际自动基准与显式同一估算输出逐像素完全一致。4529纹理不足，自动引擎正常回退无崩溃。用户原始照片SHA不变。附加验证不是工坊逐像素对照。
真实设置面板中双方向切换模式、保存、重启，渲染状态正确变化。r14 EXE 30,252,032B，SHA256 D3C065B10B41006DAA61FBC96433ADD9ACDC1BC739D7D66CC40A5CA3841CB4FA。

## r15 实现及验收

为低纹理样片添加严格色调-only回退：若可匹配纹理不足，仅当相同位置亮度相关至少0.97、暗部/亮度分散足够、独立保留区域误差下降至少40%且绝对误差低于1800时，接受色调调整；不启用自动几何、暗角或色噪。平滑渐变与不匹配图的合成单元测试通过；真实 DSC_4529 仍未获得可靠配对颜色，选择独立显影回退而非硬套拟合。

将机内基准与用户显式编辑分开，使调整前及旁路仍保留同一相机起步色调，独立模式可查看未校准 RAW。实拍 DSC_4405 曝光−1/0/+1/+2、显式同估算一致、基准旁路及手动覆盖专项通过。真实 Windows 比较界面截图左右均已渲染；左图为进入比较时的+1EV快照，不是0EV参考，故只作界面正常运转的证据。原片及原配方哈希保持不变。

鲜艳（Vivid）现有风格映射在十张同场景 Z30 的40次原尺寸 RGB16、同 ICC、同方向、LZW 矩阵实测；4张与更早本地鲜艳映射建模用图有重叠，不视为完整外部测试。十张0/+1EV均降低误差；源照片SHA全部不变，无sidecar写入。

| 鲜艳风格同ICC编码值 | 独立基线 | r15机内基准 | 降低 |
|---|---:|---:|---:|
| 平均0EV MAE | 6563.78 | 891.49 | 86.4% |
| 平均+1EV MAE | 8693.10 | 1203.62 | 86.2% |
| +1相对各自0EV响应误差 | 3896.66 | 716.68 | 81.6% |
| 4405 0EV MAE | 6224.26 | 875.73 | — |
| 4405 +1EV MAE | 8622.06 | 1052.04 | — |

实际 ICC 转换和编码包含在测时内：独立约3.30/3.32s、机内基准约4.87/4.60s（0/+1EV），可能受同期回归进程影响。上述仅同场景项目现有鲜艳风格效果，不代表所有 Picture Control、相机或光照条件。

新版 Windows EXE 全套 release 回归378通过、0失败、45项未执行；额外真实RAW专项1项通过。程序大小30,253,056B；本地文件 target/release/NefKon-CameraMatch-20261230-r15.exe；SHA256 7FB15CA8D3F81AB0DE897BC8E63438EDD075349DB6F8F4C006469B31503FFC6C。r15证据位于 target/Open-Denoise-Benchmark/CameraMatch-20261230-r15，鲜艳矩阵存入其 vivid 子目录。专属UI临时RAW/配方清理24,015,397B，矩阵临时目录也已由测试脚本清理。

普通风格跨版本回归：r14 与 r15 在 DSC_4405、DSC_4301 各0/+1EV共4组原尺寸输出逐像素完全相同，ICC与方向/位深/压缩标签一致，原片及测试副本哈希不变。证据 pt-r14-r15-parity.json；其余普通风格图的全矩阵为r14，不冒称已全部重跑。

本轮完成相机起步色调、曝光响应、几何/色噪保守匹配以及普通和鲜艳风格验收，不是整套尼康 SDK 完成，并未引入原厂二进制或译写私有函数。上方功能矩阵中的未覆盖项仍须独立实现和验证；没有新的非授权分发、提交或推送。

## r16/r17 独立风格与可选本地进程

独立风格注册表 `looks::LOOKS` 保留0–3旧ID，新增自然、人像、风景、平坦、丰富色调人像、平坦单色及深色调单色，合计11类；已有算法参数化、确实生成不同效果，不是尼康所有原厂模式的复制。动态范围增加关闭/低/标准/高/极高及自定义，仍使用原有连续配方值。新增核心测试确认11种效果不同、ICC转换前灰阶中性、原配方/旁路及5级强度保存恢复；Android共享配方读取范围同步，未验证Android构建。

另增加与独立Rust不耦合的[通用本地外部显影进程](LOCAL_EXTERNAL_RENDERER.md)。用户明确指定的研究工作区仍依赖原厂DLL/资源，属于Rust封装而非独立Rust像素引擎。本项目保持默认独立及无专有依赖；本机仅在明确配置时可使用外部已提供的程序。现阶段外部实际覆盖仅为SDR、as-shot和曝光，其他编辑参数回退或严格拒绝。真正完整的原厂模式、白平衡/灵活颜色/ADL及其他模块仍需逐项能力协商和真实验收，不能把这条本地路径冒称整套SDK重写或已获商业分发许可。直通原尺寸目标ICC已完成三张Z30两曝光逐像素匹配外部进程，详见该协议报告。

## r19 原厂控制的明确接入

通用协议v2新增可选命名WB、原厂Picture Control与ADL，配方中的原厂字段与独立风格/连续动态范围分开。外部实际读取当前RAW支持列表和范围、设置后读回，若不支持严格拒绝；Auto回退至明确标识的Rust近似。实际真实Z30 Vivid 0/+1EV与同ICC NX参考误差1.0614/1.0103，主项目导出与外部直接输出逐像素完全一致；WB、ADL、组合以及2项不支持/越界的自动回退均实测。不同机型、最新色彩系统、Flexible Color和其余高级原厂参数仍未完整验收；详见 [本地外部显影协议](LOCAL_EXTERNAL_RENDERER.md)。用户本地研发的桥接仍使用其原厂DLL/资源，本项目不随包发布及不保证第三方授权。

### r21 native advanced integration

Local optional worker now supports explicit latest/camera processing system,
Tint after explicit WB, seven ordinary Picture Control numeric parameters,
and Flexible Color base preset. See LOCAL_EXTERNAL_RENDERER.md for actual
range/readback, full-resolution 7-case matrix, Windows UI persistence and
remaining limitations. No independent algorithm equivalence claimed. Next:
actual Flexible Color mixer, grading and tone curve support; verified native
lens/detail correction, HDR and other RAW operations remain incomplete.

### r22 native Flexible Color integration

The 41 native SDK variables for six tone controls, eight-band H/C/L mixer,
three-zone H/C/L grading and shared blending/balance are reachable from the
local Rust bridge and persistent desktop recipe/UI. Actual sample ranges,
readback, pixel evidence and fallback are documented in LOCAL_EXTERNAL_RENDERER.md.
Custom curve boolean reads/writes but no exposed arbitrary curve point setter
was demonstrated; native curves, detail/lens corrections and HDR remain gaps.

### r23 native camera and detail integration

Added actual native traditional camera NR (not AI), dehaze, portrait balance,
and film grain. Fifteen local capability probes and four SDR HDR-switch
probes reveal model/format restrictions; skin, pixel shift, lens correction,
HDR/geometry and custom native curve nodes are not presented as finished.
See LOCAL_EXTERNAL_RENDERER.md for readback, deterministic and stochastic
acceptance and remaining gaps.
