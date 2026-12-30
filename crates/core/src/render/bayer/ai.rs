//! RawNIND model-backed local RAW restoration. No network access during render.
use super::*;
use sha2::{Digest, Sha256};
use std::{fs::File, io::Write, path::PathBuf, process::Command, sync::Arc};

pub(crate) fn develop_ai(
    mut raw: RawImage,
    amount: u8,
    model_id: u8,
    detail: u8,
    edge: Option<u32>,
) -> Result<(LinearRgb, [u32; 2])> {
    if amount == 0 {
        return develop_owned(raw, edge);
    }
    if amount > 100 || detail > 100 {
        return Err("AI amount exceeds 100".into());
    }
    let matrix = camera_matrix(&raw).ok_or("AI denoise requires a supported camera matrix")?;
    let sensor = Rect::new(Point::new(0, 0), raw.dim());
    let active = raw.active_area.unwrap_or(sensor);
    let crop = raw.crop_area.unwrap_or(active);
    let (w, h) = (crop.d.w, crop.d.h);
    if !contains(sensor, active)
        || !contains(active, crop)
        || w < 4
        || h < 4
        || w % 2 != 0
        || h % 2 != 0
        || !raw.model.to_ascii_uppercase().ends_with("Z 30")
    {
        return Err("AI denoise currently supports Nikon Z30 even RGGB RAW only".into());
    }
    let RawPhotometricInterpretation::Cfa(c) = &raw.photometric else {
        return Err("not CFA".into());
    };
    let RawImageData::Integer(src) = &raw.data else {
        return Err("not integer RAW".into());
    };
    let pattern = c.cfa.shift(crop.p.x, crop.p.y);
    if [
        pattern.color_at(0, 0),
        pattern.color_at(0, 1),
        pattern.color_at(1, 0),
        pattern.color_at(1, 1),
    ] != [CFA_R, CFA_G, CFA_G, CFA_B]
    {
        return Err("unsupported CFA".into());
    }
    let black = raw.blacklevel.as_bayer_array();
    let white = raw.whitelevel.as_bayer_array();
    if raw.width.checked_mul(raw.height) != Some(src.len())
        || (0..4).any(|i| !black[i].is_finite() || !white[i].is_finite() || white[i] <= black[i])
    {
        return Err("invalid RAW data".into());
    }
    let cfg = runtime_config()?;
    let python = runtime_path("NEFKON_AI_PYTHON", cfg.python)
        .ok_or("AI runtime unavailable: configure NefKonAI/runtime.toml")?;
    let model = if model_id == 1 {
        runtime_path("NEFKON_AI_GREYCARD_MODEL", cfg.greycard_model)
    } else if model_id == 2 {
        runtime_path("NEFKON_AI_NONLOCAL_MODEL", cfg.nonlocal_model)
    } else {
        runtime_path("NEFKON_AI_MODEL", cfg.rawnind_model)
    }
    .ok_or("AI model unavailable")?;
    if !model.is_file() {
        return Err("AI model file not found".into());
    }
    let greycard_code = if model_id == 1 {
        Some(
            runtime_path("NEFKON_AI_GREYCARD_CODE", cfg.greycard_code)
                .ok_or("Greycard CLI source unavailable")?,
        )
    } else if model_id == 2 {
        Some(
            runtime_path("NEFKON_AI_NONLOCAL_NOISE", cfg.nonlocal_noise)
                .ok_or("Nonlocal noise estimator unavailable")?,
        )
    } else {
        None
    };
    let _serial = serial().lock().map_err(|_| "AI worker lock poisoned")?;
    let provider = configured_provider(
        cfg.cpu,
        cfg.backend.as_deref(),
        std::env::var("NEFKON_AI_BACKEND").ok().as_deref(),
        std::env::var_os("NEFKON_AI_CPU").is_some_and(|v| !v.is_empty() && v != "0"),
    )?;
    // One bounded frame cache, keyed on actual normalized sensor input and backend identity.
    // It contains only worker output, not a second full developed image or disk copy.
    let key = cache_key(
        src,
        raw.width,
        crop,
        black,
        white,
        model_id,
        provider,
        &model,
        greycard_code.as_deref(),
    )?;
    let enabled = std::env::var_os("NEFKON_AI_CACHE").is_none_or(|v| v != "0");
    let cached = if enabled {
        let mut slot = ai_cache().lock().map_err(|_| "AI cache lock poisoned")?;
        if slot.as_ref().is_some_and(|(old, _)| *old == key) {
            slot.as_ref().map(|(_, v)| v.clone())
        } else {
            *slot = None;
            None
        }
    } else {
        if let Ok(mut slot) = ai_cache().lock() {
            *slot = None;
        }
        None
    };
    let bytes: Arc<[u8]> = if let Some(cached) = cached {
        cached
    } else {
        let dir = tempfile::tempdir()?;
        let input = dir.path().join("sensor.bin");
        let output = dir.path().join("camera.bin");
        let mut file = std::io::BufWriter::new(File::create_new(&input)?);
        file.write_all(&(w as u32).to_le_bytes())?;
        file.write_all(&(h as u32).to_le_bytes())?;
        let mut row = Vec::with_capacity(w * 4);
        for y in crop.p.y..crop.p.y + h {
            row.clear();
            for x in crop.p.x..crop.p.x + w {
                let k = (y % 2) * 2 + x % 2;
                let v = scale_scalar(src[y * raw.width + x] as f32, black[k], white[k] - black[k]);
                row.extend_from_slice(&v.min(1.).to_le_bytes());
            }
            file.write_all(&row)?;
        }
        file.flush()?;
        drop(file);
        let worker = dir.path().join("worker.py");
        // Embed the already validated packing/inference code so installed GUI does not need repository scripts.
        let code = include_str!("../../../../../scripts/z30_denoise.py");
        let code = code
            .split("if __name__ == \"__main__\":")
            .next()
            .ok_or("invalid embedded worker")?;
        let worker_code = if model_id == 2 {
            String::from(
                r#"import sys,hashlib,importlib.util
from pathlib import Path
import numpy as np, onnxruntime as ort
model,src,dst,provider,code=sys.argv[1:]
if hashlib.sha256(Path(model).read_bytes()).hexdigest()!='ba788a97f247058ea03d14bbf2f289adc8f4666039f27d0d530e6f67d23dd73c': raise ValueError('wrong Nonlocal model hash')
if hashlib.sha256(Path(code).read_bytes()).hexdigest()!='ac5faab5f82c49dda9bd71a390e007a32e78fa8b92a0941a109816991b03ae12': raise ValueError('wrong external noise estimator hash')
spec=importlib.util.spec_from_file_location('nonlocal_noise',code);mod=importlib.util.module_from_spec(spec);sys.modules[spec.name]=mod;spec.loader.exec_module(mod)
s=open_ai_session(model,provider,True)
w,h=map(int,np.fromfile(src,'<u4',2));raw=np.fromfile(src,'<f4',offset=8).reshape(h,w)
pos=((0,0),(0,1),(1,1),(1,0));image=np.stack([raw[y::2,x::2] for y,x in pos]);profile=mod.estimate_noise(image)
variance=profile.variance(image);conditioned=np.concatenate([np.clip(image,0,1),np.sqrt(np.maximum(variance,1e-12))]);height,width=image.shape[1:];halo=40;core=240
ny,nx=(height+core-1)//core,(width+core-1)//core
pad=np.pad(conditioned,((0,0),(halo,ny*core-height+halo),(halo,nx*core-width+halo)),mode='reflect');output=np.empty_like(image)
for y in range(0,height,core):
 for x in range(0,width,core):
  tile=np.ascontiguousarray(pad[None,:,y:y+320,x:x+320]);q=s.run(['denoised_raw'],{'raw_with_noise':tile})[0][0]
  if q.shape!=(4,320,320) or not np.isfinite(q).all(): raise ValueError('invalid Nonlocal prediction')
  cy,cx=min(core,height-y),min(core,width-x);output[:,y:y+cy,x:x+cx]=q[:,halo:halo+cy,halo:halo+cx]
mosaic=np.empty((h,w),np.float32)
for plane,(y,x) in zip(output,pos):mosaic[y::2,x::2]=plane
finish_ai_session(s,provider)
with open(dst,'xb') as f: np.ascontiguousarray(mosaic,dtype='<f4').tofile(f)
"#,
            )
        } else if greycard_code.is_some() {
            String::from(
                r#"import sys, hashlib, importlib.util
from pathlib import Path
import numpy as np, onnxruntime as ort
model,src,dst,provider,code=sys.argv[1:]
if hashlib.sha256(Path(model).read_bytes()).hexdigest()!='c20aed71a45b2a984570e09d8456c54ce8eff43a334b54c7ebb480c21518f9be': raise ValueError('unexpected Greycard model hash')
if hashlib.sha256(Path(code).read_bytes()).hexdigest()!='023c69ee1009cd3e1d40a39d7c8ef2d615d6bdc9353e7dac7711db12a53a50eb': raise ValueError('unexpected Greycard external code hash')
spec=importlib.util.spec_from_file_location('greycard_cli',code); mod=importlib.util.module_from_spec(spec);spec.loader.exec_module(mod)
sess=open_ai_session(model,provider)
w,h=map(int,np.fromfile(src,'<u4',2));raw=np.fromfile(src,'<f4',offset=8).reshape(h,w)
pattern=np.array([[0,1],[1,2]]);aa,bb,_=mod.estimate_noise(raw,pattern)
rgb=mod.denoise_mosaic(raw,pattern,aa,bb,lambda tile:sess.run(['rgb'],{'packed':tile})[0],tile=768,margin=96)
if rgb.shape!=(h,w,3) or not np.isfinite(rgb).all(): raise ValueError('invalid Greycard output')
finish_ai_session(sess,provider)
with open(dst,'xb') as f: np.ascontiguousarray(rgb,dtype='<f4').tofile(f)
"#,
            )
        } else {
            format!(
                "{code}\nimport sys\nmodel,src,dst,provider=sys.argv[1:]\nif digest(Path(model))!=SHA256: raise ValueError('unexpected model digest')\nsession=open_ai_session(model,provider)\nrgb,_=restore(session,Path(src),384)\nfinish_ai_session(session,provider)\nwith open(dst,'xb') as f: np.ascontiguousarray(rgb,dtype='<f4').tofile(f)\n"
            )
        };
        std::fs::write(
            &worker,
            format!(
                "{}\n{worker_code}",
                include_str!("../../../../../scripts/ai_ort_backend.py")
            ),
        )?;

        let mut cmd = Command::new(python);
        cmd.current_dir(dir.path());
        cmd.arg("-B")
            .arg(&worker)
            .arg(&model)
            .arg(&input)
            .arg(&output)
            .arg(provider);
        if let Some(code) = greycard_code {
            cmd.arg(code);
        }
        if let Some(deps) = cfg.dependencies {
            cmd.env("PYTHONPATH", deps);
        }
        if !cfg.dll_paths.is_empty() {
            let mut paths = cfg.dll_paths;
            if let Some(path) = std::env::var_os("PATH") {
                paths.extend(std::env::split_paths(&path));
            }
            cmd.env("PATH", std::env::join_paths(paths)?);
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x08000000);
        }
        let result = cmd.output()?;
        if !result.status.success() {
            let msg = String::from_utf8_lossy(&result.stderr);
            return Err(format!(
                "AI inference failed: {}",
                msg.chars()
                    .rev()
                    .take(1000)
                    .collect::<Vec<_>>()
                    .into_iter()
                    .rev()
                    .collect::<String>()
            )
            .into());
        }
        if let Some(line) = String::from_utf8_lossy(&result.stdout)
            .lines()
            .find(|line| line.starts_with("NEFKON_AI_BACKEND "))
        {
            eprintln!("{line}");
            if let Some(root) = runtime_config_path().and_then(|x| x.parent().map(|p| p.to_owned()))
            {
                if root.is_dir() {
                    let _ = std::fs::write(
                        root.join("last-provider.json"),
                        line.trim_start_matches("NEFKON_AI_BACKEND "),
                    );
                }
            }
        }
        let bytes: Arc<[u8]> = std::fs::read(output)?.into();
        let expected = w
            .checked_mul(h)
            .and_then(|n| n.checked_mul(if model_id == 2 { 4 } else { 12 }));
        if expected != Some(bytes.len()) {
            return Err("invalid AI worker output length".into());
        }
        if enabled && bytes.len() <= 256 * 1024 * 1024 {
            if let Ok(mut slot) = ai_cache().lock() {
                *slot = Some((key, bytes.clone()));
            }
        }
        bytes
    };
    let (mut pixels, plain) = if model_id == 2 {
        if w.checked_mul(h).and_then(|n| n.checked_mul(4)) != Some(bytes.len()) {
            return Err("wrong Nonlocal mosaic size".into());
        }
        let plain = develop_mapped(raw.clone(), None, highlights)?.0;
        let width = raw.width;
        let RawImageData::Integer(src) = &mut raw.data else {
            return Err("not integer RAW".into());
        };
        for (i, chunk) in bytes.chunks_exact(4).enumerate() {
            let y = crop.p.y + i / w;
            let x = crop.p.x + i % w;
            let k = (y % 2) * 2 + x % 2;
            let v = f32::from_le_bytes(chunk.try_into().unwrap());
            if !v.is_finite() {
                return Err("non-finite Nonlocal output".into());
            }
            src[y * width + x] =
                (v.clamp(0., 1.) * (white[k] - black[k]) + black[k]).round() as u16;
        }
        drop(bytes);
        let ai = develop_mapped(raw, None, highlights)?.0;
        (ai.pixels.iter().copied().collect::<Vec<_>>(), plain)
    } else {
        if w.checked_mul(h).and_then(|n| n.checked_mul(12)) != Some(bytes.len()) {
            return Err("wrong AI frame size".into());
        }
        let wb = raw.wb_coeffs;
        let pixels: Vec<_> = bytes
            .par_chunks_exact(12)
            .map(|p| {
                let balanced = std::array::from_fn(|i| {
                    f32::from_le_bytes(p[i * 4..i * 4 + 4].try_into().unwrap()) * wb[i]
                });
                highlights(&multiply_row1(&matrix, &balanced))
            })
            .collect();
        if pixels.iter().flatten().any(|v| !v.is_finite()) {
            return Err("non-finite AI output".into());
        }
        drop(bytes);
        let plain = develop_mapped(raw, None, highlights)?.0;
        (pixels, plain)
    };
    if plain.dimensions() != (w as u32, h as u32) {
        return Err("AI geometry mismatch".into());
    }
    // Retain more original luminance at intermediate strengths, while smoothly interpolating chroma.
    pixels
        .par_iter_mut()
        .zip(plain.pixels.par_iter())
        .for_each(|(ai, &original)| {
            *ai = apply_detail(blend(*ai, original, amount), *ai, original, amount, detail)
        });
    let frame = LinearRgb {
        orientation: plain.orientation,
        width: plain.width,
        height: plain.height,
        pixels: pixels.into(),
    };
    let dimensions = [frame.width, frame.height];
    Ok((
        if let Some(n) = edge {
            frame.preview(n)
        } else {
            frame
        },
        dimensions,
    ))
}
type CachedAi = Option<([u8; 32], Arc<[u8]>)>;
fn ai_cache() -> &'static std::sync::Mutex<CachedAi> {
    static SLOT: std::sync::Mutex<CachedAi> = std::sync::Mutex::new(None);
    &SLOT
}
fn cache_key(
    src: &[u16],
    width: usize,
    crop: Rect,
    black: [f32; 4],
    white: [f32; 4],
    id: u8,
    provider: &str,
    model: &std::path::Path,
    code: Option<&std::path::Path>,
) -> Result<[u8; 32]> {
    let mut sha = Sha256::new();
    sha.update([id]);
    sha.update(provider.as_bytes());
    for name in ["NEFKON_AI_COREML_UNITS", "NEFKON_AI_PROFILE"] {
        if let Some(v) = std::env::var_os(name) {
            sha.update(v.to_string_lossy().as_bytes());
        }
    }
    for x in [width, crop.p.x, crop.p.y, crop.d.w, crop.d.h] {
        sha.update(x.to_le_bytes());
    }
    for x in black.into_iter().chain(white) {
        sha.update(x.to_le_bytes());
    }
    for p in std::iter::once(model).chain(code) {
        let meta = std::fs::metadata(p)?;
        sha.update(p.as_os_str().to_string_lossy().as_bytes());
        sha.update(meta.len().to_le_bytes());
        if let Ok(t) = meta.modified() {
            sha.update(format!("{t:?}").as_bytes());
        }
    }
    let mut buf = Vec::with_capacity(crop.d.w * 2);
    for y in crop.p.y..crop.p.y + crop.d.h {
        buf.clear();
        for x in crop.p.x..crop.p.x + crop.d.w {
            buf.extend_from_slice(&src[y * width + x].to_le_bytes());
        }
        sha.update(&buf);
    }
    Ok(sha.finalize().into())
}
fn serial() -> &'static std::sync::Mutex<()> {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    &LOCK
}
fn highlights(input: &[f32; 3]) -> [f32; 3] {
    let rgb = input.map(|v| v.max(0.));
    let peak = rgb[0].max(rgb[1]).max(rgb[2]);
    let excess = (peak - 1.).max(0.);
    let mix = excess * excess / (1. + excess * excess);
    rgb.map(|v| v + (peak - v) * mix)
}
fn blend(ai: [f32; 3], plain: [f32; 3], amount: u8) -> [f32; 3] {
    let t = f32::from(amount) / 100.;
    let y = |v: [f32; 3]| 0.2126 * v[0] + 0.7152 * v[1] + 0.0722 * v[2];
    let base = y(ai);
    let delta = 0.30 * (y(plain) - base);
    let mid = ai.map(|v| (v + delta * (1. + (v - base) / base.max(0.0001))).max(0.));
    let (from, to, mix) = if t <= 0.5 {
        (plain, mid, 2. * t)
    } else {
        (mid, ai, 2. * t - 1.)
    };
    std::array::from_fn(|i| from[i] * (1. - mix) + to[i] * mix)
}
// Restore only the linear luminance residual; no chroma residual is mixed.
fn apply_detail(
    mixed: [f32; 3],
    denoised: [f32; 3],
    original: [f32; 3],
    amount: u8,
    detail: u8,
) -> [f32; 3] {
    if amount == 0 || detail == 0 {
        return mixed;
    }
    let y = |v: [f32; 3]| 0.2126 * v[0] + 0.7152 * v[1] + 0.0722 * v[2];
    let delta = (y(original) - y(denoised)) * f32::from(detail) / 100. * f32::from(amount) / 100.;
    mixed.map(|v| (v + delta).max(0.))
}
#[test]
fn detail_restores_luminance_without_chroma_residual() {
    let a = [0.2, 0.3, 0.4];
    let b = [0.4, 0.5, 0.6];
    assert_eq!(apply_detail(a, a, b, 100, 0), a);
    let p = apply_detail(a, a, b, 100, 15);
    for k in 0..3 {
        assert!((p[k] - a[k] - 0.03).abs() < 1e-6);
    }
    assert_eq!(apply_detail(a, a, b, 0, 100), a);
}
#[test]
fn strength_endpoints() {
    let a = [0.1, 0.2, 0.3];
    let b = [0.4, 0.2, 0.1];
    assert_eq!(blend(a, b, 0), b);
    assert_eq!(blend(a, b, 100), a);
    assert!(blend([0.; 3], [1.; 3], 50).into_iter().all(f32::is_finite));
}

#[derive(Default, serde::Deserialize)]
#[serde(default, deny_unknown_fields)]
struct RuntimeConfig {
    python: Option<PathBuf>,
    rawnind_model: Option<PathBuf>,
    greycard_model: Option<PathBuf>,
    greycard_code: Option<PathBuf>,
    nonlocal_model: Option<PathBuf>,
    nonlocal_noise: Option<PathBuf>,
    dependencies: Option<PathBuf>,
    dll_paths: Vec<PathBuf>,
    cpu: bool,
    backend: Option<String>,
}
fn runtime_config_path() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("NEFKON_AI_CONFIG") {
        return Some(PathBuf::from(p));
    }
    if cfg!(target_os = "windows") {
        std::env::var_os("LOCALAPPDATA").map(|p| PathBuf::from(p).join("NefKonAI/runtime.toml"))
    } else if cfg!(target_os = "macos") {
        std::env::var_os("HOME")
            .map(|p| PathBuf::from(p).join("Library/Application Support/NefKonAI/runtime.toml"))
    } else {
        std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|p| PathBuf::from(p).join(".config")))
            .map(|p| p.join("NefKonAI/runtime.toml"))
    }
}
fn runtime_config() -> Result<RuntimeConfig> {
    if let Some(path) = runtime_config_path()
        && path.is_file()
    {
        return Ok(toml::from_str(&std::fs::read_to_string(path)?)?);
    }
    Ok(RuntimeConfig::default())
}
fn configured_provider(
    legacy_cpu: bool,
    config: Option<&str>,
    requested: Option<&str>,
    env_cpu: bool,
) -> Result<&'static str> {
    let default = if cfg!(target_os = "windows") {
        "cuda"
    } else {
        "cpu"
    };
    let name = if env_cpu {
        "cpu"
    } else if let Some(s) = requested {
        s
    } else if legacy_cpu {
        "cpu"
    } else {
        config.unwrap_or(default)
    };
    match name.to_ascii_lowercase().as_str() {
        "cpu" => Ok("CPUExecutionProvider"),
        "cuda" => Ok("CUDAExecutionProvider"),
        "coreml" => Ok("CoreMLExecutionProvider"),
        _ => Err("unsupported AI backend: choose cpu, cuda or coreml".into()),
    }
}
#[test]
fn explicit_backend_priority() {
    assert_eq!(
        configured_provider(false, Some("coreml"), None, false).unwrap(),
        "CoreMLExecutionProvider"
    );
    assert_eq!(
        configured_provider(false, Some("coreml"), Some("cuda"), false).unwrap(),
        "CUDAExecutionProvider"
    );
    assert_eq!(
        configured_provider(true, Some("cuda"), None, false).unwrap(),
        "CPUExecutionProvider"
    );
    assert_eq!(
        configured_provider(false, Some("cuda"), Some("coreml"), true).unwrap(),
        "CPUExecutionProvider"
    );
    assert!(configured_provider(false, Some("metal"), None, false).is_err());
}
fn runtime_path(env: &str, config: Option<PathBuf>) -> Option<PathBuf> {
    std::env::var_os(env).map(PathBuf::from).or(config)
}
