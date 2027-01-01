# r42 — 设置与调整工具细节重构

## 改动
- 将「界面外观」「调整工具组织」「显影引擎」分成三个独立概念。两个组织方式共享检查器框架、直方图、搜索、调整/信息/XMP、局部编辑工具和状态；不替换照片、缩放、引擎或编辑配方。常用工具统一视觉和交互；全部工具仍保留各自分组和详细参数。
- 调整栏共享细轨道、双向中心刻度、数值右对齐、双击复位、直接数值编辑、方向键微调、范围与步长。色温及色调轨道有相应渐变。EV保留显式正负步进按钮，其他参数减少重复按钮。
- 设置四页十四组：外观图示卡、工具组织图示卡、真实比例与辅助功能、工作区面板和快捷操作、缩略图密度预览、显影引擎/SDK/AI/元数据。全页搜索可跳转到组；即时变化和需保存的配置有明确说明。继续使用 macOS 原生设置工具栏及平台标题栏。
- 布局与参数仍是独立状态，布局切换不产生显影请求、不改变照片数据、历史或选图；不改算法和SDK/AI模型。

## 参考
- [Adobe Lightroom Classic Develop tools](https://helpx.adobe.com/lightroom-classic/desktop/process-and-develop-photos/develop-module-tools.html)
- [Nikon NX Studio Adjustments tab](https://www.nikonimglib.com/nxstdo/onlinehelp/en/the_adjustments_tab_20.html)

## 验证
- 相同 Z30 NEF 复制样片与隔离设置，实际 macOS 应用 r41/r42 对照窗口抓图位于 `target/r42-ui/`。通过应用 Command+, 打开候选实际设置窗口并点击四个原生页签；实际右侧布局切换保持同一张图、19% 缩放、相同独立引擎，左导航和胶片不跳位。
- 设置、滑杆、布局切换具有实际 egui 事件测试。窗口尺寸组合测试为离屏布局测试，不等同于改动系统 DPI 或实体触控板实测。
- git 历史为本地版本；不覆盖 r41 或用户工作区，不将 SDK 或模型权重打包。
