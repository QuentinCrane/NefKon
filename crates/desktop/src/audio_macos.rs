//! Local playback, separate from the Windows MCI command interface.
use std::{
    ffi::{CString, c_char, c_void},
    path::Path,
    ptr::NonNull,
};

unsafe extern "C" {
    fn nk_music_start(path: *const c_char) -> *mut c_void;
    fn nk_music_set_playing(handle: *mut c_void, play: bool) -> bool;
    fn nk_music_stop(handle: *mut c_void);
}

pub fn browse() -> Result<Option<String>, String> {
    rfd::FileDialog::new()
        .add_filter("背景音乐", &["wav", "mp3"])
        .pick_file()
        .map(|p| {
            p.into_os_string()
                .into_string()
                .map_err(|_| "音乐路径不是有效 Unicode".into())
        })
        .transpose()
}

pub struct Track(NonNull<c_void>);
impl Track {
    pub fn start(file: &str) -> Result<Self, String> {
        let path = Path::new(file);
        if !path.is_absolute()
            || !path.is_file()
            || !path
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("wav") || e.eq_ignore_ascii_case("mp3"))
        {
            return Err("请选择本机 WAV 或 MP3 文件".into());
        }
        let name = CString::new(file).map_err(|_| "无效的音乐路径")?;
        // SAFETY: the URL is constructed synchronously. Each non-null result
        // transfers one retained player to this non-cloneable owner.
        NonNull::new(unsafe { nk_music_start(name.as_ptr()) })
            .map(Self)
            .ok_or_else(|| "无法播放背景音乐".into())
    }

    fn set_playing(&self, playing: bool) -> Result<(), String> {
        // SAFETY: the player remains owned until Drop.
        if unsafe { nk_music_set_playing(self.0.as_ptr(), playing) } {
            Ok(())
        } else {
            Err("无法恢复播放".into())
        }
    }

    pub fn pause(&self) -> Result<(), String> {
        self.set_playing(false)
    }

    pub fn play(&self) -> Result<(), String> {
        self.set_playing(true)
    }

    pub fn maintain(&self) -> Result<(), String> {
        // AVAudioPlayer repeats the track itself.
        Ok(())
    }
}

impl Drop for Track {
    fn drop(&mut self) {
        // SAFETY: consumes the sole retained reference exactly once.
        unsafe { nk_music_stop(self.0.as_ptr()) }
    }
}

#[test]
#[ignore = "requires a local audio output"]
fn silent_pcm_play_pause_close() {
    use std::io::Write;
    let path = std::env::temp_dir().join(format!("NefKon 静音 {}.wav", std::process::id()));
    let mut pcm = b"RIFF\x24\x7d\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0\x40\x1f\0\0\x80\x3e\0\0\x02\0\x10\0data\0\x7d\0\0".to_vec();
    pcm.resize(32044, 0);
    std::fs::File::create_new(&path)
        .unwrap()
        .write_all(&pcm)
        .unwrap();
    let result = Track::start(path.to_str().unwrap()).and_then(|track| {
        track.pause()?;
        track.play()
    });
    std::fs::remove_file(path).unwrap();
    result.unwrap();
}
