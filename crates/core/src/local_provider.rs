//! Explicit local provider enrollment. User-selected executables are never
//! downloaded, scanned for, or started as part of an unauthorised install.
//! The SDK and all adapter-specific code remain outside this project.
use crate::{Result, decode};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeSet,
    fs::{self, File, OpenOptions},
    io::{Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant},
};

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
        || info.render_protocols != [1, 2]
        || !simple_name(&info.runtime_name)
        || !info.runtime_name.to_ascii_lowercase().ends_with(".dll")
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
fn check_pe_x64(path: &Path) -> Result<()> {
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
fn same_dir(parent: &Path, name: &str) -> Result<PathBuf> {
    if !simple_name(name) {
        return Err("invalid runtime dependency name".into());
    }
    let path = fs::canonicalize(parent.join(name))?;
    if path.parent() != Some(parent) {
        return Err("runtime dependency outside selected directory".into());
    }
    Ok(path)
}
fn fingerprint(parent: &Path, name: &str, runtime: &str) -> Result<Fingerprint> {
    let path = same_dir(parent, name)?;
    let meta = fs::metadata(&path)?;
    if !meta.is_file() || meta.len() == 0 || meta.len() > MAX_FILE {
        return Err(format!("invalid runtime dependency {name}").into());
    }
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
        || !path
            .extension()
            .and_then(|x| x.to_str())
            .is_some_and(|x| x.eq_ignore_ascii_case("exe"))
    {
        return Err("invalid adapter executable".into());
    }
    check_pe_x64(&path)?;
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
    let (job, mut child) = nefkon_windows_worker_job::Job::spawn(&mut cmd)?;
    let start = Instant::now();
    loop {
        if let Some(status) = child.try_wait()? {
            if !status.success() {
                return Err(
                    format!("adapter did not pass compatibility handshake: {status}").into(),
                );
            }
            break;
        }
        if start.elapsed() > Duration::from_secs(12) {
            drop(job);
            let _ = child.wait();
            return Err("adapter handshake timed out".into());
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    drop(job);
    if decode::file_digest(&adapter)? != before {
        return Err("adapter changed during enrollment".into());
    }
    let info: ProviderInfo = toml::from_str(&read_bounded(&output)?)?;
    validate_info(&info)?;
    let parent = adapter.parent().ok_or("adapter missing parent directory")?;
    let runtime = same_dir(parent, &info.runtime_name)?;
    if nefkon_windows_file_ops::pe_file_version(&runtime)? != info.runtime_version {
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
    if nefkon_windows_file_ops::pe_file_version(&same_dir(parent, &provider.info.runtime_name)?)?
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
        ProviderInfo {
            schema: 1,
            adapter_name: "Local RAW provider".into(),
            adapter_version: "r24".into(),
            render_protocols: vec![1, 2],
            runtime_name: "runtime.dll".into(),
            runtime_version: "1.2.3.4".into(),
            required_files: vec!["runtime.dll".into(), "resource.bin".into()],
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
        m.required_files.push("RUNTIME.DLL".into());
        assert!(validate_info(&m).is_err());
        let mut m = info();
        m.runtime_version = "1.x".into();
        assert!(validate_info(&m).is_err());
    }
    #[test]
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
