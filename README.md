# NefKon

**本轮查看操作：** 单图点击照片切换适窗/100%；“显示 → 缩略图尺寸”可放大胶片和网格。窗口菜单能把应用工具栏切成仅图标，点小三角收起或恢复。在全屏中把鼠标移到上/下边缘调出工具。底栏直方图叠在照片右上角，右侧显影面板独立。详见 [工作区与官方参照](docs/WORKSPACES.md)。

Windows 优先的 Rust 照片浏览与显影程序。开发目标是完整替代尼康工坊 1.11.0，正式版须满足[开发计划](docs/PLAN.md)的逐像素、功能和双向互通要求；逐项验收与当前差距见 [1:1 验收台账](docs/PARITY.md)。当前仅供开发验证，显影有明显差异。

**可选连拍审片：** “编辑 → 连拍审片工作台…”；按拍摄时间分组或图库多选后进入，统一曝光/亮部/阴影/对比度，再逐张保留或标记待删除。普通工坊布局不改；只写本地配方，不删除原片。

**可选多屏：** 窗口 → 多显示器工作区，可分离调整、浏览器/胶片或第二张照片到独立原生窗口，按显示器分配，或全部收回主窗口；原单屏布局默认不变。通过“记住当前多屏布局”保存副窗位置。

## 启动

在 Windows x64 上用稳定版 Rust 和 Visual Studio C++ 构建工具，进入仓库根目录运行。

```powershell
cargo build --workspace --release --locked
.\target\release\nefkon.exe "D:\照片副本"
```

默认使用「工坊布局」。可在「窗口」菜单中切换外观，或使用启动参数 `--ui=reference`、`--ui=studio`、`--ui=classic`。点左上角箭头收起或展开工具栏，在「编辑 → 选项」中保存可见状态。按 Ctrl+F 搜索调整工具。

**调整整个界面**　日常启动默认 125%。单击右上角「界面 125%」或打开「显示 → 界面缩放」，可选择 80% 至 175%。按 `Ctrl` + `+` 或 `Ctrl` + `-` 逐档调整，`Ctrl` + `0` 恢复 100%。缩放立即保存，重启后沿用。小窗口可用左右边缘的箭头打开面板。此设置不改变照片倍率。若只想为本次启动指定比例，可在文件路径前加 `--ui-scale=150`。

可拖入文件夹或图片，按 Ctrl+O 或从「文件 → 打开方式 → 打开照片或文件夹」输入目录，也能从左侧浏览上下级目录和收藏。点目录箭头可独立展开或收起分支，点名称切换图库。顶部六种模式为缩略图网格、缩略图列表、图像查看器、两张图像、四张图像及调整前后；均可直接切换。两/四画面中先点目标槽位，再点胶片照片即可独立替换；调整前后默认保留进入对比时的配方，也可切换为无调整基准。「固定对比」可另外锁住当前预览。

**查看拍摄信息**　点底栏的「拍摄信息」或「显示 → 显示信息」。单图左上角和双图、四图、调整前后各窗格会显示源文件的拍摄时间、机身、可用镜头名、尺寸、文件大小和拍摄参数。右侧「信息」页也能查看。后期曝光、白平衡修改保留在「调整」页。无镜头名时不留空行，原片明确记录的 `f/0` 会按原值显示。

**管理照片**　在「浏览器」菜单里可前进、后退、添加或移除收藏，也可勾选「显示子文件夹中的文件」。收藏夹更改即时写入独立设置。进入其他目录后，默认只显示该目录的照片。「编辑」菜单按文件类型、评级或标签选择当前列表中的照片，未选中的照片仍可见。「显示 → 筛选」可隐藏不匹配项。

**另存为**　选中一张照片，按 Ctrl+Shift+S，输入带原扩展名的完整新路径。程序将原图字节、当前独立配方、已有的独立 XMP 和版本记录保存成新副本，并打开副本。新路径必须位于已有文件夹，遇到同名文件或遗留记录时保留旧文件。尼康私有旁文件留在原处。要生成已渲染的照片，请用 Ctrl+E 导出。

**工具栏**　可在「窗口 → 自定义工具栏」选择显示哪些命令，也可以单独隐藏导航图、相册与收藏夹。在「编辑 → 选项」保存布局以便下次恢复。

**原尺寸检焦**　单图、双图、四图和调整前后均可点「×1」或「100% 原尺寸」。在比较视图中，等各画面标题显示「已就绪 100%」及实际尺寸后，拖动画面查看细节。工坊布局和 Studio 在「比较选项」中切换「联动缩放」，Classic 直接使用同名复选框。取消联动后可分别查看双图或四图中的照片，重新联动以活动画面为准。「适窗」恢复居中预览。纹理尺寸超限时比较画面会显示「纹理受限」。内嵌预览模式显示预览图本身的像素。

Windows 界面由顶部菜单/命令栏、左侧目录和导航图、可切换胶片方向、中央黑底画布及右侧调整/信息/XMP(IPTC) 面板组成。F 全屏，Esc 返回；Alt+0 网格，Alt+9 单图查看器，Ctrl+E 导出对话框，Ctrl+S 保存，F5 刷新。可另存独立 XMP 副本，原厂元数据写回仍未实现。支持的功能区与原厂实测差距见 [工作区验收](docs/WORKSPACES.md)。

**先试这条流程：** 把自己的 NEF **副本**拖入窗口，右侧可看 EXIF 与支持的对焦框。改曝光、冷暖、色调、中间调和裁剪，点星级或九色标签；停顿后自动保存，Ctrl+S 可立即保存，Ctrl+Z / Ctrl+Y 撤销、重做。关掉重开后继续改。在「从原始采样导出」选原大小或「长边最多 2000 像素」，点 JPEG 或 TIFF 16 位。批量导出在右侧折叠栏，按当前筛选，只处理 RAW；导出过程可继续编辑，或在当前照片完成后停止。

**文件去哪了：** 原片边上的 `NefKon Edits/<完整文件名>.toml` 保存该张的完整独立配方，空的同名锁文件用于多进程协调。RAW/JPEG 不共用配方。写入失败、版本未知或记录被别的进程修改时会提示，不静默覆盖。若要搬照片，请把独立记录一起搬。成片在 `NefKon Exports`，重名追加序号，编码器再独占创建。尼康 `NKSC_PARAM` 当前只读：可作为初始曝光及已识别的评级和颜色标签，独立配方优先。不会把调整写进 NEF/JPEG 或让 NX Studio 读到本程序的 TOML。

**范围：** Windows 试用版，仅 Z30 提供了实测证据。红框表示相机记录的 AF 区域，不是清晰度或合焦成功判断；缺失、不支持时不假设中央点。冷暖/色调是相对于相机白平衡的近似调节，曲线支持固定锚点和独立自由节点，不是原厂完整工具。编辑区、底部开关与真实焦点的具体范围见 [编辑模块验收](docs/EDITOR.md)，同分辨率组件级对照见 [组件精修](docs/EDITOR_COMPONENTS.md)。原厂逐像素一致性与双向互通未达标，不能据此卸载工坊或丢弃原始编辑记录。见[验收与缺口](docs/STATUS.md)。

## 显影引擎

默认是完整独立的 Rust 引擎。右侧「显影引擎」可选择独立 Rust 或自动选择；本版本没有注册外部引擎，因此自动选择也会明确标注回退到 Rust，并生成完全相同的结果。“仅已授权外部引擎”在没有扩展时不可用。

编辑区包含独立风格、高级细节、亮度与色彩、曝光、白平衡、色阶与曲线和构图工具，均是独立算法，并非尼康原厂的同名算法，也不承诺原始高光恢复。零默认值保留本项目原来的显影结果，旧独立配方继续可读。

扩展接入边界、选择及回退原则见 [引擎契约](docs/ENGINE_PROVIDER.md)。本项目不含尼康 SDK、文档、原厂专有库，也不搜索、调用这类库。

## 复测

```powershell
cargo fmt --all -- --check
cargo test --workspace --locked --release
cargo clippy --workspace --all-targets --release --locked -- -D warnings
.\scripts\check-z30.ps1
.\scripts\check-gui-trial.ps1
.\scripts\check-engines.ps1
.\scripts\check-ui-scale.ps1
.\scripts\check-shooting-card.ps1
.\scripts\check-views.ps1
.\scripts\check-studio-ui.ps1
.\scripts\check-reference-ui.ps1
.\scripts\check-menus.ps1
.\scripts\check-editor-focus.ps1
.\scripts\check-utilities.ps1
.\scripts\check-editor-local.ps1
.\scripts\check-editor-advanced.ps1
.\scripts\check-preferences-export.ps1
.\scripts\check-parity.ps1
```

底层检查使用项目的 21 个私人样片，多图验收使用其中四张 NEF 的隔离副本，默认布局验收另测全部 21 个文件的配对和筛选。脚本创建唯一实验目录和独立副本，记录原片前后 SHA-256、传感器及预览尺寸、0 EV 与 +1 EV 两份 TIFF 和一次重复输出。原片、安装包、研究截图和参考输出均留在本机。清单与已测结果见[验证记录](docs/STATUS.md)。

### 无界面工具

```powershell
$lab = '.\target\release\nefkon-lab.exe'
$icc = "$env:WINDIR\System32\spool\drivers\color\sRGB Color Space Profile.icm"
& $lab engines
& $lab render-with auto .\input\DSC_4301.NEF 0 .\auto.tif $icc
& $lab metadata .\input\DSC_4301.NEF
& $lab recipe .\input\DSC_4301.NEF
& $lab probe .\input\DSC_4301.NEF
& $lab sidecar .\input\NKSC_PARAM\DSC_4301.NEF.nksc
& $lab render .\input\DSC_4301.NEF 1 .\plus-one.tif $icc
& $lab inspect .\reference.tif
& $lab compare .\reference.tif .\plus-one.tif
& $lab diagnose .\reference.tif .\plus-one.tif
```

比较工具仅接受 RGB 每通道 16 位 TIFF。缺少 ICC、ICC 字节不一致、方向或压缩标记不一致，或任一像素任一通道不等，命令都会失败。比较前需单独记录原片身份、编辑状态和环境。相同像素不保证所有元数据都一致。传入的配置文件只用于嵌入，当前计算按 sRGB 传递函数执行。

## 源码

- [桌面和后台任务](crates/app/src) 管理选择、缩略图、预览代次与独立导出参数。
- [核心库](crates/core/src) 提供目录配对、传感器解码、显影、旁文件读取、编码及对照。
- [开源复用清单](docs/OPEN_SOURCE.md) 记录已用库与互操作研究项目。日常运行无需安装工坊、Ghidra 或 REA。

## 持续严格验收
详见 [60项原厂逐项验收表](docs/PARITY_MATRIX.csv) 与 [严格门槛](docs/PARITY.md)。独立试用包可用 scripts/package-portable.ps1 复制到新目录；其不含任何原厂SDK、样片或研究截图，不是正式安装版。GPS只有在信息页显式展开时本地读取，普通导出不会复制GPS或尼康MakerNote。普通 MP4/MOV 容器信息可在工具条打开；系统播放器与本地元数据不代表内置视频编辑已经实现。
