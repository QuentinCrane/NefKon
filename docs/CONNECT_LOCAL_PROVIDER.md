# 在 NefKon 中接入 Nikon SDK

Windows 的安装版和便携版使用同一个 NefKon；安装后可以直接用 Rust 引擎修图。如果喜欢尼康原厂显影，可以按下面四步接入一次。

## 1. 准备本地 SDK

在 [Nikon Image SDK 下载入口](https://sdk.nikonimaging.com/apply/selectcategory) 选择 Operations for NEF/NRW files (RAW image)，按[官方步骤](https://sdk.nikonimaging.com/apply/guide)完成你有授权的下载和安装/解压。

再准备能够与 NefKon 连接的 RGB16 适配器：它将 NefKon 的显影请求转交给本地 SDK。已有兼容适配器时，下面两种形式任选其一。

| 文件 | 准备方式 |
| --- | --- |
| EXE | 兼容的 64 位 nefkon-local-render.exe / nefkon-local-render-*.exe / NefKon-local-provider-*.exe，放在它所需的 SDK 运行库旁 |
| ZIP | 将一个上述适配器 EXE 和它声明的运行库直接放在压缩包根目录（不套文件夹），最多 17 个文件、512 MiB |

如果手头只有官方 SDK 安装包，先安装 SDK，再准备适配器。官方包本身和 NefKon 适配器是两种东西。

## 2. 在 NefKon 中选择

1. 打开任意 RAW，在右侧点击 **接入 SDK…**，也可以从 **编辑 → 选项 → 处理与元数据** 进入。
2. 找到 **可选原厂 SDK 接入**，点击 **浏览适配器**，选择准备好的 ZIP 或 EXE。
3. 勾选本地组件使用授权，点击 **验证并接入**。
4. 看到成功反馈和 SDK 版本后重新打开 NefKon。自动显影模式会在照片和设置受支持时使用原厂引擎。

ZIP 会保存到当前用户的独立组件目录；EXE 会记住现在的位置。以后升级 NefKon，直接覆盖安装即可，无需再选择一遍。

## 3. 准备自己的适配器（已有授权源码）

便携包及安装目录包含 Build-Local-Provider.ps1。已经拥有符合下面 NefKon RGB16 协议、可合法本地构建的 Cargo 工作区时，可以直接这样构建并注册：

    pwsh -File .\Build-Local-Provider.ps1 -Workspace "C:\path\to\your-adapter" -RuntimeDirectory "C:\path\to\your-sdk-runtime" -Bin nefkon-local-render

脚本会离线构建你指定的适配器，把结果放在你指定的运行库目录，然后由 NefKon 校验注册。如果希望保留原有连接，先不要选替换；明确更换时加入 -ReplaceConfig。

## 4. 以后怎么更新、切换

- NefKon 更新：正常运行新的统一安装器，已经接入的组件和版本校验会保留。
- 换 SDK 或适配器：在设置中重新选择，验证后重启。
- 暂时不用：点击「断开本地 SDK」，重启后恢复 Rust 引擎。
- 移除自己导入的 ZIP：先断开并关闭应用，再按设置目录中的 local-provider/bundle-* 路径删除对应组件；EXE 原目录由你自己管理。

### 遇到问题

- **选了官方 SDK 安装程序**：在官方流程完成安装/解压，选择与 NefKon 兼容的适配器。
- **ZIP 格式不对**：直接压缩适配器和它声明的文件；不包含额外安装程序或子目录。
- **文件移动、版本变化或校验失败**：将适配器和依赖放回原位置，或在设置中重新接入。
- **照片或调整不支持**：自动模式显示实际的 Rust/原厂引擎；严格原厂模式会报告不支持。

当前项目公开候选不随附专有 SDK 或私有适配器；拥有适配器源码的用户可自行构建，其他用户仍可完整使用独立 Rust 引擎。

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

The host checks actual PE architecture, runtime version, compatibility
handshake and SHA-256. Fingerprints are not a substitute for a vendor
signature or the user's authorization. Official vendor installers are not run
by the file-selection workflow.

Public package remains a release candidate pending the application's own
license choice and review of third-party code/model licenses. LGPL-2.1 rawler
notices and corresponding source/relinking instructions are separate from
Nikon SDK terms. Embedded fonts retain their license texts.
