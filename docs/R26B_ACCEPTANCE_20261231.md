# NefKon 三端阶段交付与验收（2026-12-31，r26b）

## 1. 可直接使用的产物

所有相对路径均以本地 NefKon 仓库为根。当前正式候选是 r26b；不要混用 r25/r26 的中间源码包。Windows 两种安装器共用完全相同的 NefKon.exe 与 CLI，区别仅在接入配置。

| 用途 | 路径 | 文件大小（字节） | SHA-256 |
|---|---|---:|---|
| Windows 本机自用安装器 | `artifacts/windows/SDK-Editions-r26b/private/NefKon-1.0.0-r26b-private-windows-x64-setup.exe` | 11,108,054 | a57788c25abad7a9228c453ca1d2fc8ccda1cb3445141691993ddb132ea0766b |
| Windows 无 SDK 公开候选安装器 | `artifacts/windows/SDK-Editions-r26b/public/NefKon-1.0.0-r26b-public-windows-x64-setup.exe` | 11,104,876 | f95371f8caa1cd385aff4f455ee4d25c93a601f66ca69a13775ee1ce669de1ec |
| Windows 本机自用便携版 | 同目录 `private/NefKon-1.0.0-r26b-private-windows-x64-portable.zip` | 16,254,719 | 078182182ef06b0dbd0768d1305a446b229a8c5b582ff0c329e03e9f02575bef |
| Windows 无 SDK 公开候选便携版 | 同目录 `public/NefKon-1.0.0-r26b-public-windows-x64-portable.zip` | 16,253,623 | 07a8cc49b1e12dceed88486c3a95457c1b1bbaefbe863aee7230cec96a3374a5 |
| Windows 独立启动 EXE | `target/release/NefKon-NativeCache-20261231-r26b.exe` | 31,017,472 | 73800A250F28626699D4A13600783DF4F9896775FDA4FF30552D1FC7E8EAD51B |
| Windows CLI | `target/release/nefkon-lab-r26b.exe` | 12,880,384 | C07A491703CEF2F066D8E93E9E05CBE17FB4EB4E1D256F6CE8CD290FB138B4B8 |
| Windows 对应源码候选 | `artifacts/windows/SDK-Editions-r26b/public-source-candidate/NefKon-windows-corresponding-source-candidate.zip` | 1,862,415 | 88C8F1B3BA9582918F934637A143DA8A9F977C30A147B287B46A6A618224A686 |
| Android 1.3.1 debug 同步版 | `artifacts/android/local/NefKon-1.3.1-r26b-source-rebuilt-debug.apk` | 57,730,489 | 53CAC6BA862354B422804E87D3ED6FF08161B10CCA78CF30D48B14D8D6F5D554 |
| 三端对应源码候选 | `artifacts/source/NefKon-1.3.1-r26-cross-platform-source-candidate.zip` | 2,441,242 | 2E9A29EE885D1AB52A6A73FB1BBA54DA89838FDC845B40ED06AB87C34CBAD382 |

本机版安装后直接使用本机已验证的私有 SDK 目录 `%LOCALAPPDATA%/NefKonPrivateRuntime/r25`（共 50,034,455 B，包含适配器和 7 项配套运行文件）。这是同机自用版，不把 SDK 二次打包进安装器，也不能发给其他人当作通用自带 SDK 版。独立 EXE 可以单独试用；需要同机预先配置或使用本机安装器。无 SDK 版安装即支持独立 Rust 显影。

公开版「设置 → 处理与元数据 → 可选原厂 SDK 接入」支持选择并验证合法兼容适配器、重启启用、断开与独立显影；附自有协议及 `Build-Local-Provider.ps1` 离线本地构建/注册入口。Nikon 官方 SDK 单独下载仍不等于兼容适配器；需要用户有权使用的桥源码或二进制。详见 `CONNECT_LOCAL_PROVIDER.md`。本次没有把私有 SDK/适配器放进公开候选，也没有替任何用户接受 Nikon 条款。

Android APK 为独立 debug 应用 ID，可与正式版区分，未使用生产签名。当前 MacOS 是已同步源码和 Apple Silicon 目标检查，不交付假冒新编译的 .app/.pkg；之前正式归档保留。

## 2. 显影、交互、性能

- 原厂桥在 Windows 可实际使用 1.47.0.3000 运行时，已覆盖 NEF/NRW SDR RGB16、本机样片可用的白平衡、色温、Tint、Picture Control、ADL、7 项高级参数、Flexible Color 41 项（8 色混合、三向分级、混合/平衡）、原厂传统降噪、去雾、肖像平衡及颗粒。读回范围随型号和处理系统协商；未知/不支持不冒充成功。
- 同一图的 Auto 模式保留原厂 RGB16 底图，兼容独立曲线、色调、旋转裁剪及 RGB 后处理，原厂-only 全导出直通目标 ICC；strict 拒绝不能保持原厂语义的处理；AI/Bayer 独立路线明确标识。用户提供的本地桥是 Rust 封装原厂 DLL，**不是纯 Rust 重写所有 Nikon 像素核心**。
- 真实 r25 回归 11 项原厂功能矩阵；保留细节/NR 档位、去雾、肖像、随机颗粒分布、旧配方和不支持项的稳定回退证据。基准 Z30 同目标 ICC 16-bit TIFF 的默认 NX Studio 对照 MAE 0.88355/65535（仅该基准与已验证条件）；不是对 Lightroom 的全面对照，也不是所有相机/设置完全一致。混合输出 3156×4734 RGB16 与同底图独立后处理像素完全相同。高级 native curve 任意节点 setter、镜头/profile、HDR、皮肤柔化、像素位移等尚未证明原厂功能。
- Windows 常用面板首屏暴露原厂 WB/PC、曝光、AI；中英文搜索覆盖原厂；根据当前实际读回值启用，不从任意 0 开始改变照片。不可用范围禁用、恢复拍摄/预设原值，保留设置。五张图×三参数激活 15/15 像素不变。切图与预览源/代际绑定，最终实机 16 个接收 Ready 事件全部对应当前源与代际，直方图计数对应实际帧。物理 1280×720/125% DPI 实际 UI 可到原厂处理系统、8 色混合、三向分级，Save As 编辑框 Esc 可取消。之前滑杆焦点的前后快捷键已验证，不抢文本编辑。
- Settings/胶片/Main Page 三组有限动画实际截图通过（设置12、胶片6、页面9）；设置偏好重启及恢复默认通过。Windows 11 DWM 圆角读回值为 2；按实际应用 DPI 与 UI 缩放组合测量，原生 HWND maximize hit=9，关闭/最小化/空白标题区/标题下方=1。旧自动探针误用系统 DPI，已更正。隐藏窗口无物理鼠标：一次画布真实点击锚点误差 0；后续合成消息未稳定收到 click，完整物理滚轮/拖动/系统 Snap 悬停仍有待新版前台实机验收，不能宣称全路径通过。
- 共享 Native LRU 每 registry 最多 4 项/48MiB，精确源内容、路径、有效 native 参数、质量、适配器指纹为键；全尺寸不缓存，SDK 工作在锁外。严格依赖完整性：独立临时副本 `Elm.nlf` 修改并恢复相同 mtime/长度，strict 仍拒绝缓存、Auto 明确回 Rust；恢复原字节后像素相同。稳定私有 runtime 未修改。

同机实际 Z30 1600px 预览：

| 实际操作 | r26b 耗时 |
|---|---:|
| A / B 冷 native | 1809.789 / 1872.318 ms |
| A / B 回访同参数 | 39.138 / 44.185 ms |
| A 独立后处理（复用底图） | 50.681 ms |
| A 修改原厂 EV | 1789.503 ms |
| A 撤销至原 EV（缓存） | 40.265 ms |

同图同参数回访比冷路径快约 42–46 倍，所有像素一致断言通过；首次原厂工作仍受原厂进程/显影影响。两个实际安装器启动单次记录：无 SDK 首个 update/首帧 ready 984/1917ms；本机版 830/3395ms；公开版配置后 725/3393ms。单次内部 trace 非外部测屏平均。

独立路径真实 30 轮曝光拖动（每轮10个请求）p50 9.086 ms / p95 10.261 ms；逐次像素、histogram 一致（headless 计算到提交纹理，不含物理屏幕扫描）。显示融合 2048×1365 synthetic 8.609→4.784 ms、公开Z30 7.224→4.380 ms。Greycard 实际重试完成 9.386s，显式取消两次、切图不串、缺模型 Retry、强度复用、关闭返回 native 通过；RawNIND 实际 GUI 完成3.685s，进度3/54等真实 tile，强度之后可用、缓存、关闭重启通过。另同图 RawNIND 独立 pipeline3.440s，强度调整48ms；全尺寸TIFF 132,632,798B/5.888s。AI 与传统原厂 NR 不混称，不宣称领先 Adobe 闭源降噪。

## 3. 分层和三端验证

### Windows

- 普通 Rust release workspace：402 PASS、0 failed、45 默认 ignored。实际又补跑34项有真实/合成 fixture 的原 ignored（伪输入不凑数），最终完成436项（402+34）、尚11项不运行。两项旧测试假设已在 test-only 提交修正：无 GPU headless 的 2048px 默认限制，以及11张原始 RAW 已超固定10张断言。重测真实5568×3712原寸导出/撤销/保存重启/像素及11张嵌入图方向尺寸均通过。严格 fmt/clippy 项目检查通过。
- 额外：12个真实 NEF/NRW full+preview 对照，10个传感器数据与 rawler bit-exact，坏/截断 RAW 并发安全，AI full view/export/control/cancel、设备无关图像流水线、真实30次滑杆压力等结果通过。原片 SHA 不变。真实 NX Studio 1.11.0 既有11个跨机型样片交换 fixture 七项曝光、选择、首次写入、仅EV变化、重命名、迁移及跨 NTFS 卷恢复均通过，原始 fixture 哈希不变。
- 实际隔离 NSIS 安装器测试 public/private 双安装、启动、独立及 native full export、公开版注册和持久化、篡改拒绝、卸载无残留，全部通过。没有覆盖用户日常安装、生产设置或抢鼠标。公开 payload allowlist、SHA256 和隐私扫描通过，二版本执行文件字节完全一致。
- 45个默认 ignored 集合剩余11项具体未跑（不是失败）：`thumbnails::tests::raw_gallery_sweep` 需要≥1000真实RAW；`updates::live_github_transport` 需要在线发布接口而本批不发布；`nikon::curves::tests::observed_sidecars_round_trip_without_modifying_other_filters`、`nikon::sync::tests::curve_commit_on_disposable_z30_and_reload` 需要精确 CURVE-001 原始曲线 fixture；`nikon::sync::exposure_tests::mac_110_observed_z30_sidecars_round_trip_without_forging_version`、`nikon::sync::exposure_tests::mac_curve_capture_roundtrip` 需要专门 Mac NX1.10.1 捕获；`android_delivery_matches_desktop`、`desktop_accepts_mobile_recipes`、`tablet_jpeg_matches_exported_recipe` 需要匹配原片和真实 Android 交付/导出配方；`audio::tests::silent_pcm_play_pause_close`、`printer::win::tests::virtual_output` 需要真实音频和打印端点，本批不触碰设备。

### Android

- Kotlin/Compose 与共享 Rust v2 配方对齐，加入独立与机内基准模式，预览、对比、全尺寸及新导出队列一致，未静默变更旧配方。JNI 共享 registry；高保真 preview/proof 缓存使用完整 SHA、模式、参数、生成代际；同 URI/size/mtime 替换时检测新源，旧配方保留，重新扫描按新图处理。
- 严格 desktop v2 导入（最大64KiB，Rust拒绝则不回退宽松Kotlin），保留 native 字段、零值和旧配方；对本机无法真正执行的 SDK高级调色/AI明确显示实际独立近似或未执行。Windows DLL 未移植到 Android。
- 由201项源文件逐字校验的三端源码候选隔离全量构建，Gradle `testDebugUnitTest assembleDebug lintDebug` 3m42，18/18 Kotlin 单元测试、lint、arm64-v8a + x86_64 两 JNI ABI、v2 debug 签名、zipalign 16KiB、ELF LOAD≥16KiB、JNI 导出验证、归档内用户名/本机路径/SDK/照片/模型扫描通过。隔离清洁包比之前增量包小12.2MB（约17.45%）。不使用生产签名或卸载用户真实 app。
- Android36 独立模拟器两次实际客体系统 boot 完成，但宿主 ADB 无 transport；未找到真正已安装的 API29/30 替代镜像，也未取得实际设备。**本次最新版不宣称真机/模拟器交互或 ARM64 JNI 执行验证。**

### macOS

- 保留 Apple Silicon 优化及独立引擎；CoreImage 不能正确执行原厂 SDK 语义时严格拒绝，不把独立近似标成原厂。共享配方、能力及架构已同步，原厂 Windows DLL 不进入 Mac。
- Windows 安装 Rust 官方 `aarch64-apple-darwin` 目标，执行全 workspace、all-targets cross `cargo check` 及 `cargo clippy ... -D warnings` 实际通过；其中发现并修正了两个 Mac-only 测试编译错误，最后仅上游 `block 0.1.6` future-incompatibility 提示。Mac package 脚本签名前添加目标依赖 notice，实际目标生成279包/164份不同通知；修改源 rawler 后仍包含 LGPL。MacBook 离线，未链接或生成新版 .app/.pkg、未进行 Metal/GPU/真实 UI/签名验证。已发布旧 Mac 版本不受影响。

## 4. 对应源码、许可和发布门槛

- r26b 两 Windows 安装包、二进制及 Android APK 对应精确 Git 源快照 `4421172cce9f544d6b3afc575818dcfe5ddd83be4a7ea1f328b5667c16f52ae5`。Windows source ZIP 167 项，实际编译输入142项 SHA逐字比对，生成 provenance/hash；Android/Mac source ZIP 201项全校验。之前 r25 与 r26 interim source 候选有工作区 Python helper 或 CRLF 实际字节差异，已被最终对应源码替代；没有隐藏这一差异。后续 `44baa8b`/`f4fd893` 测试提交及本报告不改变生产程序。
- Windows 从最终源码候选解包，修改精确 rawler-0.8.0 crate（仅打印标记），实际重构 app+CLI 72s；原 NRW 显影运行确认新 marker，完整 TIFF 与原最终 CLI SHA256 完全一致 `3A7D402A52F4220DF7E6514DA83CCF82EAA32F5E8A596C67AA47022FBD2E1613`，原始文件不变，patched LGPL notice 仍在。Android 从最终三端源解包并改库实际重建78s，arm64 和 x86_64 两 JNI 库均有新 marker、整包合法性/notice通过；未运行该测试包。Windows/Mac/Android 对应源与重新链接途径技术性验证显著完善。
- 自有项目许可仍需用户决定（目前未选定）；rawler LGPL-2.1 权利包括相应源码和可修改/重链，不能被自有非商用条款收回。RawNIND/Greycard/Nonlocal 的模型权重与参考代码许可不同；现有外部推理实现仍须发布前审核。公开候选未带独立来源不明演示图、任何第三方模型权重或私有 SDK 适配器。旧 Git 历史的个人路径与不明确素材曾存在，当前打包已排除，没有擅自改写历史。
- **本地候选通过技术检查，不等于法律审核已经通过；目前不得将私有版、SDK、专有桥或未审核候选直接上传公开。** 本次不推送 GitHub，不作生产认证签名，不自动接受任何 Nikon SDK 许可。当前 README/GitHub 既有分支和旧历史须另作发布审查。

## 5. 目录和证据

- 42 项本次可重建、已先验证最终产物和证据后清理的临时目录、重复TIFF、旧未精确对应的 r26 installer/source 候选和预 remap Android中间APK。逻辑文件共12,510,496,802 bytes（约11.65GiB），E盘可用空间实测增加12,403,404,800 bytes（约11.55GiB）；没有跳过项。保留最终 r26b、r25/r24b 回退、旧正式安装包、原始 RAW、用户私有 SDK 工作区、私有运行时、测试证据以及最新有用构建缓存。原有其他并行/未提交用户改动不删除。
- `target/Open-Denoise-Benchmark/SharedNativeCache-20261231-r26`：最终安装器、源 provenance、cache/SDK runtime tamper、真实UI、AI、对应源 re-link、额外测试、原片 SHA、cleanup 列表/实际空间；retained-trial-evidence 下有45份截图及日志。`target/Open-Denoise-Benchmark/Hybrid-20261231-r25`：原厂完整11项、Hybrid full/15个readback、历史证据。`target/Open-Denoise-Benchmark/CrossPlatform-20261231`：Android JUnit XML/lint、签名/16K ABI/隐私扫描、对应源重建/重链、Mac cross-check/clippy和 notices，ADB失败日志。待验证测试不标为通过。
- `docs/LOCAL_EXTERNAL_RENDERER.md` 和 `docs/CONNECT_LOCAL_PROVIDER.md`：技术边界、安装/验证、适配器可选接入协议。此报告记验收与清理，实际源码与产物以上述精确版本为准。
