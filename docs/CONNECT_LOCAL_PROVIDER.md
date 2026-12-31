# 可选本地 RAW SDK 接入（Windows x64）

NefKon 默认使用内置独立 Rust 显影，无需任何原厂 SDK。公开发布候选包不包含 Nikon SDK、任何原厂 DLL、私有适配器实现、不包含照片或模型。

如果你依法取得 Nikon 的 NEF/NRW Image SDK，且有经授权的、与本项目兼容的本地 RGB16 适配器，可在 NefKon 的「设置 → 处理与元数据 → 可选原厂 SDK 接入」选择其 EXE，点击验证并接入，重新启动后进入本地显影。设置中可断开并继续使用独立引擎。适配器必须与其合法获得的运行时放在同一用户选定目录。当前已验证的私有适配器配套实际 PE 文件版本为 1.47.0.3000；其他版本必须通过相应适配器握手与测试，不能用同名 DLL 直接替换。

官方获取：https://sdk.nikonimaging.com/ （NEF/NRW Image SDK）。
请自行阅读并决定是否接受 Nikon 的条款。NefKon 不会替你接受条款、登录、下载或重新分发 SDK。官方 SDK 自身不包含 NefKon 的 RGB16 进程协议，因此 **仅下载 SDK 不能自动完成接入**。需另有适配器；其源码或二进制的使用和分享必须获得相应权利。

## 从自己的授权适配器源码本地构建

公开包提供 Build-Local-Provider.ps1。这个脚本不含 SDK 专有代码，也不会复制 SDK DLL、联网或获取协议许可。它仅调用你指定的本地 Cargo 工作区（需具有兼容适配器 bin target），使用离线锁定构建，将你自己的编译产物放入你指定的、已存在的 SDK 运行时目录，再由公开 NefKon CLI 验证和注册。构建会运行你选择的源码及其本地构建脚本，因此请只使用可信且有权使用的源码。默认不覆盖已有不同适配器文件或配置。

PowerShell 示例（替换为你自己的本地路径）：

    .\Build-Local-Provider.ps1 -Workspace "C:\path\to\your-authorized-adapter" -RuntimeDirectory "C:\path\to\your-sdk-runtime" -Bin nefkon-local-render

按照提示重启 NefKon。如要更换现有接入配置，明确加 -ReplaceConfig。无需改动 SDK 内容。

## Vendor-neutral process contract

This contract describes NefKon's own host protocol, not Nikon's C ABI.
For explicit enrollment launch the adapter with --nefkon-provider-info-v1 OUTPUT.
The adapter writes a bounded UTF-8 TOML manifest, schema=1, adapter_name,
adapter_version, render_protocols=[1,2], runtime_name (DLL basename),
runtime_version (four numeric PE version components), required_files (unique
basenames including runtime_name). Host checks actual x64 PE architecture,
runtime PE file version, actual file presence and SHA-256 for the adapter
and declared dependencies. The adapter should check that its runtime actually
opens before reporting success. No photos are sent during enrollment.

Render argument v1: --nefkon-render-v1 RAW EV MAX_EDGE ICC OUTPUT.
Argument v2: --nefkon-render-v2 RAW EV MAX_EDGE ICC OUTPUT OPTIONS.
RAW is a host-created isolated copy; EV is a decimal exposure compensation;
MAX_EDGE is 0 for original dimensions; ICC is the target ICC file; OUTPUT
must be created by the adapter without overwrite. Output starts with the seven ASCII bytes NFRGB16 followed by one NUL byte (8 bytes total, NFRGB16\0), then little-endian
width, height and ICC-byte-count u32, exact ICC bytes, packed RGB16 LE samples.
The host validates dimensions, profile, length and source stability. OPTIONS
is a small UTF-8 newline-separated semantic key=value file; unsupported
options must cause non-zero exit without a published partial output.
Semantic v2 options are plain names, not vendor ABI constants. Optional keys:
wb, kelvin, picture, adl, process, tint, pc-contrast, pc-saturation,
pc-brightness, pc-hue, pc-sharpness, pc-clarity, pc-mid-sharp,
flex-tone (6 comma-separated integers), flex-mixer (24), flex-grading (9),
flex-shared (2), nr, dehaze, portrait (pair), grain (intensity,size).
Only implement controls verified for your adapter and input; a missing key
keeps its native default. The host's native_raw, flexible_color and
native_detail modules define the semantic mapping and bounds. Do not
pretend that an unsupported value was applied.
Do not implement this contract by redistributing restricted vendor headers,
runtime, copied sample implementations or code of uncertain licensing.

The host never automatically starts an adapter unless an explicit user
configuration or private local installer manifest exists. Fingerprints are
rechecked on startup; when the adapter or runtime changes, revalidate it.
Automatic mode can fall back visibly to Rust if a selected photo/setting is
unsupported; strict mode rejects rather than silently changing engines.

### Optional native readback (capability protocol v1)

An adapter may also implement:
```
--nefkon-probe-v1 RAW OUTPUT OPTIONS
```
RAW is an isolated copy. OPTIONS contains only the selected process, white
balance and Picture Control mode (not individual slider overrides). OUTPUT
is a newly created UTF-8 TOML file (max 16 KiB, schema=1) describing only
actually available controls and current readbacks. The public
`native_capabilities::Capabilities` struct defines the format:
`color_process`, `wb_kelvin`, `wb_ranges` ([mode ID, min/max/default K]),
`picture_modes` (stable host IDs), `tint` and `pc_*` ([current, min, max, step]),
optional Flexible Color baseline arrays, `adl_available`, `nr_available`,
`dehaze`, `portrait` and `grain`. Omit unsupported or unknown readbacks.
Absence disables fresh optional activation; do not insert fabricated zeros.
The host performs a separate cancellable probe and keys its bounded cache
by file identity and selected processing mode. The older render-only
protocol still works; it cannot provide new readback-dependent controls.

Automatic mode supports native RGB16 base development followed by explicitly
independent sRGB raster adjustments (curves, tonal effects, crops and other
post-process tools). A native-only full export can render directly to the
target ICC; hybrid output uses a single target conversion after raster
adjustments. Sensor-domain independent RAW/AI denoise or explicit independent
camera calibration still uses Rust. The effective provider is shown; strict
alternate mode rejects independent raster or sensor edits rather than
silently mixing engines.

### Unified Windows package / 统一安装包

Windows current packaging command (SDK-free only):

    pwsh -File scripts/windows/build-edition-binaries.ps1 -TargetDirectory target/windows-release -Jobs 6
    pwsh -File scripts/windows/package-unified.ps1 -BuildDirectory target/windows-release/release -OutputRoot artifacts/windows/local/1.0.0 -MakeNSIS C:/path/to/makensis.exe -EvidenceDirectory target/windows-release/packaging
    pwsh -File scripts/windows/export-release-source.ps1 -BuildDirectory target/windows-release/release -OutputDirectory artifacts/windows/local/1.0.0/corresponding-source

The existing release updater expects canonical NefKon-X.Y.Z-windows-x64-setup.exe
asset names and a newer numeric version on future signed-off releases. Builds
sharing 1.0.0 are local test revisions and can be installed manually in place.
The previous dual-edition scripts and packages are retained only as historical
test/rollback artifacts, not current release commands.
Only one SDK-free Windows setup and matching portable ZIP are produced.
The modern WPF wizard wraps the same silent NSIS file-install engine.
Your explicit provider selection is stored under the user's NefKon settings
directory, separately from the application installation; ordinary updates and
uninstall retain the provider setting and locally imported files.
The settings panel can explicitly disconnect the SDK without deleting any
user-owned runtime. Previously registered private-edition settings and a
validated legacy local manifest may be migrated if no unified selection
exists; explicit disabled or invalid selections never activate another SDK.

在设置中选择自己已取得授权的兼容适配器 ZIP 或 EXE。
直接 EXE 必须是 nefkon-local-render.exe / nefkon-local-render-*.exe /
NefKon-local-provider-*.exe 兼容适配器，而非官方 SDK 安装程序。
选择 EXE 会注册现有路径，因此请保留原文件；ZIP 会导入到固定的当前用户
配置目录下 local-provider/bundle-*。ZIP 是平面目录结构，最多17个
文件，含一个上述适配器和它声明的运行库（总量不超过512 MiB）。
禁止目录穿越、重复文件名和非适配器 EXE。导入时由用户确认授权，
校验 x64 PE、协议及实际 SDK PE 版本，并保存各文件 SHA256；这不是
数字签名认证或原厂授权证明。官方安装程序不会被启动、解包或代接受协议，
官方裸 SDK 仍需要用户自行取得兼容适配器。请只接入可信来源。
若确需删除本地导入的组件，先断开、关闭 NefKon，再仅删除你自己选中的
对应 local-provider/bundle-* 目录，其他外部 SDK 不受影响。

Public package remains a release candidate pending the application's own
license choice and review of third-party code/model licenses. LGPL-2.1 rawler
notices and corresponding source/relinking instructions are separate from
Nikon SDK terms. Embedded fonts retain their license texts.
