# NefKon 软件工程设计原则：高内聚、低耦合

## 目标

后续 Windows / macOS / Android 的功能演进以清晰接口、可测试业务逻辑、可替换实现及稳定依赖方向为优先。优先小步迁移，对现有用户功能做回归，而非为追求形式统一一次性重写整个应用。

## 依赖与职责边界

```text
平台界面 (desktop / Android)
     ├─ UI controller / presentation（输入、状态投影、动效、可访问性）
     ├─ application workflow（任务、取消、保存、版本、导出协调）
     └─ domain/engine API（Edits、Prepared、Registry、AiControl、Progress）
                    ├─ pure render/decode/math/recipe validation
                    ├─ replaceable AI provider/runtime + bounded cache
                    └─ explicit filesystem/native adapters
                           ├─ Windows worker Job Object
                           ├─ Windows file transaction adapter
                           └─ Windows/macOS shell/window/codec/print adapters
```

- `nefkon-core` 不依赖桌面 UI 和 Android UI。领域配方、文件事务策略、解码及渲染逻辑保持可从测试/CLI调用；继续保留 `forbid(unsafe_code)`。平台必需 FFI 封装于小范围适配 crate，暴露有语义的安全接口，不向上层暴露 HANDLE 或 COM 细节。
- `apps/desktop` 负责工作区和事件投影，不在 UI 线程运行整幅解码、模型推理、GPU等待、文件持久化、目录全量扫描。异步 job 回传带 request id、照片身份及结果状态的消息，过期任务不能提交结果。不要把状态锁、输入锁、渲染和磁盘操作叠在一起。
- `Registry`/`Prepared` 为显示与导出提供统一接口。模型 provider、运行时、权重校验及硬件路径应可替换；平台差异与当前模型特殊输入契约不泄露到界面控件。推理/渲染的原片和缓存指纹必须区分；不以 UI 显示缓存替代完整输出校验。
- `AiControl` 管理真实进度和取消；子进程生命周期、日志管道、Job Object/OS资源只由 runtime 层负责。保存、单文件复制、移动、配方等事务以无覆盖、可验证来源、明确回滚/恢复边界为核心；不要在界面中拼路径或直接修改原片。
- GPU/CPU、Windows WIC、macOS Metal、纯Rust实现都属于可替换优化路径。只有证据证明支持的输入才进入快路径；其余稳定回退，不能为统一接口牺牲色彩正确性、异常处理或照片安全。
- 记录用户选择与状态使用本地、有限大小、有版本的结构。模型及缓存不得混入用户源照片库、不得强制上传数据或自动重新许可上游模型。

## 变更质量门槛

1. 优先以接口契约、小型状态机、有限缓存和明确所有权表达职责，不通过散布平台条件避开已有可移植逻辑。共享纯Rust功能应有各平台相同的测试。
2. 零依赖优先不是目标；引入必要依赖需说明功能和许可，避免加重复UI/渲染栈。UI优化保留已有无障碍语义和系统交互。
3. 新增 API 的最小参数、返回值和错误语义应明确。不同模块之间不直接写入内部字段；通过 command/event、trait 或 repository 接口传递，避免大型全局单例。
4. 涉及渲染性能必须有代表性样例、冷/热前后对照、颜色/像素正确性验证；涉及输入/窗口变更需有数学及实际事件回归；涉及文件事务必须有冲突、取消、掉线、重试或故障注入测试，不在真实用户资料上试验。
5. 跨平台修改保持共同语义；当前不可连接硬件标记未实测，不用“理论支持”代替实机证据。最终需要逐步完善 CI 各平台测试矩阵。
6. 关联问题用小而可审阅的变更及本地回退点验证；不把分支历史、安装包、权重、个人样片、缓存或签名材料无意提交。

## 本轮已落实的模块解耦

- 将 Windows 进程树生命周期和无覆盖文件操作分别隔离到 `crates/windows-worker-job`、`crates/windows-file-ops`，核心业务模块保持安全Rust；独立真实venv/文件冲突回归验证。Windows WIC 解码独立于缩略图 UI；平台文件身份、DPI、打印、外部打开经 `nefkon-desktop` 安全API。
- AI 热强度依据不可变模型/原片身份和 bounded pair 重用，进度取消通过 `AiControl`；无需重新调用界面或重新解全RAW。`Prepared` 新增可选 CPU显示路径，符合接口替换、与完整显影逐像素等价，用户的编辑配方语义不变。
- 目录读取复用 `FolderReader`，保存层仍负责冲突和路径验证；缩略图统一合并各窗需求；工具习惯落盘与照片信息/GPS读取移出同步 UI 线程。
- Window chrome、motion、tool order/habits、jobs、renderer 有独立测试；Windows与macOS原先共享的纯Rust预览、预读与纹理更新条件解除。将桌面ThinLTO构建配置与Android release profile隔离，保留WGPU并退出不用的Glow窗口栈。

## 后续技术债（按风险小步处理）

- `Workspace/main.rs` 仍承担许多调度和布局，适合先将 ViewerController、AiDenoiseCoordinator、InspectorInfo 与 EditHistory 拆为独立状态/控制器，使用类型化 Command/Event；逐步替换 UI 直接修改 `Edits`/任务代数的散布位置，而非一次重写全应用。
- 进一步把各平台模型下载/选择、验证、运行时与设备策略独立为 provider service，并明确模型/代码版本迁移、热缓存生命周期和运行时资源预算。保证许可证和模型输入契约不被掩盖。
- 界面线程与 Worker 之间继续使用有界队列、可取消协议和错误边界。持续补任务销毁/非正常终止、离线媒体、资源耗尽、并发替换、部分失败等故障用例。
- 保持纯CPU快路径和完整质量参考；GPU compute/WGSL、新模型或进一步LCH近似只在独立实验通过图像质量与实测收益时接入，不因架构统一默认替换。

完整当前复现、量化结果和未验证的硬件情况见 `WINDOWS_AUDIT_FIX_MATRIX.md`。此文档是后续开发约束，不代表已经消除全部历史耦合。