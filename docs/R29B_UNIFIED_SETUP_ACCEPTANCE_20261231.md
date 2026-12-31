# NefKon Windows 统一安装器 r29b 验收

2026-12-31。本轮只交付一套 Windows SDK-free 安装/便携包，应用版本 1.0.0（本地构建修订 r29b）。原厂适配器可自行接入，原厂 SDK 不进入安装包、公开便携包或对应源码。历史 r28c 私有/公共包保留用于本机回退，不是新发布项。

## 交付

| 文件 | 字节数 | SHA-256 |
|---|---:|---|
| artifacts/windows/Unified-r29b/NefKon-1.0.0-windows-x64-setup.exe | 11,358,720 | E9FCB1EF02D06E88EE34E6F8C907F694D00B66E3A9CC2BB58C0F222FAD02329D |
| artifacts/windows/Unified-r29b/NefKon-1.0.0-windows-x64-portable.zip | 16,395,125 | 384431421530A1278F02FD9D0F2E64FB6AE753AF5CC4EBF47E5D6DC8B6BFF4F6 |
| target/release/NefKon-Unified-20261231-r29b.exe | 31,230,976 | 4B849EE1E9203004A928B6C52DF6EDE6705CBD4DA1D6C2343266BABE724CB9CF |
| target/release/nefkon-lab-r29b.exe | 13,062,656 | 700B38E7ADC024ACB2BED9C8A7E618BA1076DDD28B3FCA5F3EC3B871DE78F86E |
| artifacts/windows/Unified-r29b/corresponding-source/NefKon-windows-corresponding-source-candidate.zip | 2,200,892 | C99E4F5C3DB0FE10503470E77E291D7FBD7761975A25837FF5A098552B1B52F8 |

对应构建来源 4714d3f4b76968e68c793c43571800ff08a1c06ba84c3adee583303fcc2e51ca；后续报告/维护文档提交不改变二进制。构建记录逐文件SHA、Git blob与147 项输入校验，源候选180源码文件/270依赖，含 Rawler LGPL 源及字体通知，尚未完成项目协议发布决策；未签名、未推送、未修改实际用户安装。

## 改动与实际验证

- 恢复历史 WPF 现代安装器（SetupUnified.xaml/SetupUnified.cs）：旧双版本直接展示 NSIS MUI 默认向导，新统一版由原设计包裹静默 NSIS。最终实际独立桌面 UIA 点击安装，截图为 940×660（125%），安装、动画进度、完成勾选、启动按钮全部目视正常，安装9项后正常卸载。
- 新注册支持兼容适配器 EXE / ZIP，授权勾选，协议握手、x64 PE、实测 runtime 版本和 SHA-256 指纹。ZIP 以平面文件白名单、路径/重复和大小限制安全导入用户独立目录；直接 EXE 注册原路径。实际本地 SDK 1.47.0.3000，7项依赖；只读检查三个原厂 DLL Authenticode Valid，用户自建桥和两项 DLL 无签名。应用的注册不是强制 Authenticode 验签：自建桥可无签名，导入必须为用户已选可信组件。官方裸 SDK 安装包不是兼容适配器，不会自动执行官方安装程序。
- 人机界面四步教程及本地完整指南：README、docs/SDK_USER_GUIDE.md（含三张真实UI裁剪截图，去除照片/路径）、docs/CONNECT_LOCAL_PROVIDER.md（CLI构建、格式、协议）。最终真实 GUI 展开教程、授权、拒绝安装程序、导入ZIP、重启显示本地外部显影和原厂白平衡4880K、断开重启，全部成功。
- 最终 r29b Rust Release 工作区测试412通过/0失败/48默认忽略；新增核心测试含官方 EXE 名阻止及本地迁移不覆盖明确关闭。源码与上一 r29 应用二进制相同，最终 r29b 只加强安装器守卫及文档。
- 最终 r29b 实际系统脚本 ALL_UNIFIED_SYSTEM_PASS：r28c公共版实装→r29b覆盖，安装器/便携程序SHA一致；无SDK独立全尺寸RAW；兼容EXE及ZIP；删原ZIP后仍可验证；原厂全尺寸RGB16；再两次同版本覆盖配置SHA不变；实际重启；错误SHA、真实隔离运行库篡改拒绝，恢复原字节后通过；正常卸载保留组件/配置，用户注册表与真实RAW均不变。
- r28c私有版另测：隔离旧私有安装→统一版，原manifest SHA不变；实际默认应用启动（隔离 LOCALAPPDATA）迁移到稳定设置及原厂验证成功；卸载保留。旧 r29 误拒仅留历史manifest的目录，最终 r29b 修复后实际验证含无关文件则拒绝且不改，移去测试哨兵后在原目录重装、校验SDK和配置SHA不变、再卸载保持。公开包精确8项白名单及已知SDK/本机绝对路径二进制扫描通过。
- 安装器标准资产名用于未来更高数字版本的更新器；当前仍1.0.0，本地修订手动覆盖，未假称同版本自动发现更新。真实用户安装未改，本轮不涉及新的 macOS/Android 包。

本轮完整验收证据在 target/Open-Denoise-Benchmark/Unified-20261231-r29（system-r29b、private-migration、ui-provider-final、final-installer、workspace-r29-final.log、public-privacy-scan.log、build-provenance-final.json 和 cleanup-*）。

## 用户快速开始

新装统一包即可使用 Rust；原厂用户进入 RAW 调整栏「接入 SDK…」或 设置→处理与元数据，选择本地兼容 ZIP/EXE、授权并验证，重启使用。导入ZIP和设置不随覆盖安装、普通卸载消失；EXE路径应保留。需要时在应用断开即可。


## 本轮清理

实际移除29个明确由本轮生成的临时路径，包括 r29-build 可重建缓存、已被 r29b 替代的 r29 安装/源码候选、隔离测试RAW/显影输出/SDK副本与临时脚本；E盘文件逻辑合计2,720,189,428字节。E盘实际可用 133,516,185,600→136,165,502,976 字节，释放2,649,317,376字节（约2.47 GiB）。C盘本次没有清理，后台波动 −4,915,200 字节。清理后13个最终文件及5个历史r28c回退安装/便携/源归档哈希全部保持；原始照片、真实SDK、其他工程缓存和用户独特证据不删除。
