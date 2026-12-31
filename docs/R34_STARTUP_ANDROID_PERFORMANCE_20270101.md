# NefKon r34 · WGPU 首开深度诊断、Android 性能与专项回归

2027-01-01。基线为 r33 (`49be0d9`)。本轮 Windows/macOS 产品渲染代码未更改；Windows 保留已验收的 r33 正式统一无 SDK 安装包，MacOS 继续沿用 r33 共享核心。本轮 Android 源码三个小步提交：`1ffb8b4`（图库索引）、`0669417`（默认配方）、`b251f47`（预览缓存键）。没有推送、生产签名或重新发布。

## 1. Windows 首开耗时的真实分段

为避免估测，在 detached worktree、单独复制的 eframe 0.33.3 / egui-wgpu 0.33.3 源码中加入一次性阶段记录（墙钟微秒及 Windows `GetProcessTimes` 的进程用户+内核 CPU 微秒）。通过同一个 NefKon 窗口启动入口运行；每次独立 settings-dir，使用复制 Z30 NEF（3张的本地目录）或空目录，依次记录窗口、adapter、device、管线、surface、首个 UI present、扫描、配方、首次 RAW 请求及其实时 Ready 后的第一个 present 返回。没有改变 WGPU 默认选择、原厂/独立显影行为或屏幕设置。首个 present 返回是渲染提交时点，不等于屏幕实际扫描输出。诊断程序没有进入正式包。

第一次诊断工具因其环境变量清除方式留下空字符串导致实例无法建立 surface，已经修正为进程环境项实际移除，排除该失败工具运行；之后真实默认 DX12 6次独立启动均通过。

| 阶段 | 3个真实 RAW 启动 + 3个空目录启动观测范围 |
|---|---:|
| DX12 初次适配器枚举（墙钟） | 1119–2131 ms |
| 枚举阶段进程 CPU 累计 | 391–531 ms |
| 第二次 `request_adapter` | 5–6 ms |
| `request_device` | 69–96 ms |
| render pipeline 编译 | 14–26 ms |
| app creator → before workspace（含字体/配置） | 9–13 ms |
| Workspace 构造 | 0.87–1.28 ms |
| 实验目录扫描 | 0.88–1.53 ms |
| 三张图配方记录读取（非空） | 0.84–1.40 ms |
| 首张元数据读取（非空） | 2.30–3.31 ms |
| 首个 RAW request → Ready（相机匹配） | 819–1106 ms |
| RAW Ready → 下一次 present 返回 | 4.71–5.60 ms |
| 第一个 UI present 返回 | 1418–2447 ms |
| 第一个完整 RAW present 返回（3次） | 2330 / 2453 / 3619 ms |

主要的等待不是 NefKon 侧边工具、字体、目录扫描或管线编译，而是首次 DX12 adapter 枚举/驱动初始化，以及随后真实 RAW 计算。进程 CPU 时间说明枚举阶段并非全部在用户态 CPU 上连续计算；不将剩余墙钟值直接解释成 GPU 实际运行时间。已安装 `wgpu-core 27.0.3` 的 `Instance::enumerate_adapters` 和 `Instance::request_adapter` 都会枚举 HAL；DX12 `wgpu-hal 27.0.4` 的 `Adapter::expose` 创建 D3D12 device 用来查询能力。实测第二次枚举/选择只需5–6ms，专门绕过这一环节收益不足以抵消自定义适配器选择的兼容性风险。此版本 `wgpu-types 27.0.1` 的 `PIPELINE_CACHE` 支持 Vulkan，明确未实现 DX12 / Metal；不能在当前后端靠持久管线缓存改善主要启动耗时。

### 同一 DX12 后端的适配器对照

真实交替5对，环境变量 `WGPU_POWER_PREF=low` 只在诊断子进程中使用，不改系统或默认软件配置。高性能正常选到 RTX 4060 Laptop GPU，低功耗选到 Intel Arc；均通过实际 RAWReady→present，测试源 SHA 不变。

| 适配器 | 首RAW present中位 | 观察最大 | 进程峰值工作集中位 |
|---|---:|---:|---:|
| 默认 RTX 4060 | 2323 ms | 3517 ms | 694.93 MiB |
| 低功耗 Intel Arc | 2226 ms | 2511 ms | 939.37 MiB |

本机5对样本中位约4.2%差异，Intel 峰值工作集约35.2%更高，此数据不是实际瓦数、整卡显存或电池续航。首次枚举依然约1.1s，未消除开销。继续保持默认 DX12/高性能策略，不以单机小样本或者默认改动牺牲未验证的兼容、1:1 纹理及多屏体验。

### 用户本地原厂 SDK 日常路径

利用用户已有明确授权的本地适配器，按正式 r33 `provider-import` 入口建立3套独立设置，使用 `--engine=auto` 及同一复制 NEF。原厂完成后以实际 UIA 文本确认三个渲染结果均为 `[local RGB16 worker]`，未修改正式 SDK 配置、运行时原件或照片。结果：app creator → before workspace 47.53–51.96ms（含接入读取、校验、字体等）；Workspace 0.91–1.03ms；独立 DX12 枚举1038–2087ms；原厂 request→Ready 2431–2673ms；首 RAW present 3891/3897/5149ms。因此不省略 SDK 指纹校验；它不是主要等待。此轮也不重新打包 proprietary SDK，不改用户既有的授权接入机制。

潜在下一步是让明确用户打开的本地 RAW 的候选准备与驱动初始化重叠，而不是盲目加载最近目录。现有 mac_ahead 机制对独立显影有来源 stamp、配方条件和过期请求约束；扩展首开必须保持同一 photo/mode/SDK/RAW去杂色/代际、跳过云占位/网络/未确认来源、严格限制准备缓存、取消失败不能发布旧帧。在未完成这些严格匹配与像素、冷启动/内存联合 A/B 前，本轮不引入这种 speculative 产品改动。系统引擎启动、纹理质量和正式安装包继续使用 r33。

## 2. Android 本轮已实现并测试的性能改进

| 模块 | 实际变更 | 独立 JVM 基准 |
|---|---|---|
| 图库 | 以不可变文件库存构建 `GalleryIndex`，Compose 按 inventory / effectivePair 重用；搜索、排序、评分及过滤仍实时读取；缓存名称排序键和拼接搜索文本，避免每次输入/评分重建 RAW/JPEG 配对与 lookup。12种排序、无效排序、Unicode ignoreCase、重复key last-wins、配对歧义和库存更新等与 r33 旧算法逐项相等。 | 50,000项输入（配对后25,000项），热索引10次交替中位普通列表18.1514→2.17475ms（−88.0%），搜索17.35735→2.91855ms（−83.2%）；完整 JVM 测试再次分别测20.77395→2.189ms、17.2151→3.47125ms，方向一致。 |
| 相册内存 | `Archive.shelf` 的同一批未编辑标记引用一份深层只读的默认 `Recipe`。默认所有非空列表及嵌套曲线列表冻结，编辑方法 copy-on-write；不合并实际已修改配方，不丢评级、标签、保护状态等。 | 50,000条同时保留的 JVM Mark 新旧逐条相等；旧50,000份互异默认 Recipe 引用，新只有1份（构造时2份）；至少1,000,000个嵌套状态对象→约24个构造、20个实际保留。真实曲线、局部点、修复和裁剪编辑未污染另一照片，mutable list 强制转换修改被拒绝。为结构性对象数量，不冒充手机实际 MB 或功耗。 |
| 预览缓存 | `proofRecipeDigest` 一次序列化求 SHA-256，按既有小写HEX形式直接编码；`proofFrame` 复用该摘要形成初始/锁内重查/实际来源的三个键。仍重新读取 source hash，保留照片标识、引擎模式与 generation；缓存命中/失效逻辑不变。摘要计算在存储 dispatcher 而非 UI 主线程。 | 200份实际配方、每份3个缓存键（600个）8轮交替中位25.40175→7.52775ms（−70.4%）；完整测试再次31.70605→9.711ms。所有 key 字节精确吻合原 `%02x` 编码，模式/来源/代际变化仍产生不同key。 |

以上基准为 JVM 算法/对象分配行为，不是物理Android的启动秒数、滑动帧率或续航。Android启动 `Studio.invalidateStage()` 目前会在首次 open 调用到懒加载的 JNI 原生库；存在按真实生命周期延后加载的待测机会，但原生 cache 是全进程共享，必须验证 Activity 重建、后台返回及并发；没有真机时不擅自跳过已有的清理逻辑。

Android完整 JVM 测试34项，32通过，0失败，2项实际文件往返fixture常规运行因缺输入按假设跳过；随后新建实际 Kotlin→Rust→Kotlin 文件往返，2个Kotlin fixture和1个Rust专项都通过，Android输出2983B，桌面输出4179B，验证原厂参数、曝光、裁剪、评分、标签、保护并保持源TOML哈希。Lint 0 errors / 25 warnings；APK签名校验、双ABI zipalign `-P 16` 和全部4个原生库的ELF LOAD `0x4000` 通过。ADB设备列表为空，当前无实际手机或平板，未声称实体设备安装、功耗或帧率通过。

## 3. 额外高价值默认忽略用例实际执行

本轮针对已有53个默认忽略测试选取可离线使用项目样片的12个 Rust 专项，全部通过，源样片复制哈希一致：

- 前后比较帧和直方图独立、保存配方不变；选择变动时导出仍使用冻结的原照片和原配方；实际5568×3712原尺寸保存/重开/导出；30轮每轮10次连续曝光请求最终图像正确。
- 源内容变化后旧 native prepared 失效；1/2/7/16像素条带流式解码逐像素对照；1和2线程的嵌套Rayon池；两张真实NEF与 Rawler 传感器原值一致；7类截断及并发多分辨率安全；传统 RAW 去杂色；NEF缩略图方向及尺寸。
- 30轮连续曝光的内部最终帧准备 p50=8.061ms、p95=8.738ms（测试中固定发送请求后等待帧，不是整窗交互或鼠标到屏幕延迟）；`profile_nef_subphases` 独立热缓存5轮总121.93–133.86ms（mmap约0.43–0.52ms、TIFF元数据0.13–0.17ms、准备12.79–13.84ms、stream decode 108.15–120.38ms）。计算部分是压缩NEF独立解码专项，不等同首开CameraMatched全流程。
- 额外3项真实RawNIND AI：首tile（1/54）取消；完整5568×3712 16位 TIFF 导出132,632,798B，6.305s；50%冷3.811s、70%热0.032s、30%热0.033s，确认为缓存路径。又单独启用ONNX节点归属profile复测全尺寸导出，2700个节点事件全部 CUDAExecutionProvider，7.469s（含profiling开销），未出现CPU节点事件。已验证既有模型权重哈希与测试源不变，单独AI测试配置，不写用户正式runtime.toml。

其余需真实Mac、实体手机交接、用户私有样本、实际打印/网络服务或穷举资源的测试未批量执行。macOS MacBook Air 当前仍离线；r33 已通过Apple Silicon all-targets交叉检查，共享核心未变，本轮没有新macOS二进制、Metal性能或实体耗电验证。

## 4. 交付物

- 最新 Android Debug APK：`artifacts/android/local/NefKon-1.3.2-r34-debug.apk`，58,250,729 B，SHA-256 `A16CD7A4F1EE5A276BBDBF37F0D72896817302801CAA9DE50B0E289009CDD28E`；`io.github.quentincrane.nefkon.debug` / versionCode 10，证书 SHA-256 `fe7016a65001fa77acb860417ccf85d4f3800fbe5acffd99038d102165fe72f6`。不是正式应用签名/升级包。
- Windows 当前正式本地包（未改代码、避免重复构建）：`artifacts/windows/Unified-r33/NefKon-1.0.0-windows-x64-setup.exe`，11,399,168 B，SHA-256 `82C4808EE7F42057A5B6E97DC5D9CA593724486CCC2344FA504B4869FD755171`，仍是现代界面、统一无SDK版本，不需要每次更新重新选SDK。
- 完整证据目录 `target/Open-Denoise-Benchmark/Performance-20270101-r34`。包含临时诊断源码补丁及instrumentation脚本、测量用PowerShell、诊断EXE SHA、16个基线/功耗对照原始trace、3个本地原厂启动trace、分段CSV、12项Rust/3项AI与额外CUDA节点profile、Android新旧性能/完整JVM XML、双向交接、包校验及清理记录。诊断版EXE和修改的第三方依赖副本不是正式交付物。

## 5. 清理与后续边界

本轮完成后，仅清理7个独立 `target/r34-*` 工作目录（诊断build/inputs/deps、专项temp、Android Cargo/Gradle、诊断worktree）。检查了每个绝对路径、子目录无重解析点、无运行中的可执行程序；临时worktree仅包含已保存的4项诊断改动（Cargo.lock、Cargo.toml、desktop main.rs/browser.rs）。已验证6份隔离RAW源文件与原样片SHA一致，并保留全量测试证据、实际构建与历史备份、原片、SDK原件及正式配置。删除7,190个文件项，逻辑大小2,714,375,291B；E盘可用141,329,752,064B→143,983,063,040B（131.624→134.095GiB），实际净释放2,653,310,976B（2.471GiB）。C盘仅小幅变动36,864B，无清理其他工具链或系统缓存。`cleanup-record.csv` 和 `cleanup-summary.json` 保存完整数据。

当前已知安全高收益的 Android 改进已验证交付，Windows 已把首开阶段定位清楚，暂无值得盲目修改的 WGPU 默认机制。继续等待物理 Mac/Android 联机可完成实体安装、Metal/Android帧时、跨设备实际传输及续航；若仍无实体设备，不重复构建相同的 Windows 或跨检查来制造进度，也不占用用户电脑进行无意义长时测试。
