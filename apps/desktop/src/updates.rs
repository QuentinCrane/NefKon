use eframe::egui;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    fs, io,
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::Command,
    sync::{Mutex, Once},
    time::Duration,
};

const VERSION: &str = env!("NEFKON_WINDOWS_VERSION");
const API: &str = "https://api.github.com/repos/QuentinCrane/NefKon/releases?per_page=100";
const DOWNLOAD: &str = "https://github.com/QuentinCrane/NefKon/releases/download";
#[derive(Deserialize)]
struct Release {
    tag_name: String,
    draft: bool,
    prerelease: bool,
    assets: Vec<Asset>,
}
#[derive(Deserialize, Clone)]
struct Asset {
    name: String,
    size: u64,
    digest: Option<String>,
    browser_download_url: String,
}
fn version(s: &str) -> Option<[u16; 3]> {
    let mut fields = s.split('.');
    let mut result = [0; 3];
    for part in &mut result {
        let field = fields.next()?;
        *part = field.parse().ok()?;
        if part.to_string() != field {
            return None;
        }
    }
    fields.next().is_none().then_some(result)
}
fn latest(releases: Vec<Release>, current: [u16; 3]) -> Option<(String, Asset)> {
    releases
        .into_iter()
        .filter(|r| !r.draft && !r.prerelease)
        .filter_map(|r| {
            let tag = r.tag_name.strip_prefix('v')?;
            let v = version(tag)?;
            if v <= current {
                return None;
            }
            let name = format!("NefKon-{tag}-windows-x64-setup.exe");
            let asset = r.assets.into_iter().find(|a| a.name == name)?;
            Some((v, (tag.to_owned(), asset)))
        })
        .max_by_key(|p| p.0)
        .map(|p| p.1)
}
fn system() -> io::Result<PathBuf> {
    std::env::var_os("SystemRoot")
        .map(PathBuf::from)
        .ok_or(io::ErrorKind::NotFound.into())
}
fn fetch(url: &str, limit: u64, output: Option<&Path>) -> io::Result<Vec<u8>> {
    let mut cmd = Command::new(system()?.join("System32/curl.exe"));
    cmd.creation_flags(0x08000000).args([
        "-q",
        "--fail",
        "--silent",
        "--location",
        "--proto",
        "=https",
        "--proto-redir",
        "=https",
        "--connect-timeout",
        "25",
        "--retry",
        "2",
        "--retry-delay",
        "3",
        "--retry-max-time",
        "90",
        "--max-time",
        if output.is_some() { "300" } else { "30" },
        "--max-filesize",
        &limit.to_string(),
        "-A",
        "NefKon-Windows",
    ]);
    if let Some(p) = output {
        cmd.arg("--output").arg(p);
    }
    let result = cmd.arg(url).output()?;
    if !result.status.success() {
        return Err(io::Error::other(format!("GitHub curl {}", result.status)));
    }
    Ok(result.stdout)
}
fn valid(path: &Path, a: &Asset) -> bool {
    let Ok(mut f) = fs::File::open(path) else {
        return false;
    };
    let mut hash = Sha256::new();
    matches!(io::copy(&mut f, &mut hash), Ok(n) if n == a.size)
        && a.digest.as_deref() == Some(&format!("sha256:{:x}", hash.finalize()))
}
#[derive(Clone)]
struct Ready {
    tag: String,
    path: PathBuf,
    asset: Asset,
}
fn download(
    tag: String,
    a: Asset,
    dir: &Path,
    get: impl FnOnce(&str, u64, &Path) -> io::Result<()>,
) -> io::Result<Ready> {
    let url = format!("{DOWNLOAD}/v{tag}/{}", a.name);
    if a.browser_download_url != url || !(1..=268435456).contains(&a.size) || a.digest.is_none() {
        return Err(io::ErrorKind::InvalidData.into());
    }
    fs::create_dir_all(dir)?;
    let path = dir.join(&a.name);
    if !valid(&path, &a) {
        let temp = tempfile::Builder::new()
            .suffix(".part")
            .tempfile_in(dir)?
            .into_temp_path();
        get(&url, a.size, &temp)?;
        if !valid(&temp, &a) {
            return Err(io::ErrorKind::InvalidData.into());
        }
        temp.persist(&path).map_err(|e| e.error)?;
    }
    Ok(Ready {
        tag,
        path,
        asset: a,
    })
}
fn check() -> io::Result<Option<Ready>> {
    let releases = serde_json::from_slice(&fetch(API, 8 * 1024 * 1024, None)?)?;
    let Some((tag, a)) = latest(releases, version(VERSION).unwrap()) else {
        return Ok(None);
    };
    let root = std::env::var_os("LOCALAPPDATA").ok_or(io::ErrorKind::NotFound)?;
    let dir = PathBuf::from(root).join("NefKon/Updates");
    STATE.lock().unwrap().message = "正在下载 Windows 更新…";
    download(tag, a, &dir, |url, size, p| {
        fetch(url, size, Some(p)).map(drop)
    })
    .map(Some)
}
struct State {
    message: &'static str,
    ready: Option<Ready>,
    show: bool,
}
static STATE: Mutex<State> = Mutex::new(State {
    message: "正在检查 GitHub 更新…",
    ready: None,
    show: false,
});
static START: Once = Once::new();
pub fn poll(ctx: &egui::Context) {
    START.call_once(|| {
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            loop {
                let result = check();
                let retry = result.is_err();
                {
                    let mut s = STATE.lock().unwrap();
                    match result {
                        Ok(Some(r)) => {
                            s.show = s.ready.as_ref().is_none_or(|old| old.tag != r.tag);
                            s.ready = Some(r);
                            s.message = "安装包已校验";
                        }
                        Ok(None) => {
                            s.message = "未发现更高的 Windows 正式版";
                            s.ready = None;
                            s.show = false;
                        }
                        Err(_) => s.message = "更新检查或校验失败，稍后自动重试",
                    }
                }
                ctx.request_repaint();
                std::thread::sleep(Duration::from_secs(if retry { 3600 } else { 21600 }));
            }
        });
    });
    let ready = {
        let s = STATE.lock().unwrap();
        if !s.show {
            return;
        }
        s.ready.clone()
    };
    if let Some(r) = ready {
        egui::Window::new("更新已就绪")
            .collapsible(false)
            .resizable(false)
            .show(ctx, |ui| {
                ui.strong(format!("NefKon {} 已下载", r.tag));
                ui.label("请保存修图进度，打开安装向导后退出 NefKon 再安装。");
                ui.horizontal(|ui| {
                    if ui.button("打开安装向导").clicked() {
                        let ok = valid(&r.path, &r.asset) && Command::new(&r.path).spawn().is_ok();
                        let mut s = STATE.lock().unwrap();
                        s.show = false;
                        if !ok {
                            s.message = "无法校验或启动安装包";
                            s.ready = None;
                        }
                    }
                    if ui.button("稍后").clicked() {
                        STATE.lock().unwrap().show = false;
                    }
                });
            });
    }
}
pub fn menu(ui: &mut egui::Ui) {
    ui.strong(format!("NefKon  {VERSION}"));
    let mut s = STATE.lock().unwrap();
    ui.weak(s.message);
    if let Some(r) = &s.ready
        && ui.button(format!("查看更新 {}", r.tag)).clicked()
    {
        s.show = true;
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn release(tag: &str) -> Release {
        let name = format!("NefKon-{tag}-windows-x64-setup.exe");
        Release {
            tag_name: format!("v{tag}"),
            draft: false,
            prerelease: false,
            assets: vec![Asset {
                browser_download_url: format!("{DOWNLOAD}/v{tag}/{name}"),
                name,
                size: 3,
                digest: Some(format!("sha256:{:x}", Sha256::digest(b"abc"))),
            }],
        }
    }
    #[test]
    fn stable_only() {
        let mut pre = release("4.0.0");
        pre.prerelease = true;
        let mut draft = release("5.0.0");
        draft.draft = true;
        let mut other = release("6.0.0");
        other.assets.clear();
        assert_eq!(
            latest(
                vec![
                    release("1.10.0"),
                    release("1.9.0"),
                    release("2.0.0-beta"),
                    draft,
                    pre,
                    other
                ],
                [1, 0, 0]
            )
            .unwrap()
            .0,
            "1.10.0"
        );
        assert!(latest(vec![release("1.0.0"), release("0.9.0")], [1, 0, 0]).is_none());
    }
    #[test]
    fn verified_cache() {
        let d = tempfile::tempdir().unwrap();
        let a = release("1.1.0").assets.remove(0);
        let run =
            |a, bytes: &[u8]| download("1.1.0".into(), a, d.path(), |_, _, p| fs::write(p, bytes));
        let mut bad = a.clone();
        bad.browser_download_url.push('x');
        assert!(run(bad, b"abc").is_err());
        assert!(run(a.clone(), b"bad").is_err());
        assert_eq!(fs::read_dir(d.path()).unwrap().count(), 0);
        let r = run(a.clone(), b"abc").unwrap();
        assert!(run(a.clone(), b"bad").is_ok());
        fs::write(&r.path, b"bad").unwrap();
        assert!(!valid(&r.path, &a));
        assert!(run(a, b"abc").is_ok());
    }
}

#[cfg(test)]
#[test]
#[ignore = "requires live public GitHub Releases"]
fn live_github_transport() {
    let releases: Vec<Release> =
        serde_json::from_slice(&fetch(API, 8 * 1024 * 1024, None).unwrap()).unwrap();
    // Exercise the transport against the known preview without running it.
    let preview = releases
        .into_iter()
        .find(|r| r.tag_name == "v0.1.0-preview.17")
        .unwrap();
    assert!(preview.prerelease);
    let a = preview
        .assets
        .into_iter()
        .find(|a| a.name == "NefKon-0.1.0-preview.17-windows-x64-setup.exe")
        .unwrap();
    let dir = tempfile::tempdir().unwrap();
    let file = download("0.1.0-preview.17".into(), a, dir.path(), |url, size, p| {
        fetch(url, size, Some(p)).map(drop)
    })
    .unwrap();
    assert!(valid(&file.path, &file.asset));
}
