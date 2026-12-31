# r27 性能与本地验收报告（2026-12-31）

## 性能结果

Windows 实测使用同一台 RTX 4060 Laptop 机器、两张实际 Z30 NEF、1600px 预览；r26b 和最终 r27 发布 CLI 各三轮交替，所有缓存像素一致性断言通过。计时单位 ms，取各版本中位数。

| 场景 | r26b | r27 | 耗时降低 |
|---|---:|---:|---:|
| 返回已显影照片 A | 37.017 | 7.817 | 78.9% |
| 返回已显影照片 B | 39.650 | 6.892 | 82.6% |
| 返回含独立后处理的底图 | 46.553 | 16.666 | 64.2% |
| 撤销回缓存的版本 | 37.456 | 6.721 | 82.1% |
| 冷首张原厂显影 | 1987.484 | 1880.375 | 5.4% |
| 重新变更原厂曝光 | 1939.928 | 1823.282 | 6.0% |

源文件哈希只在符合普通本地固定 NTFS、可核验文件唯一 ID、ChangeTime、路径稳定性及非重解析条件时缓存，并在关键点复核；全尺寸输出及其他来源依旧完整校验。外部原厂运行时每次使用仍做 SHA256 验证。修复了 UI ready frame 缓存绕过依赖身份校验的问题，原厂底图缓存仍有界。旧比较任务可取消，AI 不再向过期比较请求写主界面进度。原厂冷显影仍由 SDK 执行，没有宣称重写、不降画质、不冒称 GPU 核心加速。

AI 实际五轮 A/B，强度 70 的缓存混合中位约 47→31ms、强度30约46→30ms；首次 RawNIND CUDA 推理约3.3s，未降低模型本身的首次计算时间。单独真全幅验证：CUDA RawNIND 冷3.374s、热27ms、全幅样本逐像素一致。Windows 用户界面实际 Greycard 完整推理、取消及失败重试均验证。

Android 使用三项/192MiB 私有源暂存上限、低内存设备单项；并发重复预览合并、可取消文件读、精确大小 bitmap/JNI 握手、单/双项 prepared LRU，导出保持原始内容 SHA 和持久写入；简单预览直接精确 RGB8，规避冗余 RGB16 往返、RGBA 缓冲及裁剪。Windows 主机对 Android 1280px 的20次真实 Z30 预览（含旋转）逐像素完全相同，p50 2.942→1.848ms（降37.2%），p95 3.520→2.045ms（降41.9%）。该速度是主机渲染子路径计时，非 Android 真机 FPS 或整体耗电。无已确认 Android ADB 可达设备，未装用户设备；不声称真实手机运行速度。macOS 本轮未构建或实机验收。

## 实际测试

- Rust workspace release：405 passed / 0 failed / 46 ignored；额外运行 Android-sized 真实图测试和 RawNIND CUDA 全幅相等测试各1项通过。严格 Clippy 退出0，初次 C 盘满导致 Cargo cache last-use 警告，非编译失败。此前版本额外 ignored 项不可算当前实际回归。
- Windows 两安装版在独立临时目录真正安装、启动、独立/原厂全幅 RGB16 显影、手动注册已有适配器与持久化、篡改拒绝、实际卸载。公开/私有 EXE 字节完全一致。公开 payload allowlist、SHA、已知私有标识扫描通过；私有版仅预配置使用本机已有原厂运行时，不向外分发 SDK。
- 新增隐藏 UI 验收：A→B→隔离 SDK 同长度/同 mtime 篡改→A 必须 Rust 回退，不使用过期原厂 ready frame→恢复 B/A 原厂。原始样片和正式运行时 SHA 不变。CLI 独立严格篡改防护通过。
- 隐藏 UI：原厂 4880K 读回，与拍摄原值一致的 -3 参数初始化；中英搜索、开关持久化、None 复位、快切分别保存 EV；17 个接受预览匹配最新代际和来源、直方图计数匹配图像尺寸。AI 去杂色启动真实推理，取消、切换自动废弃、缺模型失败重试、恢复、强度缓存、关闭恢复原厂均通过。未用用户鼠标、未重启用户现有应用。
- 系统测试记录公开版首次 update 1123ms / 首图 ready 2298ms，私有版 1024ms / 4280ms；在 C 迁移期间单次观察，不是同条件旧版启动优化比较。
- Android 1.3.2 v10：精确对应源码 ZIP 验证208文件后重新编译两 ABI，Gradle 单测21/21、lintDebug、assembleDebug 均成功。debug 应用 ID 与生产版独立，APK v2 签名、16 KiB zipalign、arm64/x86_64 全部 ELF LOAD 0x4000、JNI 符号、第三方通知、已知私有路径/SDK内容排除扫描通过。未做生产签名。

## 本地交付

正式 Windows EXE：target/release/NefKon-Performance-20261231-r27.exe（31,017,984 B，SHA256 406BB62C41F55E42E2A1261CDD2A001116453CEA038BD3AB96787ECC51E31F9E）。
CLI：target/release/nefkon-lab-r27.exe（12,875,776 B，8EBA52DCDB373144BA39E956CA11B191A41D1A6B09962ECCFF3EF4AAFD42138F）。

Windows 两版根目录 artifacts/windows/SDK-Editions-r27：
- private/NefKon-1.0.0-r27-private-windows-x64-setup.exe（11,109,288 B，484786FD27B3444350DB4E222356263EA6AE243811FBDC126EAE23A6EA6616DB）
- private/NefKon-1.0.0-r27-private-windows-x64-portable.zip（16,266,332 B，681720B45D62251256771A25E2D05C99DFBF5361130A12B7F8406D022ADC29DC）
- public/NefKon-1.0.0-r27-public-windows-x64-setup.exe（11,107,898 B，E5DF456800D2576407456AD1DF57A7B78ED0B67CE75B68B1FEAF1EBC785405FE）
- public/NefKon-1.0.0-r27-public-windows-x64-portable.zip（16,265,237 B，319B2282BADDC6638525882922A7A98E65A1CD1F24AC410428EDFFBB93BB0669）
- public-source-candidate/NefKon-windows-corresponding-source-candidate.zip（1,870,248 B，0D4F86A153C5E7982B79322915DCE794B3E000A73C43138BC3BECF6410D8CE7E），171 文件与270依赖编译输入对应。

Android：artifacts/android/local/NefKon-1.3.2-r27-source-rebuilt-debug.apk（57,753,985 B，71EAABDC5C9009B7BC89D956B85C064A6620523232020BA42C1386EBAF5FD72C）。
跨平台源码候选：artifacts/source/NefKon-1.3.2-r27-cross-platform-source-candidate.zip（2,427,417 B，B1B988D05D894BB7524ECA60BF530C2816FF0D3930020ED0AF02AFB12F47450D），208文件、适用依赖通知、rawler 对应源码与许可。

Windows 编译源修订 2b6dd54ae541739dcfddaa0b8b790530f22506e7170e1967f9dc4b5317e7d64c；Android 源包修订 de807889816d5069c452f9b5f1914f414f6f1228945490078e90a4d0de354fa3（仅补打包脚本，不改生产逻辑）。此验收报告及测试脚本属于后续验证提交。保留 r26b 及早期回退版本；未推送，公开包仅候选，项目许可仍须确定/审核，不能保证完整第三方再分发合规。

## 磁盘恢复：按实际卷可用字节记录

起始 C 盘 0 B，开发执行器被磁盘满阻断。C 盘元数据全量扫描281.7万文件，跳过不可读取路径及重解析点，逻辑大小与实际分配空间有区别；这是目录归因而非精确历史快照。

| 批次 | 逻辑处理字节 | C 盘实测前→后字节 | 处理方式 |
|---|---:|---:|---|
| 旧 NefKon 临时 Rust caches (2) | 4,245,866,521 | 0 → 4,249,489,408 | 删除已验证可重建 |
| 旧主题 Rust 中间目录 (3) | 5,555,344,803 | 4,248,408,064 → 9,831,022,592 | 删除已验证可重建；EXE 保留 |
| 旧 GUI 105 份重复 RAW | 2,656,200,054 | 9,828,380,672 → 12,484,116,480 | 已逐一 SHA256 验证原件 |
| 436份旧测试证据及188份AI实验输出 | 21,167,493,708 | 12,402,151,424 → 33,593,114,624 | 按 SHA 搬到 E 盘档案，不删除唯一数据 |
| 旧主题 117 份重复 RAW | 2,970,389,238 | 33,605,316,608 → 36,574,789,632 | 已逐一 SHA256 验证原件 |
| 历史 Valora 31 个中间缓存目录 | 11,088,653,017 | 36,574,060,544 → 47,706,492,928 | 排除 APK、签名、符号并保留源码/正式输出 |

最终实测 C 可用 47,706,599,424 B（47.71 GB / 44.43 GiB），相对0 B完整恢复到此值。删除逻辑总量26,516,453,633 B，另迁移证据21,167,493,708 B；卷背景变化导致不能把所有逻辑大小直接相加作实际释放。没有更早的可靠开发前基准，不能声称回到那个状态。E 盘迁移前153,374,199,808 B→迁移后131,664,601,088 B；最终本轮7项可重建试验临时产物回收2,053,057,620逻辑B，E盘可用133,642,493,952 B。实际 E 净变化还包括尚需保留的构建和交付项。

最大剩余系统大户（全卷扫描时）：Windows 59.52GiB、Program Files 35.86GiB、ProgramData32.90GiB；用户 ScreenSketch 包19.90GiB可能为截屏/录屏；NVIDIA缓存8.60GiB、D3DSCache8.20GiB归属多程序，均保留；共享 Gradle C缓存6.66GiB+wrapper2.91GiB、Rust toolchains1.05GiB、Cargo registry0.55GiB也保留。保留NefKon原始授权配对RAW、模型、运行时、历史APK、原始照片、用户工作区以及私有证据。没有清理用户文件、系统设置、共享工具或来源不明的缓存。

全部证据、迁移和逐批恢复清单：target/Open-Denoise-Benchmark/Performance-20261231-r27/。详细 C 路径与来源/目标哈希只留本机，未进入Git。E盘归档在该目录的 legacy-C-dev-evidence/，模型实验室保留迁移指引。后续独立构建、测试证据及临时工作使用 E:\Dev-tmp\Temp，Android SDK/Gradle 已使用 E:\Dev-tmp\Android\Sdk 和 E:\Dev-tmp\Gradle；禁止把新大批 RAW、工具链、临时实验输出写入C盘；不擅自迁移共享工具链和用户数据。