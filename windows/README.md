# NefKon · Windows

桌面入口在 [crates/app](../crates/app)，桌面系统集成在 [crates/desktop](../crates/desktop)，本目录的 [packaging](packaging) 保存 Windows 安装程序、图标与首启说明。保留仓库根目录的脚本入口。

在仓库根目录使用 PowerShell 7。

```powershell
cargo run --locked -p nefkon --release
pwsh -File scripts/package-portable.ps1
pwsh -File scripts/package-windows.ps1
```

安装包依赖 NSIS。详见 [Windows 开发说明](../docs/WINDOWS.md)。
