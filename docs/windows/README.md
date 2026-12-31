# Windows 安装、升级与打包指南

[返回首页](../../README.md) · [上手指南](../GUIDE.md) · [预览版说明](../PREVIEW.md)

从[项目首页](../../README.md#下载)下载 Windows x64 预览版。安装版适合日常使用，便携版附带命令行工具和离线文档。两种版本都可以独立运行。

---

## 1. 选择发行包

| 文件后缀 | 适用场景 | 说明 |
| --- | --- | --- |
| `-setup.exe` | 日常使用 | 简体中文安装向导，安装到当前用户目录，创建开始菜单快捷方式并注册到 Windows「已安装的应用」 |
| `-portable.zip` | 移动试用 / U 盘携带 | 解压即用，包含主程序 `nefkon.exe`、命令行工具 `nefkon-lab.exe` 与全套离线文档 |
| `-SHA256SUMS.txt` | 完整性校验 | 记录同批次安装包与便携包的 SHA-256 哈希值 |

Windows 预览版未签名，请在运行前核对下载文件的 SHA-256。

### 校验安装包完整性

在安装包所在目录运行以下 PowerShell 命令，并与同版本的 `-SHA256SUMS.txt` 逐字核对：

```powershell
Get-FileHash .\NefKon-*-windows-x64-setup.exe -Algorithm SHA256
```

### 便携版独立配置模式

便携版默认仍使用当前用户的设置目录（`%LOCALAPPDATA%\NefKon`）。如果希望将所有配置独立保存在解压目录中，便于整包带走，可附加 `--settings-dir` 参数启动：

```powershell
.\nefkon.exe --settings-dir "$PWD\Settings"
```

---

## 2. 安装、升级与版本回退

### 首次安装
- 默认安装目录为 `%LOCALAPPDATA%\Programs\NefKon Preview`，无需管理员权限。
- 首次安装请选空文件夹。系统保留原有的图片打开方式。
- 确认安装位置后点击「安装 NefKon」，完成后点击「启动 NefKon」。安装界面使用 Windows 的 .NET Framework 4.8 和 WPF，主程序独立运行。开始菜单只添加主程序。命令行工具、快速上手和完整文档随便携版提供。

### 原地升级
1. 保存调整，退出 NefKon 并等待 `nefkon-lab.exe` 运行结束。若程序文件被占用，安装程序会在替换文件前中止。
2. 升级时将移除旧安装包附带的命令行工具及快速上手文件。运行新版 `-setup.exe`，点击「更新 NefKon」。照片和个人偏好保留在原位置。
3. 如需更换安装目录，请先卸载旧版本再重新安装。

### 回退旧版本前的注意事项

Preview 17 基于主工作区，未合并主题实验分支的自定义壁纸、主题与窗口布局。使用该分支的用户可先解压便携包并指定单独的设置目录。旧版本可能无法读取写有 `adjustment_layout` 的偏好文件。

切换版本前，建议先备份照片旁的 `NefKon Edits`、`NefKon Versions`、`NefKon Metadata`、`NKSC_PARAM` 以及设置目录 `%LOCALAPPDATA%\NefKon`：

- **批量导出队列**：新版支持向前读取旧队列（例如 Preview 9 可续跑 Preview 8 的高级导出待办），但旧版可能无法解析新版写入的字段。回退前请先完成或放弃待处理的导出队列。
- **机内观感估算**：启用过[机内观感估算](../CAMERA_FIT.md)的配方含新增字段；如需回退到更早版本，请先移除估算并重新保存。
- **Z30 旁文件同步关联**：关联状态与原旁文件备份保存在 `%LOCALAPPDATA%\NefKon\ExposureSync`。旧版（如 Preview 3）仅识别曝光关联，无法处理新版新增的选片关联；回退前请先在新版中解除选片关联（回退程序本身不会撤销已写入旁文件的修改）。
- **XMP 预设库**：独立保存在设置目录的 `xmp-presets.toml` 中。

---

## 3. 卸载与数据保留

打开 Windows **设置 → 应用 → 已安装的应用**，找到 **NefKon Preview (x64)** 点击卸载。

卸载程序**只会移除 NefKon 自身程序文件与快捷方式**，以下数据均完整保留：
- 你的全部原始照片与导出成片（`NefKon Exports`）
- 独立调整配方（`NefKon Edits`）、版本（`NefKon Versions`）与元数据（`NefKon Metadata`）
- 个人偏好、预设库与同步备份（`%LOCALAPPDATA%\NefKon`）

便携版直接退出程序后删除解压目录即可（删除前请确认目录内没有存放个人照片或独立 `Settings` 文件夹）。

---

## 4. 从源码构建安装包

如需在本地打包预览版安装程序与便携压缩包，请先完成[开发环境配置](../DEVELOPMENT.md)，并准备 **PowerShell 7.2+** 与包含简体中文语言包的 **NSIS 3**。

在仓库根目录执行（请将 `-MakeNSIS` 替换为本机实际路径）：

```powershell
.\scripts\windows\build-edition-binaries.ps1 -TargetDirectory .\target\windows-release
.\scripts\windows\package-unified.ps1 -BuildDirectory .\target\windows-release\release -OutputRoot .\artifacts\windows\local\1.0.0 -MakeNSIS 'C:\Program Files (x86)\NSIS\makensis.exe' -EvidenceDirectory .\target\windows-release\packaging
```

打包流程说明：
- 本地构建输出到 `artifacts\windows\local`，与仓库中的下载包分开存放；若目录中已有同名文件，脚本会拒绝覆盖，可通过 `-OutputDirectory` 指定新路径。
- 脚本会以 `--locked` 编译 release 版本，核对两个程序的 x64 架构，汇总第三方声明，检查便携版的文件清单、哈希和文档链接。安装程序编译完成后，安装版、便携版与 `SHA256SUMS.txt` 才会写入输出目录。
- 应用图标使用仓库内的 `packaging/windows/nefkon.ico` 与 `assets/icons/nefkon.png`，与 macOS 共享 `assets/icons/nefkon.svg` 源文件，无需在构建时重新生成。若维护者需更新图标，可安装 Node.js 与 librsvg（`rsvg-convert`），运行 `scripts\windows\make-icon.ps1`；macOS 上执行 `node scripts/common/make-icons.mjs` 可同时更新 ICNS。
- 打包脚本调用系统 .NET Framework 的 64 位 C# 编译器，将 WPF 界面、调色对比图、共享图标和 NSIS 安装程序封装进一个 EXE。安装过程无需联网。

### 独立复测打包产物

校验便携包与当前编译产物一致性：

```powershell
.\scripts\windows\check-portable.ps1 `
  -Archive (Get-Item .\artifacts\windows\local\NefKon-0.1.0-preview.17-windows-x64-portable.zip).FullName `
  -CompareBuild .\target\release
```

在未安装 NefKon Preview 的测试账户下验证安装、覆盖安装、启动与卸载全流程（传入 `-PreviousSetup` 可同时验证跨版本升级与回退）：

```powershell
.\scripts\check-windows.ps1 `
  -Setup (Get-Item .\artifacts\windows\local\NefKon-0.1.0-preview.17-windows-x64-setup.exe).FullName
```

> **再分发提示**：公开分发二进制包前，仍需人工复核第三方组件许可（尤其是 LGPL-2.1 的 `rawler` 重新链接与源码提供要求）、字体授权及正式版验收条件。
