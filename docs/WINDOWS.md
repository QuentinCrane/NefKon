# Windows 安装与卸载

[首页](../README.md) · [快速上手](GUIDE.md) · [验证记录](PREVIEW.md)

## 选择版本

| 文件名后缀 | 用途 |
| --- | --- |
| `-setup.exe` | 中文向导，装到当前用户目录，创建开始菜单入口并登记到 Windows 已安装应用 |
| `-portable.zip` | 解压运行，含桌面端、命令行工具和项目文档。默认仍使用当前账户的设置目录 |
| `-SHA256SUMS.txt` | 安装包与便携包的 SHA-256，用于核对文件内容 |

本次提供本地预览构建，未作 Authenticode 签名。仅运行来源可信且哈希匹配的文件。哈希只能检验文件是否与清单一致。请勿关闭系统防护。无需安装 NX Studio 或尼康 SDK。

在包所在目录执行 `Get-FileHash .\NefKon-*-windows-x64-setup.exe -Algorithm SHA256`，与同一版本的清单逐字核对。便携版先解压整个目录，再运行 `nefkon.exe`。希望便携版单独保留设置时，可在解压目录运行以下命令。

```powershell
.\nefkon.exe --settings-dir "$PWD\Settings"
```

## 安装和更新

实测预览版 9 可读取预览版 8 的高级导出待办。启用嵌入 XMP 时，队列会保存准备导出时的文字内容。设置目录中的 `xmp-presets.toml` 保存独立预设。新版队列可能包含旧版不认识的字段，回退前请先完成或放弃待办，再备份设置和配方。

先保存调整并退出程序。默认位置为 `%LOCALAPPDATA%\Programs\NefKon Preview`，首次安装请使用新的专用目录。开始菜单的 NefKon Preview 文件夹含主程序和快速上手说明。安装器不接管照片格式的默认打开方式。

重复运行安装包可覆盖同一目录中的程序文件。更换安装目录前请先卸载。切换版本前建议备份照片旁的 `NefKon Edits`、`NefKon Versions`、`NKSC_PARAM`、独立 XMP 及 `%LOCALAPPDATA%\NefKon`。请确认旧版本能识别当前配方再考虑回退。当前未提供自动更新。[照片关联、模式和原旁文件备份](EXPOSURE_SYNC.md)保存在设置目录的 `ExposureSync` 中。预览版 3 的关联升级后仍只同步曝光。旧版无法处理新版选片关联。回退前请先在新版解除这类关联。回退不会还原已写入的旁文件。

## 卸载和保留数据

在 Windows「设置 → 应用 → 已安装的应用」中找到 NefKon Preview (x64) 并卸载。未登记的用户文件、照片、配方、导出结果和设置目录会保留。便携版退出后可自行移走程序目录，先确认其中没有照片和个人设置。

## 从源码生成安装包

先完成[开发环境](DEVELOPMENT.md)配置，再准备 PowerShell 7.2+ 和含简体中文语言文件的 NSIS 3。使用 Windows x64 MSVC 构建。在仓库根目录运行以下命令，将编译器路径改为本机实际位置。

```powershell
.\scripts\package-windows.ps1 -MakeNSIS 'C:\Program Files (x86)\NSIS\makensis.exe'
```

默认输出到 `artifacts\windows`。同名产物已存在时用 `-OutputDirectory` 指定新目录。图标与向导图已在仓库中，重建时运行 `scripts\make-icon.ps1`。打包脚本只接受预览版本号，先构建锁定版本，再从白名单复制文件、汇总依赖声明并生成校验值。

打包时会在临时目录解压便携包，核对文件清单、字节数、SHA-256、可执行文件和文档相对链接。也可以单独复测已生成的本机包。比对本次编译产物时保留 -CompareBuild 参数。

```powershell
.\scripts\check-portable.ps1 -Archive (Get-Item .\artifacts\windows\NefKon-0.1.0-preview.11-windows-x64-portable.zip).FullName -CompareBuild .\target\release
```

在没有安装 NefKon Preview 的测试账号上运行下列命令。脚本在临时目录中安装、重复安装、运行并卸载程序，检查快捷方式、版本、文件哈希和用户文件。它会短暂注册当前用户的卸载项。可另传 `-PreviousSetup` 验证已知旧包到当前包再返回旧包的安装流程。

```powershell
.\scripts\check-windows.ps1 -Setup (Get-Item .\artifacts\windows\NefKon-0.1.0-preview.11-windows-x64-setup.exe).FullName
```

安装包带有第三方清单与依赖附带的许可文本。公开分发前仍需复核第三方声明、字体、rawler 的源码与重新链接安排，以及正式版验收条件。项目许可留待决定。
