# NefKon r37b 智能蒙版 · Windows/macOS 验收（2027-01-01）

## 交付与直接体验

- Windows 当前统一无 SDK 安装包：`artifacts/windows/Unified-r37b/NefKon-1.0.0-windows-x64-setup.exe`，11,827,200 B，SHA256 `8605caec1a143eb7a6c37c1f22d562435578e4aa79fb717e9029257eb1c93e2c`。便携 ZIP 17,084,805 B，SHA256 `5e427cdb86ad9a20d54eb71d4829e700b2f57d4f4e76484e9b90b85ed4b810db`；对应源码/许可在同目录 `corresponding-source/`。现代 WPF 安装器、两次升级保留本地 SDK 配置、卸载保留 SDK 配置均真实验证。保留 r35b/r36 回退，不包含 SDK 或模型，也未推送 GitHub/生产签名。
- 本机已经设置且实际验证可自动发现模型：`C:\Users\CyanCrane\AppData\Local\NefKonAI\smart-mask\detr-panoptic.onnx`，172,282,717 B（约 164.3 MiB），SHA256 `f41a80cd659d1ae2e4981f2423955d983d28657d747e965ddc980b7768042de1`；原片不上传。复用当前 `NefKonAI/runtime.toml` 本地 Python/ORT 环境，无需重新安装，CPU 和 CUDA 都已实际运行。模型来源说明与文件放在同一目录。新电脑的步骤见 `docs/SMART_MASK_USER_GUIDE.md`，界面内有固定模型下载链接及本地 ONNX 选择入口。
- 使用：显影 → 搜索「蒙版」/蒙版工具 → AI 对象识别 → CPU 或 CUDA → 识别照片对象 → 选择人物、主体、风景类别或具体对象，然后调独立曝光等参数。可以把识别选区与手工蒙版相加、减去、相交，或反选；重开、导出不需要模型。

## 功能与范围

r36 已完成四层/32组件的传统蒙版：线性/径向渐变、笔刷/擦除、色彩/亮度范围；透明度、羽化、选区覆盖色、取色、逐层反选/启停、局部曝光/对比/高光/阴影/色温/饱和度，以及非破坏性撤销重做。r37 在同一引擎增加本地 DETR Panoptic 实例分割：整个人、已识别物体实例、天空、树木、草地、水体、山等实际模型类别；支持所有人物、全部识别主体、实际类别分组及每个实例。主体反选是主体选区补集，未识别像素不冒充语义背景。独立皮肤/脸/发丝/眼睛、更精细 AI 边缘和任意点框提示分割未实现；可使用笔刷修正模型边界。

模型使用 Meta DETR ResNet-50 Panoptic Apache-2.0 上游与固定 Xenova/Hugging Face ONNX 转换版，来源和 SHA 见指南，没有将权重塞进安装包。BiRefNet Tiny 原型在本机 CPU 高内存/CUDA arena 失败，不作为默认模型；研究记录保留。模型为实测候选，未声称达到 Lightroom 同源精度或所有风景都能识别。

## Windows 实测（真正软件入口）

- r37b 正式二进制默认发现本机模型，CPU 真人 RAW DSC_4345.NEF 与 CC0 湖草照片均成功；前者 UI 报告推理 940 ms / worker 总 1.8 s，后者 1537 ms / worker 总 2.5 s。r37 前一正式二进制同一算法 CUDA UI 推理 402/377 ms，worker 总 1.4/1.4 s。总耗时对应本地 AI worker，非从鼠标点击含 RAW 解码到结束的全链路基准。独立四张样片 CPU 总 2.28–2.63 s，RSS1.45–1.58 GiB；CUDA 总 1.41–2.12 s、RSS约0.9 GiB、929 GPU 节点+371 CPU 节点、整卡峰2087 MiB（不等于进程精确VRAM）。20 个 CPU/CUDA alpha 实例类别对应，非零 IoU ≥0.99996378，边缘极少差异，不声称逐字节全相同。
- 公开 CC0 多人照片返回四个独立有效 人物实例，互不重叠、并集52.32%。合成空白图未检出人物/物件/天空，但误判墙面，因此不能把模型当成完美语义识别；UI只显示实际候选。
- 实际 UI 选择 RAW 人物蒙版，验证 alpha/原片/model SHA、局部EV、线性相交、撤销重做、模型无效情况下重启，原片及副本 SHA 不变。RAW EXIF8 正向竖片 3712×5568，GUI 全分辨率 RGB16 Display P3 TIFF 与独立 CLI 配方重算 ICC及像素完全一致（差0）。湖草识别天空/树/草/水，实际天空与水域分别加入独立层、调整、保存与重启。
- 点击取消实际不落盘、不生成选择资产。快速切换照片的 UIA 实机：A 识别已开始后切到 B（切换调用 1 ms，非渲染耗时），没有出现 A 的陈旧人物候选或资产，B 的天空只持久化到 B；两个原片副本 SHA 保持。
- 实际「文件 → 导入照片 → 保留 NefKon 编辑记录和版本」交接原片、配方、alpha 共3文件 SHA 完全一致。无模型重开及跨路径重新导出 SHA 一致。缺失/篡改/同名不同原片全部明确失败，不写错误导出；实际 UI 显示「智能蒙版资产不可用；当前仅显示内嵌预览」。跨不同照片批量复制禁止复制绑定源照片的 AI raster，可单独同步非局部字段后重新识别。真实 EXIF8 原片旋转90°+裁剪得到4176×2320，RGB16/tifffile 逐像素一致；去掉蒙版与正常蒙版的同等输出SHA不同，证明资产确实参与显影。
- 原厂可选 SDK 真实 hybrid `local RGB16 + Rust raster`，输出 3712×5568 RGB16 Display P3 ICC 574B；严格原厂模式拒绝独立蒙版（不假装支持）。
- 最终 workspace 454 通过、0失败、54默认忽略；Clippy `-D warnings` 通过，macOS arm64 全目标交叉编译通过（既有 block 依赖 future-incompatibility 警告）。Mac 实机离线，未提供新 APP/PKG 或真实 CoreML 性能/验证；Android 产品代码未改动。物理鼠标拖动未操作，避免抢占用户桌面；传统手势几何测试与真实界面可访问操作分开。

## 模型、资产及证据

智能蒙版资产位于照片旁 `NefKon Masks`，内容地址校验加原片 SHA 绑定，每张照片的局部图像数据独立存储；候选由后台任务生成、取消/过期保护，只有用户选择才写入。已保存的对象名称通过后台一次验证与缓存，界面刷新不反复读取图像/计算原片哈希。

证据：`target/Open-Denoise-Benchmark/SmartMasks-20270101-r37/` 的 `ui-r37b-default-cpu.log`、`ui-final-cuda.log`、`smart-switch-ui.log`、`handoff.log`、`assets-r37b.log`、`retained-stage/`（配方/真实 alpha/结果/输出 SHA）、`native-mask.log`、`missing-ui-controls.txt`、`setup-system-r37b/system.log`、`workspace-r37b.log`、`clippy-r37b-retry.log`、`macos-r37b.log`、`build-provenance-r37b.json`。模型独立实验证据在 `target/r37-detr-research/DETR-RESEARCH.md` 和 `DETR-EXTRA-PEOPLE-BLANK.md`，BiRefNet 原型记录 `target/r36-ai-research/`。

## 目录与回退

正式构建提交 `2db27fe`，Windows 桌面源码分支 `codex/desktop-ai-masks-r37`，保留 r35b/r36 独立历史。原先 main 工作区存在另一个 Android/README 开发任务，未合并/覆盖其未提交工作。macOS 本地分支更新至本轮共享源码，仍未向远端推送。r37初版仅用于验证，已清除其旧包而保留最终 r37b 和 r35b/r36 稳定包、对应源码、真实证据以及用户现有SDK/AI模型。r36 本次清理 E 盘实测返还2.051 GiB；r37b本次 E 盘清理6.049 GiB（逻辑文件6.203 GiB），合计两次测量8.100 GiB，不是整个磁盘当前净空间变化；清理后 E 盘约130.11 GiB，C 盘保留新模型约164.3 MiB用于实际体验。删除的是自有临时照片副本、可复建 target、旧验证包、重复测试模型；不删除原片、正式包、SDK或用户文件。具体清单/前后磁盘字节见各自 `cleanup-files.csv`、`cleanup-disk.csv`。