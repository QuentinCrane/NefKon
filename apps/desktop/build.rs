use std::{env, fs, path::PathBuf, process::Command};

fn main() {
    println!("cargo:rerun-if-changed=../../packaging/windows/nefkon.ico");
    println!("cargo:rerun-if-env-changed=RC");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows")
        || env::var("CARGO_CFG_TARGET_ENV").as_deref() != Ok("msvc")
    {
        return;
    }
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    // Pre-window process DPI awareness is required for the startup geometry query.
    // Keep the normal linker-generated asInvoker UAC fragment and merge settings.
    let manifest = out.join("nefkon-settings.manifest");
    fs::write(&manifest, r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <application xmlns="urn:schemas-microsoft-com:asm.v3">
    <windowsSettings>
      <dpiAware xmlns="http://schemas.microsoft.com/SMI/2005/WindowsSettings">true/pm</dpiAware>
      <dpiAwareness xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">PerMonitorV2,PerMonitor</dpiAwareness>
      <longPathAware xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">true</longPathAware>
    </windowsSettings>
  </application>
</assembly>"#).unwrap();
    println!("cargo:rustc-link-arg-bin=nefkon=/MANIFEST:EMBED");
    println!(
        "cargo:rustc-link-arg-bin=nefkon=/MANIFESTINPUT:{}",
        manifest.display()
    );
    println!("cargo:rerun-if-changed=../../packaging/windows/VERSION");
    let version = include_str!("../../packaging/windows/VERSION").trim();
    println!("cargo:rustc-env=NEFKON_WINDOWS_VERSION={version}");
    let numeric = format!("{},0", version.replace('.', ","));
    let script = out.join("nefkon.rc");
    let resource = out.join("nefkon.res");
    fs::write(
        &script,
        format!(
            r#"
1 ICON "../../packaging/windows/nefkon.ico"
1 VERSIONINFO
 FILEVERSION {numeric}
 PRODUCTVERSION {numeric}
 FILEOS 0x40004
 FILETYPE 1
BEGIN
 BLOCK "StringFileInfo"
 BEGIN
  BLOCK "040904B0"
  BEGIN
   VALUE "CompanyName", "QuentinCrane\0"
   VALUE "FileDescription", "NefKon RAW Photo Workspace\0"
   VALUE "FileVersion", "{version}\0"
   VALUE "InternalName", "nefkon\0"
   VALUE "OriginalFilename", "nefkon.exe\0"
   VALUE "ProductName", "NefKon\0"
   VALUE "ProductVersion", "{version}\0"
  END
 END
 BLOCK "VarFileInfo"
 BEGIN
  VALUE "Translation", 0x0409, 1200
 END
END
"#
        ),
    )
    .unwrap();
    let rc = env::var_os("RC")
        .map(PathBuf::from)
        .or_else(|| {
            let bin = PathBuf::from(env::var_os("ProgramFiles(x86)")?).join("Windows Kits/10/bin");
            fs::read_dir(bin)
                .ok()?
                .flatten()
                .map(|d| d.path().join("x64/rc.exe"))
                .filter(|p| p.is_file())
                .max()
        })
        .unwrap_or_else(|| "rc.exe".into());
    let result = Command::new(rc)
        .args(["/nologo", "/fo"])
        .arg(&resource)
        .arg(script)
        .status()
        .expect("Install Windows SDK or set RC to rc.exe");
    assert!(result.success(), "Windows resource compilation failed");
    println!("cargo:rustc-link-arg-bin=nefkon={}", resource.display());
}
