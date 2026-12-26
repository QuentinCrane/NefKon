# 界面设计体系（Studio 现代工作区）

[返回首页](../README.md) · [工作区规范](WORKSPACES.md) · [编辑控件规格](EDITOR_COMPONENTS.md)

NefKon 目前提供三套可切换的界面外观：面向尼康老用户无缝上手的**工坊布局（`--ui=reference`）**、面向现代高密度交互体验的 **Studio 现代工作区（默认，`--ui=studio`）**，以及保留早期对照结构的 **Classic（`--ui=classic`）**。

本文档记录 **Studio 现代工作区** 的视觉语言与交互设计原则。

---

## 1. 设计目标与参考理念

Studio 工作区沿用与 NX Studio 相同的摄影师核心对象（目录、胶片、多图画布、直方图与调整面板），在不复制原厂商标、图标素材或专有算法的前提下，改善暗色暗房界面的视觉层次、参数微调精度与工具检索效率。设计中参考了以下行业公开交互规范：

- **快速聚焦与精准复位**（参考 Lightroom Classic [Develop Module](https://helpx.adobe.com/lightroom-classic/desktop/process-and-develop-photos/develop-module-tools.html) 与[快捷键体系](https://helpx.adobe.com/lightroom-classic/desktop/introduction-to-lightroom-classic/keyboard-shortcuts.html)）：单项滑块与参数组提供明确的复位入口，支持双击复位、键盘微调与快捷键搜索聚焦，减少反复翻找面板的成本。
- **模块化工具分区与精调**（参考 Capture One [界面自定义](https://support.captureone.com/hc/en-us/articles/360002491618-Customizing-user-interface) 与[滑块控件](https://support.captureone.com/hc/en-us/articles/360002484318-Adjustments-controls-Sliders)）：保留清晰的参数分组，同时提供可收起的 20 类工具即时搜索。
- **可访问控件与键盘输入**（参考 darktable [模块控件](https://docs.darktable.org/usermanual/development/en/darkroom/processing-modules/module-controls/)）：每个核心调节项都具备稳定控件标识、数值直输、微调步进和明确的状态反馈。

---

## 2. 核心设计规范

### 色彩与状态反馈
- **中性暗房底色**：编辑面板使用连续深灰背景和细分隔线，避免界面色偏干扰摄影师对照片白平衡和饱和度的判断。
- 橙色标记当前工作区、选中的照片和已修改的参数。直方图和九色标签保留原有含义。菜单、预览区与可输入数值保留小圆角，工具图标常态下不显示按钮底色。

### 布局与空间分配
- 参考 [DaVinci Resolve 的照片工作区](https://www.blackmagicdesign.com/products/davinciresolve/photo)，让图库、单图和对比共用选中照片与调整面板。初始左栏约占窗口宽度的 17.6%，右栏约占 25%，右栏默认宽度限制在 282 至 360 个逻辑点，均可拖动调整。
- 顶部标签用下划线标记当前视图。中央工具栏根据当前任务提供网格与列表切换、多图对比、筛选与缩放。窗口较窄时工具会收进菜单或分行显示。
- **清晰的状态分层**：常规状态信息收敛至底栏，长耗时批量任务则以独立进度条提示，不长期占用第二行顶部横条。

### 控件与交互效率
- **两行式清晰滑块**：上方排列参数名、精确数值框与快捷复位，下方提供长行程滑轨，紧凑行距约 `50 px`（工坊布局则保持约 `63–64 px` 以贴近原厂密度）。
- **全局工具搜索（`Ctrl+F`）**：支持中英文别名实时过滤 20 类已实现的编辑工具；命中分组自动展开，清空搜索即恢复完整面板与数值。
- **真实的拍摄信息与缩放定义**：信息卡仅呈现原片记录的拍摄元数据（缺失项直接省略，不混入后期调整值）；界面中显示的百分比缩放明确定义为「源图像素相对物理屏幕像素的比例」，不与原厂缩放定义混淆。

---

## 3. 验证方式与持续打磨

Studio 工作区的滑块输入、组旁路、工具搜索、侧栏开关、13% 缩放与 100% 检焦、以及与 Classic/工坊布局切换时的配方保持均由自动化脚本覆盖：

```powershell
.\scripts\windows\check-studio-ui.ps1
```

**已知待打磨细节**：进一步统一高 DPI 下的字体字号与面板内边距、完善部分自定义矢量图标细节，以及持续补齐与工坊布局一致的快捷键与键盘焦点导航。
