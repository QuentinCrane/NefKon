//! Explicit local provider enrollment. User-selected executables are never
//! downloaded, scanned for, or started as part of an unauthorised install.
//! Vendor runtimes are installed separately and never linked into the host.
use crate::{Result, decode};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeSet,
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant},
};

#[cfg(target_os = "macos")]
pub(crate) mod macos;
#[cfg(target_os = "macos")]
pub use macos::register_selected;
#[cfg(target_os = "macos")]
use macos::runtime_version;
#[cfg(windows)]
use nefkon_windows_file_ops::pe_file_version as runtime_version;

pub(crate) fn run_worker(
    cmd: &mut Command,
    timeout: Duration,
    cancelled: &dyn Fn() -> bool,
) -> Result<std::process::ExitStatus> {
    #[cfg(windows)]
    let (job, mut child) = nefkon_windows_worker_job::Job::spawn(cmd)?;
    #[cfg(target_os = "macos")]
    let mut child = cmd.spawn()?;
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return Ok(status),
            Ok(None) if !cancelled() && start.elapsed() < timeout => {
                std::thread::sleep(Duration::from_millis(20))
            }
            result => {
                #[cfg(windows)]
                drop(job);
                #[cfg(target_os = "macos")]
                let _ = child.kill();
                let _ = child.wait();
                result?;
                return Err(if cancelled() {
                    "provider cancelled"
                } else {
                    "provider timed out"
                }
                .into());
            }
        }
    }
}

const MAX_TEXT: u64 = 128 * 1024;
const MAX_FILE: u64 = 256 * 1024 * 1024;
const CONFIG_NAME: &str = "external-renderer.toml";
pub const PRIVATE_CONFIG_NAME: &str = "nefkon-private-provider.toml";
pub const OFFICIAL_SDK_URL: &str = "https://sdk.nikonimaging.com/";
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProviderInfo {
    pub schema: u8,
    pub adapter_name: String,
    pub adapter_version: String,
    pub render_protocols: Vec<u8>,
    pub runtime_name: String,
    pub runtime_version: String,
    pub required_files: Vec<String>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Fingerprint {
    pub name: String,
    pub bytes: u64,
    pub sha256: String,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LocalProvider {
    pub adapter: PathBuf,
    pub adapter_sha256: String,
    pub info: ProviderInfo,
    pub dependencies: Vec<Fingerprint>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Selection {
    schema: u8,
    enabled: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    provider: Option<LocalProvider>,
}
// A single ready manifest is stored inline; avoid an extra allocation and preserve the public API.
#[allow(clippy::large_enum_variant)]
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum State {
    #[default]
    Absent,
    Disabled,
    Ready(LocalProvider),
    Invalid(String),
}
impl State {
    pub fn ready_path(&self) -> Option<&Path> {
        if let Self::Ready(p) = self {
            Some(&p.adapter)
        } else {
            None
        }
    }
}

fn read_bounded(path: &Path) -> Result<String> {
    let mut s = String::new();
    File::open(path)?
        .take(MAX_TEXT + 1)
        .read_to_string(&mut s)?;
    if s.len() as u64 > MAX_TEXT {
        return Err("provider manifest exceeds size limit".into());
    }
    Ok(s)
}
fn simple_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 96
        && name != "."
        && name != ".."
        && name
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
        && !name.ends_with('.')
        && !name.starts_with('.')
}
fn safe_label(s: &str) -> bool {
    !s.is_empty() && s.len() <= 96 && s.bytes().all(|b| b.is_ascii_graphic() || b == b' ')
}
fn sha_ok(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())
}
fn validate_info(info: &ProviderInfo) -> Result<()> {
    if info.schema != 1
        || !safe_label(&info.adapter_name)
        || !safe_label(&info.adapter_version)
        || !(info.render_protocols == [1, 2]
            || info.render_protocols == [1, 2, 3])
        || !simple_name(&info.runtime_name)
        || !info
            .runtime_name
            .to_ascii_lowercase()
            .ends_with(if cfg!(windows) { ".dll" } else { ".dylib" })
        || info.runtime_version.split('.').count() != 4
        || info
            .runtime_version
            .split('.')
            .any(|x| x.parse::<u16>().is_err())
        || info.required_files.is_empty()
        || info.required_files.len() > 16
        || !info.required_files.iter().all(|x| simple_name(x))
        || !info.required_files.contains(&info.runtime_name)
    {
        return Err("unsupported provider manifest or runtime version".into());
    }
    let unique: BTreeSet<_> = info
        .required_files
        .iter()
        .map(|n| n.to_ascii_lowercase())
        .collect();
    if unique.len() != info.required_files.len() {
        return Err("duplicate runtime file".into());
    }
    Ok(())
}
#[cfg(windows)]
fn check_pe_x64(path: &Path) -> Result<()> {
    use std::io::{Seek, SeekFrom};
    let mut f = File::open(path)?;
    let mut dos = [0u8; 64];
    f.read_exact(&mut dos)?;
    if &dos[..2] != b"MZ" {
        return Err("not a Windows PE file".into());
    }
    let off = u32::from_le_bytes(dos[60..64].try_into().unwrap()) as u64;
    if !(64..=16 * 1024 * 1024).contains(&off) {
        return Err("invalid PE offset".into());
    }
    f.seek(SeekFrom::Start(off))?;
    let mut header = [0u8; 6];
    f.read_exact(&mut header)?;
    if &header[..4] != b"PE\0\0" || u16::from_le_bytes(header[4..6].try_into().unwrap()) != 0x8664 {
        return Err("provider requires Windows x64 PE files".into());
    }
    Ok(())
}
pub(crate) fn dependency_path(parent: &Path, name: &str) -> Result<PathBuf> {
    if !simple_name(name) {
        return Err("invalid runtime dependency name".into());
    }
    #[cfg(target_os = "macos")]
    if name == "prm.bin" {
        let path = parent.join("Contents/Resources/prm.bin");
        if path.canonicalize()? != path {
            return Err("redirected SDK resource".into());
        }
        return Ok(path);
    }
    #[cfg(target_os = "macos")]
    if fs::symlink_metadata(parent.join(name))?.is_symlink() {
        return Err("redirected runtime dependency".into());
    }
    let path = fs::canonicalize(parent.join(name))?;
    if path.parent() != Some(parent) {
        return Err("runtime dependency outside selected directory".into());
    }
    Ok(path)
}
fn fingerprint(parent: &Path, name: &str, runtime: &str) -> Result<Fingerprint> {
    let path = dependency_path(parent, name)?;
    #[cfg(target_os = "macos")]
    if name.ends_with(".framework") {
        return macos::framework(&path, name);
    }
    let meta = fs::metadata(&path)?;
    if !meta.is_file() || meta.len() == 0 || meta.len() > MAX_FILE {
        return Err(format!("invalid runtime dependency {name}").into());
    }
    #[cfg(target_os = "macos")]
    if name != runtime && name.ends_with(".dylib") {
        macos::check_binary(&path, "DYLIB")?;
    }
    #[cfg(windows)]
    if name.eq_ignore_ascii_case(runtime) || name.to_ascii_lowercase().ends_with(".dll") {
        check_pe_x64(&path)?;
    }
    Ok(Fingerprint {
        name: name.to_owned(),
        bytes: meta.len(),
        sha256: decode::file_digest(&path)?,
    })
}
fn adapter_path(path: &Path) -> Result<PathBuf> {
    if !path.is_absolute() {
        return Err("choose an absolute local adapter executable".into());
    }
    let path = fs::canonicalize(path)?;
    let meta = fs::metadata(&path)?;
    if !meta.is_file()
        || meta.len() == 0
        || meta.len() > MAX_FILE
        || (cfg!(windows)
            && !path
                .extension()
                .and_then(|x| x.to_str())
                .is_some_and(|x| x.eq_ignore_ascii_case("exe")))
    {
        return Err("invalid adapter executable".into());
    }
    #[cfg(windows)]
    check_pe_x64(&path)?;
    #[cfg(target_os = "macos")]
    macos::check_adapter(&path)?;
    Ok(path)
}
/// Runs exactly the executable explicitly chosen by the user once, with a
/// bounded local handshake and no photo inputs, no network instructions.
pub fn enroll(path: &Path) -> Result<LocalProvider> {
    let adapter = adapter_path(path)?;
    let before = decode::file_digest(&adapter)?;
    let scratch = tempfile::Builder::new()
        .prefix("nefkon-provider-")
        .tempdir()?;
    let output = scratch.path().join("provider.toml");
    let mut cmd = Command::new(&adapter);
    cmd.arg("--nefkon-provider-info-v1")
        .arg(&output)
        .current_dir(scratch.path())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let status = run_worker(&mut cmd, Duration::from_secs(12), &|| false)?;
    if !status.success() {
        return Err(format!("adapter did not pass compatibility handshake: {status}").into());
    }
    if decode::file_digest(&adapter)? != before {
        return Err("adapter changed during enrollment".into());
    }
    let info: ProviderInfo = toml::from_str(&read_bounded(&output)?)?;
    validate_info(&info)?;
    let parent = adapter.parent().ok_or("adapter missing parent directory")?;
    let runtime = dependency_path(parent, &info.runtime_name)?;
    if runtime_version(&runtime)? != info.runtime_version {
        return Err("declared and actual SDK runtime versions differ".into());
    }
    let dependencies = info
        .required_files
        .iter()
        .map(|n| fingerprint(parent, n, &info.runtime_name))
        .collect::<Result<Vec<_>>>()?;
    if dependencies.iter().map(|x| x.bytes).sum::<u64>() > 512 * 1024 * 1024 {
        return Err("runtime dependency total too large".into());
    }
    Ok(LocalProvider {
        adapter,
        adapter_sha256: before,
        info,
        dependencies,
    })
}
pub fn verify(provider: &LocalProvider) -> Result<()> {
    validate_info(&provider.info)?;
    if !sha_ok(&provider.adapter_sha256)
        || provider.dependencies.len() != provider.info.required_files.len()
    {
        return Err("invalid saved provider fingerprint".into());
    }
    if provider
        .dependencies
        .iter()
        .try_fold(0u64, |s, p| s.checked_add(p.bytes))
        .is_none_or(|s| s > 512 * 1024 * 1024)
    {
        return Err("runtime dependency total too large".into());
    }
    let adapter = adapter_path(&provider.adapter)?;
    if adapter != provider.adapter || decode::file_digest(&adapter)? != provider.adapter_sha256 {
        return Err("adapter changed; validate it again".into());
    }
    let parent = adapter.parent().ok_or("adapter missing parent")?;
    if runtime_version(&dependency_path(parent, &provider.info.runtime_name)?)?
        != provider.info.runtime_version
    {
        return Err("SDK version changed; validate again".into());
    }
    for (i, n) in provider.info.required_files.iter().enumerate() {
        let saved = &provider.dependencies[i];
        if !sha_ok(&saved.sha256) || &fingerprint(parent, n, &provider.info.runtime_name)? != saved
        {
            return Err(format!("runtime dependency changed: {n}; validate again").into());
        }
    }
    Ok(())
}
/// The file picker accepts a compatible, user-authorised adapter, not a
/// vendor installer. ZIPs are imported into a private per-user directory.
/// No archive path is ever interpreted as a command or executed by the host.
#[cfg(windows)]
pub fn register_selected(path: &Path, preference: &Path) -> Result<LocalProvider> {
    if !path.is_absolute() {
        return Err("Choose an absolute local path".into());
    }
    let extension = path.extension().and_then(|x| x.to_str()).unwrap_or("");
    if extension.eq_ignore_ascii_case("exe") {
        if !compatible_adapter_name(path.file_name().and_then(|x| x.to_str()).unwrap_or("")) {
            return Err("This looks like an SDK installer, not a compatible NefKon adapter. Install/extract it yourself under the official terms, then select a compatible nefkon-local-render EXE.".into());
        }
        let p = enroll(path)?;
        save(preference, Some(&p))?;
        return Ok(p);
    }
    if !extension.eq_ignore_ascii_case("zip") {
        return Err("Select a compatible local adapter EXE or ZIP bundle".into());
    }
    let archive = fs::canonicalize(path)?;
    if !fs::metadata(&archive)?.is_file() || fs::metadata(&archive)?.len() > 512 * 1024 * 1024 {
        return Err("ZIP must be a local file at most 512 MiB".into());
    }
    let parent = preference
        .parent()
        .ok_or("Missing settings directory")?
        .join("local-provider");
    fs::create_dir_all(&parent)?;
    let staging = tempfile::Builder::new()
        .prefix("bundle-")
        .tempdir_in(parent)?;
    extract_adapter_zip(&archive, staging.path())?;
    let mut candidates = fs::read_dir(staging.path())?.collect::<std::io::Result<Vec<_>>>()?;
    candidates.retain(|f| compatible_adapter_name(&f.file_name().to_string_lossy()));
    if candidates.len() != 1 {
        return Err("ZIP must contain exactly one compatible nefkon-local-render EXE and its runtime files. An official SDK ZIP alone is not a compatible adapter.".into());
    }
    let p = enroll(&candidates[0].path())?;
    // Do not publish extraneous executables or undeclared runtime files.
    let mut allowed: BTreeSet<String> = p
        .dependencies
        .iter()
        .map(|x| x.name.to_ascii_lowercase())
        .collect();
    allowed.insert(
        p.adapter
            .file_name()
            .unwrap()
            .to_string_lossy()
            .to_ascii_lowercase(),
    );
    for f in fs::read_dir(staging.path())? {
        let f = f?;
        if !allowed.contains(&f.file_name().to_string_lossy().to_ascii_lowercase()) {
            return Err("ZIP contains undeclared files; use a flat bundle of adapter plus its declared runtime only".into());
        }
    }
    verify(&p)?;
    save(preference, Some(&p))?;
    // The selection refers to this exact path. Retain only after a durable
    // successful save; old editions and ordinary uninstall never remove it.
    let _ = staging.keep();
    Ok(p)
}
#[cfg(windows)]
fn compatible_adapter_name(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    simple_name(name)
        && n.ends_with(".exe")
        && (n == "nefkon-local-render.exe"
            || n.starts_with("nefkon-local-render-")
            || n.starts_with("nefkon-local-provider-"))
}
#[cfg(windows)]
fn extract_adapter_zip(archive: &Path, dest: &Path) -> Result<()> {
    // Windows .NET Framework's ZIP reader; constant script, paths via env,
    // no shell interpolation and no archive-supplied executable invocation.
    const SCRIPT: &str = r#"
$ErrorActionPreference='Stop'
Add-Type -AssemblyName System.IO.Compression.FileSystem
$z=[IO.Compression.ZipFile]::OpenRead($env:NEFKON_ZIP_INPUT)
try {
  if($z.Entries.Count -lt 1 -or $z.Entries.Count -gt 17){throw 'ZIP entry count'}
  $seen=@{}; [long]$total=0; $adapterCount=0
  foreach($e in $z.Entries){
    $name=$e.FullName
    if($name -notmatch '^[A-Za-z0-9][A-Za-z0-9._-]{0,95}$' -or $name.EndsWith('.') -or $name -match '^(?i:CON|PRN|AUX|NUL|COM[1-9]|LPT[1-9])(?:\.|$)'){throw 'Unsafe ZIP entry'}
    if($seen.ContainsKey($name)){throw 'Duplicate ZIP entry'}
    $seen[$name]=$true
    if($e.Length -lt 1 -or $e.Length -gt 268435456){throw 'ZIP file size'}
    $total+=$e.Length
    if($total -gt 536870912){throw 'ZIP size limit'}
    if($name -match '(?i)\.exe$'){
      if($name -notmatch '^(?i:nefkon-local-render(?:-[A-Za-z0-9._-]+)?|nefkon-local-provider-[A-Za-z0-9._-]+)\.exe$'){throw 'Not a compatible adapter bundle'}
      $adapterCount++
    }
  }
  if($adapterCount -ne 1){throw 'ZIP must contain one compatible adapter'}
  foreach($e in $z.Entries){
    $target=[IO.Path]::Combine($env:NEFKON_ZIP_OUTPUT,$e.FullName)
    $input=$e.Open()
    try {
      $out=[IO.File]::Open($target,[IO.FileMode]::CreateNew)
      try {
        $buffer=New-Object byte[] 65536; [long]$written=0
        while(($n=$input.Read($buffer,0,$buffer.Length)) -gt 0){
          $written+=$n
          if($written -gt $e.Length){throw 'ZIP actual size exceeds declared length'}
          $out.Write($buffer,0,$n)
        }
        if($written -ne $e.Length){throw 'Invalid ZIP file length'}
      } finally {$out.Dispose()}
    } finally {$input.Dispose()}
  }
} finally {$z.Dispose()}
"#;
    let ps = std::env::var_os("SystemRoot")
        .map(PathBuf::from)
        .ok_or("Missing Windows system directory")?
        .join("System32")
        .join("WindowsPowerShell")
        .join("v1.0")
        .join("powershell.exe");
    let mut cmd = Command::new(ps);
    cmd.args([
        "-NoLogo",
        "-NoProfile",
        "-NonInteractive",
        "-Command",
        SCRIPT,
    ])
    .env("NEFKON_ZIP_INPUT", archive)
    .env("NEFKON_ZIP_OUTPUT", dest)
    .stdin(Stdio::null())
    .stdout(Stdio::null())
    .stderr(Stdio::null());
    let (job, mut child) = nefkon_windows_worker_job::Job::spawn(&mut cmd)?;
    let start = Instant::now();
    loop {
        if let Some(status) = child.try_wait()? {
            return if status.success() {
                Ok(())
            } else {
                Err("ZIP rejected: use a flat compatible x64 adapter bundle, no duplicate paths, at most 17 files / 512 MiB".into())
            };
        }
        if start.elapsed() > Duration::from_secs(90) {
            drop(job);
            let _ = child.wait();
            return Err("ZIP import timed out".into());
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}
/// Migrate a previously enrolled private-edition configuration if and only
/// if no explicit unified configuration exists. Never override a disconnect.
pub fn load_unified(
    preference: Option<&Path>,
    legacy_manifest: Option<&Path>,
    migrate: bool,
) -> State {
    let Some(pref) = preference else {
        return load(None, legacy_manifest);
    };
    let primary = load(Some(pref), None);
    if !matches!(primary, State::Absent) {
        return primary;
    }
    if !migrate {
        return load(Some(pref), legacy_manifest);
    }
    let previous = pref
        .parent()
        .and_then(Path::parent)
        .map(|root| root.join("NefKon-Private").join(CONFIG_NAME));
    let state = if let Some(path) = previous.filter(|p| p.exists()) {
        read_selection(&path).unwrap_or_else(|e| State::Invalid(e.to_string()))
    } else {
        let local = load(None, legacy_manifest);
        if matches!(local, State::Absent) {
            let old = pref.parent().and_then(Path::parent).map(|root| {
                root.join("Programs")
                    .join("NefKon-private")
                    .join(PRIVATE_CONFIG_NAME)
            });
            load(None, old.as_deref())
        } else {
            local
        }
    };
    if let State::Ready(p) = &state {
        if let Err(e) = save(pref, Some(p)) {
            return State::Invalid(format!("Could not preserve previous SDK registration: {e}"));
        }
        let _ = crate::preferences::update_engine(pref, true, false);
    } else if state == State::Disabled {
        let _ = save(pref, None);
    }
    state
}
pub fn config_path(preference: &Path) -> PathBuf {
    preference.with_file_name(CONFIG_NAME)
}
fn read_selection(path: &Path) -> Result<State> {
    let s: Selection = toml::from_str(&read_bounded(path)?)?;
    if s.schema != 1 {
        return Err("provider config schema mismatch".into());
    }
    if !s.enabled && s.provider.is_none() {
        return Ok(State::Disabled);
    }
    let Some(p) = s.provider.filter(|_| s.enabled) else {
        return Err("invalid provider selection".into());
    };
    verify(&p)?;
    Ok(State::Ready(p))
}
/// Explicit selection file takes priority over a private-edition manifest.
/// A corrupt or disabled preference never silently activates a different SDK.
pub fn load(preference: Option<&Path>, private_manifest: Option<&Path>) -> State {
    for path in preference
        .map(config_path)
        .iter()
        .map(PathBuf::as_path)
        .chain(private_manifest)
    {
        match fs::symlink_metadata(path) {
            Ok(_) => return read_selection(path).unwrap_or_else(|e| State::Invalid(e.to_string())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => return State::Invalid(e.to_string()),
        }
    }
    State::Absent
}
pub fn save_at(path: &Path, provider: Option<&LocalProvider>) -> Result<()> {
    let parent = path.parent().ok_or("missing provider config directory")?;
    fs::create_dir_all(parent)?;
    let lock = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path.with_extension("lock"))?;
    lock.try_lock().map_err(|_| "provider configuration busy")?;
    let s = Selection {
        schema: 1,
        enabled: provider.is_some(),
        provider: provider.cloned(),
    };
    let mut temp = tempfile::NamedTempFile::new_in(parent)?;
    let text = toml::to_string_pretty(&s)?;
    temp.write_all(text.as_bytes())?;
    temp.as_file().sync_all()?;
    temp.persist(path).map_err(|e| e.error)?;
    Ok(())
}
pub fn save(preference: &Path, provider: Option<&LocalProvider>) -> Result<()> {
    save_at(&config_path(preference), provider)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn info() -> ProviderInfo {
        let runtime = if cfg!(windows) {
            "runtime.dll"
        } else {
            "runtime.dylib"
        };
        ProviderInfo {
            schema: 1,
            adapter_name: "Local RAW provider".into(),
            adapter_version: "r24".into(),
            render_protocols: vec![1, 2],
            runtime_name: runtime.into(),
            runtime_version: "1.2.3.4".into(),
            required_files: vec![runtime.into(), "resource.bin".into()],
        }
    }
    #[test]
    fn preview_protocol_negotiation_preserves_legacy_and_rejects_unknown_lists() {
        let mut p=info();assert!(validate_info(&p).is_ok());
        p.render_protocols=vec![1,2,3];assert!(validate_info(&p).is_ok());
        for invalid in [vec![3],vec![1,3],vec![1,2,4],vec![1,2,3,3]] {
            p.render_protocols=invalid;assert!(validate_info(&p).is_err());
        }
    }
    #[test]
    fn manifest_rejects_traversal_duplicates_and_bad_versions() {
        assert!(validate_info(&info()).is_ok());
        for name in [
            "../evil.dll",
            "a/b.dll",
            "C:thing.dll",
            "evil.dll ",
            ".hidden",
        ] {
            let mut m = info();
            m.required_files.push(name.into());
            assert!(validate_info(&m).is_err());
        }
        let mut m = info();
        m.required_files.push(m.runtime_name.to_uppercase());
        assert!(validate_info(&m).is_err());
        let mut m = info();
        m.runtime_version = "1.x".into();
        assert!(validate_info(&m).is_err());
    }
    #[test]
    #[cfg(windows)]
    fn official_installer_names_are_not_launched() {
        assert!(compatible_adapter_name("nefkon-local-render-r25.exe"));
        assert!(compatible_adapter_name("NefKon-local-provider-012345.exe"));
        assert!(!compatible_adapter_name("NkImgSDKSetup.exe"));
        assert!(!compatible_adapter_name("../nefkon-local-render.exe"));
        let d = tempfile::tempdir().unwrap();
        let fake = d.path().join("setup.exe");
        fs::write(&fake, b"not executed").unwrap();
        assert!(
            register_selected(&fake, &d.path().join("preferences.toml"))
                .unwrap_err()
                .to_string()
                .contains("SDK installer")
        );
    }
    #[test]
    fn unified_migration_respects_disconnect_and_isolated_settings() {
        let d = tempfile::tempdir().unwrap();
        let old = d.path().join("NefKon-Private").join(CONFIG_NAME);
        let pref = d.path().join("NefKon").join("preferences.toml");
        fs::create_dir_all(old.parent().unwrap()).unwrap();
        fs::write(&old, "schema=1\nenabled=false\n").unwrap();
        assert_eq!(load_unified(Some(&pref), None, false), State::Absent);
        assert_eq!(load_unified(Some(&pref), None, true), State::Disabled);
        assert!(config_path(&pref).exists());
        fs::write(&old, "invalid").unwrap();
        assert_eq!(load_unified(Some(&pref), None, true), State::Disabled);
    }
    #[test]
    #[cfg(windows)]
    fn pe_machine_validation() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("sample.exe");
        let mut data = [0u8; 132];
        data[..2].copy_from_slice(b"MZ");
        data[60..64].copy_from_slice(&64u32.to_le_bytes());
        data[64..68].copy_from_slice(b"PE\0\0");
        data[68..70].copy_from_slice(&0x8664u16.to_le_bytes());
        fs::write(&p, data).unwrap();
        assert!(check_pe_x64(&p).is_ok());
        data[68..70].copy_from_slice(&0x014cu16.to_le_bytes());
        fs::write(&p, data).unwrap();
        assert!(check_pe_x64(&p).is_err());
    }
    #[test]
    fn disabled_or_corrupt_config_does_not_activate_private_fallback() {
        let d = tempfile::tempdir().unwrap();
        let pref = d.path().join("preferences.toml");
        let private = d.path().join(PRIVATE_CONFIG_NAME);
        assert_eq!(load(Some(&pref), Some(&private)), State::Absent);
        fs::write(&private, "invalid").unwrap();
        assert!(matches!(
            load(Some(&pref), Some(&private)),
            State::Invalid(_)
        ));
        save(&pref, None).unwrap();
        assert_eq!(load(Some(&pref), Some(&private)), State::Disabled);
        fs::write(config_path(&pref), "invalid").unwrap();
        assert!(matches!(
            load(Some(&pref), Some(&private)),
            State::Invalid(_)
        ));
    }
}
