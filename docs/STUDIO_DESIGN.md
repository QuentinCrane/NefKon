# NefKon Studio：独立摄影组件系统（2026-12-24）

下文记录早期 Studio 外观。最新版本默认使用[工坊布局](WORKSPACES.md)，原 Studio 通过 `--ui=studio` 保留。

## 目标与来源
保持 NX Studio 1.11.0 工作区的操作对象和主要工作流，改善控件质感、筛选效率和独立编辑可访问性，不复制商标、图标素材、原厂软件代码或专有算法。以下均为公开官方说明：
- Lightroom Classic [Develop Module](https://helpx.adobe.com/lightroom-classic/desktop/process-and-develop-photos/develop-module-tools.html) / [操作快捷键](https://helpx.adobe.com/lightroom-classic/desktop/introduction-to-lightroom-classic/keyboard-shortcuts.html)：单项滑块与组复位、面板聚焦，降低记忆与往返成本。本项目以可见复位、双击、键盘微调、搜索聚焦实现。
- Capture One [自定义界面](https://support.captureone.com/hc/en-us/articles/360002491618-Customizing-user-interface) / [调整控件](https://support.captureone.com/hc/en-us/articles/360002484318-Adjustments-controls-Sliders)：工具分组、常用区、数值精调。本项目保留默认分组并增加可收起的20类搜索和快捷过滤。
- darktable [模块控件](https://docs.darktable.org/usermanual/development/en/darkroom/processing-modules/module-controls/)：细调、键盘输入和明确复位。采用原生可访问滑块、数值输入、+/-、稳定控件ID和状态标记，而非模仿其专有图形。

## 有意优化
- 中性灰编辑卡片、黄线表达真实变化/当前选中；两行控件上方标签、数值和动作，下一行长轨；统一输入、边界、焦点和悬停提示。普通值非黄色，不把大量高亮误解为修改。
- 默认 Studio 工作区，窗口菜单可切工坊参照；启动参数 --ui=classic 保留原独立控件及布局。独立基线 artifact independent-pre-sdk-baseline-20261224 已逐文件 SHA256 复制、旧包不覆盖。
- 快速搜索可完全收起，Cmd/Ctrl+F 开启；中英文别名过滤20类真实现存工具，搜索期间自动展开，清除恢复所有工具/数值。
- 同一浏览工具条中集中六视图、参考图、全屏、筛选/排序、缩放；图片分组过滤不再常驻第二行。固定源图片素比例仅在源尺寸可确认时开放；原尺寸纹理仍使用旧完整数据入口。
- 左右栏现代默认占宽约16.7%，竖胶片约14.7%，以最新参考窗口测量为依据、保留拖拽。左右分隔线中点显示实际折叠手柄。路径输入默认收起，通过文件菜单/目录选项开启；文件行全宽可点击及可截断。相册底部独立栏。
- 拍摄信息卡按源文件记录显示，缺失项省略。已读取标准拍摄补偿、Nikon 原始图像尺寸、画幅、快门类型、白平衡与自动色温。没有自动色温记录时不估算。独立配方的曝光和色温只在编辑区显示。无已保存偏好时现代对焦显示默认关闭，用户可切真实元数据焦点；原设置继续尊重。
- 普通状态合并到底部工具条，完整技术/任务消息仍有可访问名称和状态入口，长任务进度栏独立显示；更多控件不塞进第二常驻横条。

## 真实对照方法
最新用户两张2048×1120参考并非同状态：NX原厂0EV、13%缩放、无检索；旧Studio +1.75EV、适窗、搜索曝光、开启焦点。必须使用独立的RAW副本、默认0EV、关闭搜索、统一展示比例来比较。NefKon 的百分比定义为已确认源图像素对物理屏幕像素比例，不冒充尼康缩放定义。截图比较仅保留安全控制区域，私有照片不外传。

## 边界
原厂显影与颜色校准差距不由界面改动解决。当前整套功能仍是独立试用版，60项严格原厂验收没有伪造通过。没有打开、解压、读取、执行、复制、分发尼康SDK；没有修改原片或原厂配方。真实GUI验收见脚本 check-studio-ui.ps1。

## 实测结果（最终候选）
- 真实窗口与独立源NEF副本：scripts/check-studio-ui.ps1 全流程通过，证据 E:/Dev-tmp/Temp/NefKon-Studio-UI-2cc1a214b78b4ad191dde8c739cc0917。真实滑块0.75EV → +0.8 → -0.75 → 数值输入1.2 → 单项复位0；白平衡3000K、组绕过恢复；Classic/Studio切换保留调整；左右折叠手柄、13%缩放菜单、对焦/网格、原尺寸3712×5568及适窗；源NEF SHA256不变。
- 43 Rust tests，Clippy -D warnings通过。原 target/release/nefkon.exe 被占用，未关闭原窗口；新链接产物独立复制到 artifacts/studio-ui-refined-final-20261224/nefkon.exe，SHA256 97B05BCFD52B6C7722E506EED4A54EFECCFB273D4D052D9A102DF4C892D90D16。
- 独立基线19个 core 源码/配置文件逐个 SHA256 完全相同；SDK ZIP 文件长度和修改时间与初次文件元数据核对相同，未打开或复制。
- 最新 2048×1120 同状态安全截图（本地）%LOCALAPPDATA%/Temp/NefKon-Studio-verified-visual-97355d4156a3498cb3ee52988396e81c/NefKon-Studio-safe-comparison.png。现代候选源比例13%实际图像482×724；原厂画面约390×584，候选使用10.5%物理像素比例实测390×584；同一原片副本、0EV、关闭搜索与焦点，未生成旁车记录。左右栏约341/342，竖胶片约301；参考343/343/302。滑块pitch约50px相对参考63–64px为意图内紧凑化。仍需改进个别字体图标（搜索/树形箭头显示方框）、卡片宽度与字号、底栏评级几何、完整原厂元数据/显影。同源独立渲染并非色彩1:1。
