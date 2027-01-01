# R35b · Windows / macOS 前三阶段验收（2027-01-01）

## 交付与版本

- 最终对应源码 1a68175adcf8d16de58d223c215c24aae41e95bf796e0b5797e45103028e2540；本地分支 codex/desktop-stage123-r35、MacOS。MacOS 从 ae4d8a2 快进。main 保持原有并发未提交改动，android 分支仍 ae4d8a2，本轮没有修改 Android 产品或 APK。
- Windows 唯一统一无SDK现代 WPF/NSIS 安装器：artifacts/windows/Unified-r35b/NefKon-1.0.0-windows-x64-setup.exe（11,443,712 B；SHA256 f47cd492be2ced4317e5d5e3834479681cd1e9b6f4e6126f1eb88af226b27c55）。
- 同版本便携 ZIP：artifacts/windows/Unified-r35b/NefKon-1.0.0-windows-x64-portable.zip（16,471,364 B；SHA256 b068bbb5e4eadf397e52fba673412aab220243e9c9261fbd6754777e91312077）。
- 对应源代码/第三方清单：同目录 corresponding-source，NefKon-windows-corresponding-source-candidate.zip 2,223,256 B；SHA256 9cb1e0a9a68963b64857432f23e8787547578f3f4c250626ca66bf54ab3b34e2，184 源文件、270 依赖，仍需发布前确认 rawler LGPL 义务。未推送、公开发布、生产签名。不包含 Nikon SDK、RAW、权重。当前安装器仍为无需SDK即可用，用户选择本地兼容适配器一次后升级保留。

## 阶段1：稳定、无损交接

- 新增传输照片中的“保留 NefKon 编辑记录与版本”。普通导入默认不变；无损模式复用核心安全 copy_photo，保持子目录、配方、具名版本、本地 XMP；不套用导入预设，不覆盖重名原片或记录，重复执行跳过。核心测试包含中断/续跑、同名冲突、孤立记录拒绝、默认路径。
- 最终 Windows GUI 独立设置实测 100 文件（40 NEF/60 JPEG，4 个真实项目种子复制为不同文件名、两个子目录），80 张各有配方/版本/本地 XMP；100 原片+240记录共340对 SHA256 相同。重试100全部跳过；默认导入不带配方；目标 RAW 在另一套隔离设置可实际打开。证据 retained-evidence/handoff-340-hashes.csv。
- 实际 r33→r35b 安装、两次升版、EXE和ZIP本地SDK接入、删除源ZIP、无效指纹/篡改runtime拒绝、恢复、普通卸载保留配置、安装包无SDK allowlist 全通过。用户日常安装、原片、全局注册表未改变。
- macOS Apple Silicon Rust workspace all-targets release cross-check 通过；但设备离线，尚未实际 AppKit ObjC bridge 原生构建/链接、APP/PKG、跨 OS 实际交接、Metal/内存性能或 Intel 架构验证。不能把Windows交接和交叉编译称为双端真机验收。

## 阶段2：RAW / AI / 色彩

本轮新增内置 Display P3、Adobe RGB (1998)，现有 sRGB 默认、自定义ICC和独立/本地原厂路径保持。内置ICC使用真实标准矩阵/TRC转换并嵌入同一稳定生成数据；队列保存其摘要，恢复时防止不同配置静默混用。已通过色卡 JPEG/TIFF往返、非法LUT拒绝、队列身份和真实Windows独立输出测试；两种内置RGB16 TIFF重开同色域再次导出逐像素一致。实际原厂SDK直出两种内置色域，5568×3712 RGB16与同一本地适配器直接目标ICC参考逐像素一致，ICC字节一致（P3 574 B，Adobe RGB 528 B）。不等于显示器ICC校色/软打样；当前显示仍以现有工作色域路径为准，逐显示器色彩管理和打印软打样不是本轮新增能力。

固定显影矩阵是对既有 CameraMatched 算法重新验收，不是此次新增算法或 Nikon SDK 翻译。11张本地Z30样片+既有公开ISO6400样片，12张各0/+1EV，独立 Rust/CameraMatched 两模式共48输出；使用同一Windows sRGB ICC与本地已授权SDK直接RGB16参考。全幅原片几何及SHA一致。数值为16位编码通道平均绝对误差与步长8采样的D65 ΔE76（非ΔE00），不把编码值当作色度学误差，非 Lightroom 测试。

| 数据 | Rust MAE 0/+1EV | CameraMatched MAE 0/+1EV | ΔE76均值 Rust→CameraMatched |
|---|---|---|---|
| 全12张 | 8251.60 / 9712.98 | 1360.19 / 1862.43 | 15.53→4.34 / 18.06→5.90 |
| 10张正常场景 | 8522.49 / 9573.37 | 712.63 / 992.02 | 15.00→2.65 / 16.63→3.64 |
| 高ISO6400 | — | 1572.68 / 2302.85 | 4.85 / 7.10（CameraMatched） |
| 低纹理DSC_4529 | — | 7623.32 / 10126.09 | 20.78 / 27.27（保守退回） |

全12张改善约83.5%/80.8%，含未能可靠校准的低纹理逆光场景；没有为单张样片放宽既有空间验证阈值或套用原厂参考训练。需另有独立真实色卡、多照明、配对ISO及Lightroom同源输出，方能进一步评价质量/分辨率/纹理；尚无 Lightroom 实机参考和全机型支持结论。矩阵与实际对照图见 baseline-color-matrix。

三款已有本地AI模型在当前桌面产品上使用实际高ISO RAW检查（独立局部配方、CUDA config、非严格同步资源benchmark）：RawNIND约3.576s、Greycard9.197s、Nonlocal36.773s。RawNIND实际54块进度、缓存调强度、关闭恢复与记忆强度、取消/缺模型重试；Greycard本地SDK环境快速切图取消旧任务、故障恢复、缓存调整、关闭回原厂路由；Nonlocal实际最终结果提交、关闭恢复，开启provider节点验证（不统计节点数）。原片/三模型权重SHA不变。已有不同轮次RTX4060 Laptop WDDM峰值约617/3241/5897MiB，不能冒充当前同条件复测，Nonlocal较高资源需求保留可选。Mac CoreML脚本请求MLProgram和ALL单元、验证请求provider节点；这不是实际ANE证明。旧macOS 11+兼容声明仍须在真实macOS环境核实MLProgram与ORT版本、CPU回退及低内存档。

## 阶段3：专业局部编辑、批处理与界面

- 新增局部控制点、克隆补丁共用创建/命中规则，修复原局部组禁用时新增克隆不自动启用。画布固定逻辑像素命中已有控制点及各克隆端点，拖动只改变显示草稿，松手一次提交；照片/几何/配方变化取消陈旧草稿；有结束/Esc、切图/视图状态清理与满8上限反馈。3项纯逻辑命中/几何/一次提交/取消测试通过。UIA实测：禁用→新增即生效、撤销/重做第一补丁、Esc和结束保持配方、8补丁限制、重启后8补丁不改配方字节、全尺寸P3 TIFF导出与同配方独立RGB16真实转换逐像素一致。未抢占并发用户桌面，物理鼠标拖动/失焦边界未执行，不冒称通过。
- 100目标实际选择性曝光套用，独立样片和受保护图保持，其他评级/颜色/旋转/饱和度不变；全部撤销、重新应用、完全落盘重启保留。102真实NEF（11种场景重复制作独立输入）全部导出2000px编号JPEG；实际序号0001–0102、102个输出SHA、全部源RAW及11个原始项目样片SHA验证不变。观察到套用与检查约1.231s，102 export约51.69s，非跨平台性能基准。
- 真实高级导出异常/重名保护、重启仅补失败项通过。另11张真实RAW，第一张完成后停止，重启仅补10项，已完成输出SHA/编号保持、源文件不变。旧式“批量导出与复制调整”按钮脚本未定位默认折叠入口，不算旧队列取消通过；当前实际高级队列停止/恢复完整通过。
- MacOS读取NSWorkspace系统减少动态效果并复用Windows节流与用户优先级；跨编译发现并修正native模块路径。Windows Settings、Film、Page实际动画截图12/6/9帧，四类设置、立即减少动画、设置重启及恢复默认通过。1280×720窗口的125%及150%实际界面回归通过：JPEG/TIFF、比较基准与直方图归属、胶片可恢复、SDK入口、Esc/显式取消、原厂灵活颜色三向分级。未穷尽所有屏幕比例、全部编辑组合、物理拖放及Mac真实动画。

## 最终测试、整理及剩余

- 最终精确构建 workspace release 430 passed / 0 failed / 53 default ignored；clippy workspace/all-targets release -D warnings 通过，Apple Silicon release all-targets cross-check通过（已有block future-incompatibility warning）。系统测试另列，无把忽略项算通过。
- 本次仅删除自己的可重建候选文件、隔离RAW/TIFF复制、编译缓存和已替换初版r35包：逻辑字节共20,726,034,069，Windows E盘可用125,322,215,424→142,180,519,936（实际增加16,858,304,512 B，即15.70GiB）；C盘53,834,158,080→53,895,417,856（净+61,259,776 B，即0.06GiB，删除逻辑约1.29GB但同时其他工作变化）。两盘差额不是简单逻辑文件大小，保留全部用户原片、SDK、r33及历史回退、其他agent和主工作区，不清理共享缓存。保留证据 target/Open-Denoise-Benchmark/Stage123-20270101-r35/retained-evidence、原始日志、package及SHA。暂不把未验Mac与显示器ICC、软打样、独立RAW极端场景质量、完整AI选择蒙版当作完成。