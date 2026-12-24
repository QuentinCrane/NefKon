# NefKon 独立显影与可选外部 Provider

本次架构在共享 Rust 核心中实现，程序与 CLI 共用同一注册、选择和显影路径。目前仅有真正可运行的 Rust provider；外部 provider 是接口，不是现成的尼康程序。

## 契约

`nefkon-core::engine` 内含 `Provider`、`Prepared`、`Registry`、`Selection`、`Source`、`Mode` 和 `Quality`。Host 可在获许可的前提下显式注册一个可选 provider，不加载任意 DLL，不凭文件名发现外部程序。Provider 接收原始照片路径、输入支持判断、预览/全分辨率要求；Prepared 保留自己的显影数据并从完整的独立 Edits 配方渲染。输出契约是编码 sRGB 的 RGB16；任何外部引擎如果不能提供该明确工作空间或不能正确表达某项调整，必须标明不支持，不能伪装成可用。不同目标色彩工作空间未来需要扩展契约。

- Independent：始终执行共享 Rust provider。
- Auto：已注册且声明支持该原始文件/调整时才使用外部 provider；没有注册或不支持则显式回退到 Rust。正常运行过程中出现解码或显影失败是错误，不自动隐藏。
- AlternateRequired：没有合适外部 provider 时拒绝渲染，不生成文件。
- 选择结果含 provider 标识与回退原因。GUI 预览、单张导出、批量最后状态与无界面诊断均标出实际来源；批量点击时冻结所选模式和各照片配方。
- 这里的模拟 provider 只用于 Rust 单元测试，不能证明存在真实原厂引擎。真正的扩展还需要许可、安装/卸载、独立隔离、工作空间、版本绑定、错误隔离、全部工具能力及逐像素验证。

## 开源及许可边界

默认程序的源代码、二进制和运行过程不含尼康 SDK、文档或专有算法。尼康官方 NEF/NRW SDK 的现行申请协议存在对独立 NEF 软件开发/分发与保密内容的限制；本项目未将 SDK 集成进源码、构建或程序运行路径。不能以用户自行下载、只开源 Rust 代码或独立插件为名规避适用的条款。在明确得到合适的书面许可之前，不实现其专有 API 的适配器，不使用保密资料进行复现。研究仅使用公开格式/通用算法以及合法取得的本机工坊普通输出对照。未来是否允许注册外部 provider 与是否达到技术零误差分别验收。

## 逐张估算

独立引擎可选用本张 RAW 内嵌预览[估算机内观感](CAMERA_FIT.md)。估算不加载外部引擎，也不读取原厂 TIFF。默认关闭，启用后参数存放在独立配方的 `edits.camera_fit`，不会随批量粘贴或导入复制到其他照片。

## 验收

`scripts/check-engines.ps1` 从独立 NEF 副本验证 explicit Rust/auto 输出相等、strict 模式无引擎时失败，原图哈希不变；可选 `-ReferenceRoot` 指向使用者合法生成的 NX 0/+1 EV 参考 TIFF。该脚本对预期未通过的原厂对照仍调用严格 `compare`，没有改为容差。真实 GUI 回归由 `scripts/check-gui-trial.ps1` 负责。正式版仍以 PLAN.md 中全部条件为门槛。
