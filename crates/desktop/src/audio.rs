//! A track is owned by exactly one slideshow. No shell or system volume changes.
use std::path::Path;

#[cfg(windows)]
pub fn browse() -> Result<Option<String>, String> {
    use windows_sys::Win32::UI::Controls::Dialogs::*;
    let mut file = vec![0u16; 32768];
    let filter: Vec<_> = "背景音乐 (*.wav, *.mp3)\0*.wav;*.mp3\0\0"
        .encode_utf16()
        .collect();
    let mut dialog = OPENFILENAMEW {
        lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
        lpstrFile: file.as_mut_ptr(),
        nMaxFile: file.len() as u32,
        lpstrFilter: filter.as_ptr(),
        Flags: OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR | OFN_DONTADDTORECENT,
        ..Default::default()
    };
    // SAFETY: Both buffers live through the synchronous call. The filter has two terminal NULs.
    if unsafe { GetOpenFileNameW(&mut dialog) } == 0 {
        // SAFETY: no arguments, called immediately on the same thread.
        let code = unsafe { CommDlgExtendedError() };
        return if code == 0 {
            Ok(None)
        } else {
            Err(format!("打开声音文件对话框失败（{code}）"))
        };
    }
    Ok(Some(decode(&file)))
}
#[cfg(not(windows))]
pub fn browse() -> Result<Option<String>, String> {
    Err("当前系统不支持选择背景音乐".into())
}

#[cfg(windows)]
fn decode(buf: &[u16]) -> String {
    String::from_utf16_lossy(&buf[..buf.iter().position(|&c| c == 0).unwrap_or(buf.len())])
}

#[cfg(windows)]
fn send(command: &str) -> Result<String, String> {
    use windows_sys::Win32::Media::Multimedia::{mciGetErrorStringW, mciSendStringW};
    let wide: Vec<_> = command.encode_utf16().chain([0]).collect();
    let mut buf = [0; 512];
    // SAFETY: NUL-terminated input and separate writable reply buffer with length in WCHARs.
    let code = unsafe {
        mciSendStringW(
            wide.as_ptr(),
            buf.as_mut_ptr(),
            buf.len() as u32,
            std::ptr::null_mut(),
        )
    };
    if code == 0 {
        return Ok(decode(&buf));
    }
    // SAFETY: pass our writable UTF-16 buffer and its actual capacity.
    unsafe {
        mciGetErrorStringW(code, buf.as_mut_ptr(), buf.len() as u32);
    }
    Err(format!("背景音乐错误 {code}  {}", decode(&buf)))
}
#[cfg(not(windows))]
fn send(_: &str) -> Result<String, String> {
    Err("当前系统不支持播放背景音乐".into())
}

pub struct Track(String);
impl Track {
    pub fn start(file: &str) -> Result<Self, String> {
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let path = Path::new(file);
        let device = match path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase()
            .as_str()
        {
            "wav" => "waveaudio",
            "mp3" => "mpegvideo",
            _ => return Err("请选择 WAV 或 MP3 文件".into()),
        };
        if file.contains('"')
            || file.chars().any(char::is_control)
            || !path.is_absolute()
            || !path.is_file()
        {
            return Err("请指定有效的背景音乐完整路径".into());
        }
        let alias = format!("nefkon{}", NEXT.fetch_add(1, Ordering::Relaxed));
        send(&format!("open \"{file}\" type {device} alias {alias}"))?;
        let track = Self(alias);
        track.play()?;
        Ok(track)
    }
    pub fn pause(&self) -> Result<(), String> {
        send(&format!("pause {}", self.0)).map(drop)
    }
    pub fn play(&self) -> Result<(), String> {
        if self.mode()? == "stopped"
            && send(&format!("status {} position", self.0))?
                == send(&format!("status {} length", self.0))?
        {
            send(&format!("seek {} to start", self.0))?;
        }
        send(&format!("play {}", self.0)).map(drop)
    }
    fn mode(&self) -> Result<String, String> {
        send(&format!("status {} mode", self.0))
    }
    pub fn maintain(&self) -> Result<(), String> {
        if self.mode()? == "stopped" {
            send(&format!("play {} from 0", self.0))?;
        }
        Ok(())
    }
}
impl Drop for Track {
    fn drop(&mut self) {
        let _ = send(&format!("close {}", self.0));
    }
}
#[cfg(all(test, windows))]
mod tests {
    use super::*;
    #[test]
    #[ignore = "needs an available Windows audio endpoint"]
    fn silent_pcm_play_pause_close() {
        let path = std::env::temp_dir().join(format!("幻灯片 {}.wav", std::process::id()));
        let mut pcm=b"RIFF\x24\x7d\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0\x40\x1f\0\0\x80\x3e\0\0\x02\0\x10\0data\0\x7d\0\0".to_vec();
        pcm.resize(32044, 0);
        let mut file = std::fs::File::create_new(&path).unwrap();
        std::io::Write::write_all(&mut file, &pcm).unwrap();
        drop(file);
        let track = Track::start(path.to_str().unwrap()).unwrap();
        assert_eq!(track.mode().unwrap(), "playing");
        track.pause().unwrap();
        assert!(matches!(
            track.mode().unwrap().as_str(),
            "paused" | "stopped"
        ));
        track.play().unwrap();
        assert_eq!(track.mode().unwrap(), "playing");
        let alias = track.0.clone();
        drop(track);
        assert!(send(&format!("status {alias} mode")).is_err());
        std::fs::remove_file(path).unwrap();
    }
}
