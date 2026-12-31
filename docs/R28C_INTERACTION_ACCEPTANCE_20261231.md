# NefKon r28c 交互验收与交付

2026-12-31，基于 r27 实机审查报告的五项 P1，局部改善而不重造显影、配方和原厂SDK配置。保留已有低耦合架构与优化缓存，所有试验使用隔离窗口和复制样片，不改变用户真实照片、运行时或正在使用的应用。

## 五项改动与验收

1. 快速导出：文件菜单和 Ctrl+E 使用同一模态入口，冻结源照片、配方和显影模式。显示原始文件名及打开时曝光，未确认不启动，Escape和取消优先于其他同帧输入，JPEG/TIFF各一次。实际 A(+1.25 EV/Independent) 后模拟延迟选择B、修改A为-2.5并更改模式；导出唯一 A 文件。2000×1333 RGB16 TIFF与直接指定冻结A配方的独立输出逐像素且ICC一致，两原片完整字节不变。真实物理1280×720/125%的隔离窗口通过后台定向Escape、实际取消、进程存活、重新打开以及实际JPEG(6,062,904 B)和TIFF(130,134,455 B)各一份；无取消输出。
2. 比较：同图前后、双图/四图选片、锁定参考图文字明确。现有基准共享入口支持进入时快照、无调整（当前显影方式）、以当前设置更新快照；联动状态可见。真实样片-2.45EV进入同图比较，左右直方图初始一致；选择无调整时只有左侧不同，右侧真实直方图和已保存配方字节不变，返回进入时快照一致。125%真实UI的三个基准及锁定参考退出均通过。
3. 直方图：明确当前预览/调整后、计算中已显示帧、等待当前预览、失败/内嵌；对比时显示当前照片身份，叠加图也区分基准和当前。未增加全图扫描，不改变实际直方图 bins 算法，保留r27代际控制。合成六状态断言与真实比较/直方图一致性均通过；150%实际截图显示计算中与已有显示帧标签，而非伪造已完成状态。RAW采样剪切提示为原审计可选项，本轮不新增不实标记。
4. 小窗：短窗口自动缩短直方图，Studio使用独立紧凑右栏尺寸、紧凑胶片可手动展开/重新收紧，大窗仍走原有面板。照片名称单行省略，完整文件名有提示及可访问名称。125%/1280×720实际截图右栏约394物理px（r27审查约480px），紧凑胶片可逆实测，公共版消除冗余的未启用原厂状态。150%/1280×720按既有高缩放浮动调整栏入口打开，原厂Flexible Color的三向分级与共享控制通过真实搜索及UIA操作。保留原先可滚动的长调整面板；未声称独立模式每个工具均在首屏，极高缩放时需打开浮动栏/滚动；物理鼠标、混合显示器及全面实体键盘焦点遍历未做新的现场验证。
5. SDK：独立/真实原厂状态从当前调整页直达既有“处理与元数据”内显影引擎及可选SDK与适配器设置，不另建配置源。明确用户需要有授权SDK及兼容适配器 EXE，只下载SDK不直接工作，验证后重启才生效；公共125%、原厂150%实际直达通过。SDK提供者仍为本机已授权的原厂DLL/Rust适配层，不宣称独立Rust拥有原厂核心。

## 真实实机发现并修复的回归

r28/r28b 初轮真实UIA从文件菜单打开快导再关闭时曾退出101：AccessKit的Focused ID属于已销毁菜单项。r28c只恢复当前Pass实际绘制并登记的有效控件；文件菜单根作为安全回退，未改变正常Modal焦点。新增启用AccessKit并使原菜单项消失的实际节点树回归：focus 位于输出节点列表；真实egui Tab/Shift+Tab不会跳回底层，Esc清理并恢复实际可用焦点；随后r28c实际Windows进程通过后台Escape与取消、再次打开/输出，且正常退出。中间失败日志截图保留，已删除被替代的r28/r28b安装包及EXE，避免误用。

## 测试与系统包

- 最终 Rust workspace release 410 passed / 0 failed / 48 默认 ignored；另2项真实RAW专项（冻结导出、比较左右直方图和保存配方）明确单独执行并通过。严格 Clippy --workspace --all-targets -- -D warnings 通过。
- 最终EXE实际两种1280×720应用缩放截图（125%与150%），均使用隔离进程、没有抢占用户物理鼠标/桌面。真实125%菜单+取消/后台Escape/输出/对比/胶片/SDK；150%原厂实际控制+取消+SDK均通过。
- Windows公开、私有安装器真正安装到隔离目录、启动、无SDK独立显影、原厂全幅RGB16、显式注册、重启持久、配置篡改拒绝、卸载；公开/私有程序二进制完全一致，公开清单及已知SDK/路径/隐私检查通过。私有配置仅指向合法已有本机SDK/适配器，不向外分发。
- 本轮发布源修订 f1ffafb35a62149cbb134d08f8d840a76a20f11a124226f73d518ecfb4121ae9；后续报告/脚本验证提交不改变生产二进制。无需重建 Android；仍使用 r27 1.3.2 APK。macOS共享UI源变动未实机编译，不发布新的Mac验证产物。无推送、无生产签名。

## 最新本地交付（项目根下）

| 文件 | 字节数 | SHA256 |
|---|---:|---|
| target/release/NefKon-Interaction-20261231-r28c.exe | 31,064,576 | ECB769FD633BE464903592E794F095DC90D275519AE2DDE0FC8C99E524CD4E4B |
| target/release/nefkon-lab-r28c.exe | 12,875,776 | F15E8A940C278FF4832F336B07447911C2716F16FE74D4A26BBA7C67A2767F89 |
| artifacts/windows/SDK-Editions-r28c/private/NefKon-1.0.0-r28c-private-windows-x64-setup.exe | 11,093,952 | 74972889C58FC61E21716DB69F02DEF6541F9365C3E8654974372621D1E2BE5E |
| artifacts/windows/SDK-Editions-r28c/private/NefKon-1.0.0-r28c-private-windows-x64-portable.zip | 16,273,960 | C404D735D35E23C6F7B27CEF915D7A784BBAE245D2297F08127AF5BACEC62F50 |
| artifacts/windows/SDK-Editions-r28c/public/NefKon-1.0.0-r28c-public-windows-x64-setup.exe | 11,098,990 | 9548E31C1508619BF6525625FE0C9AD901C4527EBBA4A31705AE43AE135D5C2F |
| artifacts/windows/SDK-Editions-r28c/public/NefKon-1.0.0-r28c-public-windows-x64-portable.zip | 16,272,862 | 4C51B863419DB182A45EC801D11096897681472DC28A7128750F3DE623FAA021 |
| artifacts/windows/SDK-Editions-r28c/public-source-candidate/NefKon-windows-corresponding-source-candidate.zip | 1,877,018 | EB8CA8ABE55B4D75A48EFDFF976E04C07F40795282B2EDDDCA0EBC2D11AC7492 |

源码候选172文件、270依赖与正式编译输入对应；当前项目许可仍须决定及完成第三方许可审核，公开包仅候选；私有包绝不公开。保留r27/r26b正式回退。

## 清理及证据

本轮只删除E盘独立r28编译树、两个已被替代的中间候选和已完成的六个试验临时目录共13项、3,817,533,761逻辑字节；E盘实际142,711,136,256→146,466,009,088 B（回收3,754,872,832 B/3.50 GiB）。C盘仅背景变化47,573,843,968→47,572,815,872 B，没有移除个人数据。最终程序和旧回退共19件文件前后逐个SHA256一致。r27历史迁移档案、所有已交付安装包、源码、模型、SDK、照片和有用试验证据保持。删除前保存输出、错误、中间候选与图片哈希，以及重要编辑配方截图/日志。

完整本地证据：target/Open-Denoise-Benchmark/Interaction-20261231-r28/，
包括 workspace-r28c-final.log、frozen-source-r28c-final.log、comparison-r28c-final.log、accesskit-focus-tests.log、clippy-r28c-final.log、ui-final-r28c/（125%通过、150%初次因没有打开浮动栏及显式原厂模式等待失败）、ui-native-150-r28c/（150%重试完整通过）、system-final-r28c/、build-provenance-r28c.json、final-r28c-artifact-hashes.csv、cleanup-actual.csv、cleanup-retained-before.csv、cleanup-retained-after.csv、cleanup-space.json。历史失败候选的日志只作诊断，不算最终失败，也不重复开发。