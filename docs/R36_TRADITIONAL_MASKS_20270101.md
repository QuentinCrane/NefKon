# r36 传统蒙版验收（2027-01-01）

Windows 与 macOS 共享实现，源码构建点 `ba1806c`。Windows 已完成真实软件验证，Apple Silicon 全目标交叉编译通过，Mac 实机离线。Android 产品未改动。

- 蒙版列表：4 层、32 组件；笔刷/擦除、线性与径向渐变、色彩范围、亮度范围，添加/减去/相交和整层反选，逐层启用/停用，覆盖色及取色。
- 独立曝光、对比度、高光、阴影、色温、饱和度。笔刷透明度是单次遮罩透明度，不是 Adobe 累积流量/密度；传统蒙版保存于配方，不改 RAW。
- 使用真实 DSC_4301.NEF 隔离副本，正式构建 UIA 验证选区、取色、相交/反选、添加/擦除、两层独立启用、撤销/重做、重启配方。实际 5568×3712 RGB16 Display P3 TIFF 与独立配方渲染及 ICC 比对，改变像素 20,668,356；独立重算差异 0 像素；原片和副本哈希不变。物理鼠标拖画笔未执行，避免桌面并发；几何手势由自动测试覆盖。
- 局部 ROI（同一合成 RGB16 逐像素一致）p50：2048px 径向 1.173→0.338 ms，笔刷 1.145→0.230 ms；5568px 径向 7.111→0.377 ms，笔刷 6.515→1.505 ms。全图线性渐变基本不变（69.161→70.210 ms），不能当作实际全流程缩短比例。
- Windows workspace 445 通过、0 失败、54 默认忽略；额外执行 ROI benchmark 1 通过；Clippy -D warnings 通过。Mac arm64 all-targets 通过、尚未真机/新安装包。
- 隔离装机、两次升级、原厂SDK配置保留、异常指纹、卸载保留配置、原片不变均通过；统一安装包不带 SDK。

Windows 安装器 `artifacts/windows/Unified-r36/NefKon-1.0.0-windows-x64-setup.exe`，11,634,176B，SHA256 c2165f751f9c1842b7f7f0f9e59ae7467848ebac24bda53d05b6e62d283676ad。对应源码和许可清单位于同目录 `corresponding-source/`。保留 r35b 回退；没有推送 GitHub。智能对象识别是独立 r37 后续，不伪称 r36 包内包含 AI。

证据 `target/Open-Denoise-Benchmark/Masks-20270101-r36/`：`mask-ui-final.log`、`retained-ui/` 配方/导出哈希/对比信息、`workspace-final.log`、`clippy-final-retry.log`、`macos-final.log`、`mask-roi-benchmark.log`、`setup-system/system.log`、`source-kit.log`。