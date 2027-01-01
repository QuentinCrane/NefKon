# r43 — Lightroom 工作流与工坊式真正分离

## 自主审查与优先级
| 优先级 | 发现 | 改善 |
|---|---|---|
| P0 | 样式切换与 RAW 引擎易混淆；AI 运行时误显示未勾选，强度不能用于稳妥验收 | 设置页唯一组织选择；独立模型计算状态；初次完成后才开放强度，取消与失败重试 |
| P1 | r42 两种工具组织实机视觉过度接近 | 工坊保留分类、常用/全部工具、双行；LR 固定摄影面板顺序、紧凑单行数值、简洁裁切/润饰/蒙版条、元数据入口收纳 |
| P1 | 细节原有画布覆盖对比，缺少 Detail 面板真实细节小窗 | 真实纹理 1:1、按选择请求原尺寸、拖移、画面选点，以及 AI 前后同区比较；保留原有画布对比 |
| P1 | 去杂色单独堆在顶部，与传统降噪的状态难读 | AI 命令位于细节，勾选→真实计算进度→完成→强度，手动降噪/锐化独立展开 |
| P1 | 曲线通道切换难发现、直方图缺拍摄信息和端点线索 | 可见通道色点、基准对角线、实测预览域端点、ISO/焦距/光圈/快门 |
| P1 | SDK 与独立颜色工具语义混杂 | SDK 基础调整折叠为独立组；LR Basic保留独立参数，额外亮度保留，颗粒另归效果 |
| Polish | 工具名称与状态难扫 | 保留本项目独立原生标题栏、清晰数字、可用焦点和双击复位，窄窗降级；不更改原片与其他引擎 |

## Adobe 官方参考
- [Develop module workspace and panels](https://helpx.adobe.com/lightroom-classic/desktop/process-and-develop-photos/develop-module-tools.html)：基础、曲线、色彩、细节、光学及效果，面板和工具条。
- [Enhance fine details in raw images](https://helpx.adobe.com/lightroom-classic/desktop/process-and-develop-photos/enhance-details.html)：新版 Detail 中的非破坏去杂色与较旧 Enhance/DNG 流程区分。
- [Retouch photos](https://helpx.adobe.com/lightroom-classic/desktop/process-and-develop-photos/retouch-photos.html)：Detail 的可拖动 1:1 图像预览及真实噪声/细节检查。
- [Tone and color](https://helpx.adobe.com/lightroom-classic/desktop/process-and-develop-photos/image-tone-color.html)：曲线与颜色调节、亮部/中间调/阴影分级。
- [Masking](https://helpx.adobe.com/lightroom-classic/desktop/process-and-develop-photos/masking.html)：蒙版工作流，保持已有手动/AI蒙版与局部对比能力。

不把 Adobe 官方示意图当本地LR实测，不承诺独立算法与 Lightroom 完全等价。原厂能力依赖用户合法接入的 SDK，独立引擎不假造原厂八色混色/三向分级。当前直方图端值是显示域通道统计，不代表RAW饱和率。真实原始尺寸1:1需要显示完整纹理；若预览低分辨率，明确标识当前预览纹理，不假装原片分辨率。未启用AI时不执行推理；前后比较只渲染关闭AI的基准，拖拽/选点只裁剪纹理。传统降噪仍可独立调整。

## 尺寸与实机验收记录
- Adobe 官方 [Detail 实际截图](https://helpx.adobe.com/ph_fil/lightroom-classic/how-to/sharpen-blurry-photo.html) 的1200×451教学图有效应用宽约725px、右侧栏宽约112px、详情图约72px方形，详情图/侧栏宽约64%。这是旧版官方截图而非当前版本实机截图。新版采用约66%的居中方形，最大200逻辑点；并排等尺寸，LR默认检查器约22%工作区（考虑现代文字尺寸和中文标签，266–330pt默认范围，支持拖动调整）。普通LR滑杆固定三列、22pt行高、宽度不足210pt自动堆叠，紧凑侧栏同样尽量保持单行；工坊继续使用两行。矩阵覆盖48–520pt采样框、1–2.5有效DPI、7种大小和两种对比模式，另有不同栏宽和长中文标签对齐测试。设置页独立9种尺寸/系统与应用倍率覆盖。
- Apple Silicon M4独立QA窗口，Z30 ISO1800复制样本：实际Detail面板小窗、开关、取消按钮及0/54→54/54真实进度；CoreML RawNIND 首次完整3.347s，成功后出现强度50；方向键到51记录约105ms Cached（仅缓存混合，无再次模型推理）；关闭回独立sRGB，强度消失；前后并排真实同位置视觉对比、点击画面检视点由胸部移至头部，主画布保持19%。源 RAW SHA256核验不变。测试阶段截图和日志在 target/r43-ui；随后视觉迭代修正方窗比例、固定列、保持处理中旧帧来避免位置跳跃。
- AI失败后，即使没有Ready预览，仍可重试或关闭，真实点击回归覆盖。细节前图缓存拥有独立代际，不写配方，切图/闭合释放；重复切换无需模型推理。
- 正常应用、SDK、AI及各种照片格式不是 Lightroom 像素等价或全部参数的算法复刻。物理Windows DPI与实体触控板手势未由本轮Mac测试覆盖。
