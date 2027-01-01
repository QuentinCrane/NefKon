//! RawNIND model-backed local RAW restoration. No network access during render.
use super::*;
use crate::engine::{AiControl, AiProgress};
use sha2::{Digest, Sha256};
use std::{fs::File, io::Write, path::PathBuf, process::Command, sync::Arc};

pub(crate) fn develop_ai(
    mut raw: RawImage,
    amount: u8,
    model_id: u8,
    detail: u8,
    edge: Option<u32>,
    control: Option<&AiControl<'_>>,
) -> Result<(LinearRgb, [u32; 2], Option<Arc<PreviewPair>>)> {
    if amount == 0 {
        let (rgb, dimensions) = develop_owned(raw, edge)?;
        return Ok((rgb, dimensions, None));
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
    let runtime = ResolvedRuntime::load(model_id)?;
    // A viewer request must not wait behind stale work without checking cancellation.
    let _serial = loop {
        check_cancel(control)?;
        match serial().try_lock() {
            Ok(lock) => break lock,
            Err(std::sync::TryLockError::WouldBlock) => {
                std::thread::sleep(std::time::Duration::from_millis(20))
            }
            Err(std::sync::TryLockError::Poisoned(_)) => {
                return Err("AI worker lock poisoned".into());
            }
        }
    };
    let runtime_key = runtime.identity(model_id, control)?;
    let ResolvedRuntime {
        python,
        model,
        greycard_code,
        provider,
        dependencies,
        dll_paths,
    } = runtime;
    // One bounded frame cache, keyed on actual normalized sensor input and backend identity.
    // It contains only worker output, not a second full developed image or disk copy.
    let key = cache_key(src, raw.width, crop, black, white, runtime_key, control)?;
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
    let fresh = cached.is_none();
    let bytes: Arc<Vec<u8>> = if let Some(cached) = cached {
        report(control, AiProgress::Cached);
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
            check_cancel(control)?;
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
if digest_file(model)!='ba788a97f247058ea03d14bbf2f289adc8f4666039f27d0d530e6f67d23dd73c': raise ValueError('wrong Nonlocal model hash')
if digest_file(code)!='ac5faab5f82c49dda9bd71a390e007a32e78fa8b92a0941a109816991b03ae12': raise ValueError('wrong external noise estimator hash')
spec=importlib.util.spec_from_file_location('nonlocal_noise',code);mod=importlib.util.module_from_spec(spec);sys.modules[spec.name]=mod;spec.loader.exec_module(mod)
s=open_ai_session(model,provider,True)
w,h=map(int,np.fromfile(src,'<u4',2));raw=np.fromfile(src,'<f4',offset=8).reshape(h,w)
pos=((0,0),(0,1),(1,1),(1,0));image=np.stack([raw[y::2,x::2] for y,x in pos]);del raw;profile=mod.estimate_noise(image)
variance=profile.variance(image);conditioned=np.concatenate([np.clip(image,0,1),np.sqrt(np.maximum(variance,1e-12))]);height,width=image.shape[1:];del variance,image,profile;halo=40;core=240
ny,nx=(height+core-1)//core,(width+core-1)//core
count=0
print(f"NEFKON_AI_PROGRESS {count} {ny*nx}",flush=True)
row_axis=reflected_axis(height,core,halo);column_axis=reflected_axis(width,core,halo)
mosaic=np.empty((h,w),np.float32)
for y in range(0,height,core):
 rows=row_axis[y:y+320]
 for x in range(0,width,core):
  tile=reflected_tile(conditioned,rows,column_axis[x:x+320]);q=s.run(['denoised_raw'],{'raw_with_noise':tile})[0][0]
  if q.shape!=(4,320,320) or not np.isfinite(q).all(): raise ValueError('invalid Nonlocal prediction')
  cy,cx=min(core,height-y),min(core,width-x);write_mosaic_tile(mosaic,q,pos,y,x,cy,cx,halo)
  count+=1;print(f"NEFKON_AI_PROGRESS {count} {ny*nx}",flush=True)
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
if digest_file(model)!='c20aed71a45b2a984570e09d8456c54ce8eff43a334b54c7ebb480c21518f9be': raise ValueError('unexpected Greycard model hash')
if digest_file(code)!='023c69ee1009cd3e1d40a39d7c8ef2d615d6bdc9353e7dac7711db12a53a50eb': raise ValueError('unexpected Greycard external code hash')
spec=importlib.util.spec_from_file_location('greycard_cli',code); mod=importlib.util.module_from_spec(spec);spec.loader.exec_module(mod)
sess=open_ai_session(model,provider)
w,h=map(int,np.fromfile(src,'<u4',2));raw=np.fromfile(src,'<f4',offset=8).reshape(h,w)
pattern=np.array([[0,1],[1,2]]);aa,bb,_=mod.estimate_noise(raw,pattern)
print('NEFKON_AI_PROGRESS 0 ?',flush=True)
rgb=mod.denoise_mosaic(raw,pattern,aa,bb,lambda tile:sess.run(['rgb'],{'packed':tile})[0],tile=768,margin=96)
if rgb.shape!=(h,w,3) or not np.isfinite(rgb).all(): raise ValueError('invalid Greycard output')
finish_ai_session(sess,provider)
with open(dst,'xb') as f: np.ascontiguousarray(rgb,dtype='<f4').tofile(f)
"#,
            )
        } else {
            format!(
                "{code}\nimport sys\nmodel,src,dst,provider=sys.argv[1:]\nif digest(Path(model))!=SHA256: raise ValueError('unexpected model digest')\nsession=open_ai_session(model,provider)\nrgb,_=restore(session,Path(src),384,report=lambda n,t:print('NEFKON_AI_PROGRESS',n,t,flush=True))\nfinish_ai_session(session,provider)\nwith open(dst,'xb') as f: np.ascontiguousarray(rgb,dtype='<f4').tofile(f)\n"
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
        if let Some(deps) = dependencies {
            cmd.env("PYTHONPATH", deps);
        }
        if !dll_paths.is_empty() {
            let mut paths = dll_paths;
            if let Some(path) = std::env::var_os("PATH") {
                paths.extend(std::env::split_paths(&path));
            }
            cmd.env("PATH", std::env::join_paths(paths)?);
        }
        let result = run_worker(cmd, control)?;
        check_cancel(control)?;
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
                && root.is_dir()
            {
                let _ = std::fs::write(
                    root.join("last-provider.json"),
                    line.trim_start_matches("NEFKON_AI_BACKEND "),
                );
            }
        }
        let expected = w
            .checked_mul(h)
            .and_then(|n| n.checked_mul(if model_id == 2 { 4 } else { 12 }))
            .ok_or("AI worker output size overflow")?;
        // The worker may produce a malformed or unexpectedly large file.
        // Validate size before allocating, and retain the Vec without copying.
        let bytes = Arc::new(read_worker_output(&output, expected, control)?);
        check_cancel(control)?;
        bytes
    };
    // Keep complete valid worker bytes only if the entire render succeeds.
    let cache_candidate =
        (fresh && enabled && bytes.len() <= 256 * 1024 * 1024).then(|| bytes.clone());
    check_cancel(control)?;
    report(control, AiProgress::Finishing);
    let (mut ai, plain, dimensions) = if model_id == 2 {
        if w.checked_mul(h).and_then(|n| n.checked_mul(4)) != Some(bytes.len()) {
            return Err("wrong Nonlocal mosaic size".into());
        }
        let (plain, dimensions) = develop_mapped(raw.clone(), edge, highlights)?;
        let width = raw.width;
        let RawImageData::Integer(src) = &mut raw.data else {
            return Err("not integer RAW".into());
        };
        for (row, samples) in bytes.chunks_exact(w * 4).enumerate() {
            check_cancel(control)?;
            let y = crop.p.y + row;
            let dst = &mut src[y * width + crop.p.x..y * width + crop.p.x + w];
            for (col, (out, chunk)) in dst.iter_mut().zip(samples.as_chunks::<4>().0).enumerate() {
                let k = (y % 2) * 2 + (crop.p.x + col) % 2;
                let v = f32::from_le_bytes(*chunk);
                if !v.is_finite() {
                    return Err("non-finite Nonlocal output".into());
                }
                *out = (v.clamp(0., 1.) * (white[k] - black[k]) + black[k]).round() as u16;
            }
        }
        drop(bytes);
        let (ai, ai_dimensions) = develop_mapped(raw, edge, highlights)?;
        if ai_dimensions != dimensions {
            return Err("AI geometry mismatch".into());
        }
        (ai, plain, dimensions)
    } else {
        if w.checked_mul(h).and_then(|n| n.checked_mul(12)) != Some(bytes.len()) {
            return Err("wrong AI frame size".into());
        }
        let wb = raw.wb_coeffs;
        let map = |p: &[u8]| {
            let balanced = std::array::from_fn(|i| {
                f32::from_le_bytes(p[i * 4..i * 4 + 4].try_into().unwrap()) * wb[i]
            });
            highlights(&multiply_row1(&matrix, &balanced))
        };
        let pixels = if let Some(n) = edge {
            // Validate calibrated values even at unsampled positions, but do
            // not create a full-size RGB float image just to discard it.
            sample_worker_rgb(&bytes, w, h, n, map)?
        } else {
            let pixels: Vec<_> = bytes.par_chunks_exact(12).map(map).collect();
            if pixels.iter().flatten().any(|v| !v.is_finite()) {
                return Err("non-finite AI output".into());
            }
            pixels
        };
        drop(bytes);
        let (plain, dimensions) = develop_mapped(raw, edge, highlights)?;
        if pixels.len() != plain.pixels.len() {
            return Err("AI geometry mismatch".into());
        }
        let ai = LinearRgb {
            orientation: plain.orientation,
            width: plain.width,
            height: plain.height,
            pixels: pixels.into(),
        };
        (ai, plain, dimensions)
    };
    check_cancel(control)?;
    if dimensions != [w as u32, h as u32]
        || ai.dimensions() != plain.dimensions()
        || ai.orientation != plain.orientation
    {
        return Err("AI geometry mismatch".into());
    }
    if edge.is_some() {
        let pair = PreviewPair {
            runtime_key,
            dimensions,
            plain,
            ai,
        };
        let pair = Arc::new(pair);
        check_cancel(control)?;
        let (rgb, dimensions) = pair.blended(amount, detail, control)?;
        let retained = (enabled && pair.bytes() <= 64 * 1024 * 1024).then_some(pair);
        check_cancel(control)?;
        publish_worker_cache(key, cache_candidate);
        return Ok((rgb, dimensions, retained));
    }
    // A full RGB frame is already owned. Reuse it rather than duplicating
    // the Nonlocal RGB output before blending. The aligned case is only
    // possible for a sampled frame; keep a safe fallback if that ever changes.
    let storage = std::mem::replace(&mut ai.pixels, super::super::LinearPixels::Vec(Vec::new()));
    #[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
    let super::super::LinearPixels::Vec(mut pixels) = storage;
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    let mut pixels = match storage {
        super::super::LinearPixels::Vec(v) => v,
        super::super::LinearPixels::Aligned(a) => a.iter().copied().collect(),
    };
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
    check_cancel(control)?;
    publish_worker_cache(key, cache_candidate);
    Ok((frame, dimensions, None))
}

fn sample_worker_rgb(
    bytes: &[u8],
    w: usize,
    h: usize,
    edge: u32,
    map: impl Fn(&[u8]) -> [f32; 3] + Sync,
) -> Result<Vec<[f32; 3]>> {
    let stride = w.checked_mul(12).ok_or("AI scanline overflow")?;
    if w == 0 || h == 0 || stride.checked_mul(h) != Some(bytes.len()) {
        return Err("wrong AI frame size".into());
    }
    let step = w.max(h).div_ceil(edge.max(1) as usize);
    let width = w.div_ceil(step);
    let height = h.div_ceil(step);
    let rows = step.min(h);
    let group_size = stride.checked_mul(rows).ok_or("AI sample band overflow")?;
    let mut pixels = vec![[0.; 3]; width * height];
    let valid = pixels
        .par_chunks_mut(width)
        .zip(bytes.par_chunks(group_size))
        .all(|(dst, group)| {
            for (row, samples) in group.chunks_exact(stride).enumerate() {
                for (col, p) in samples.as_chunks::<12>().0.iter().enumerate() {
                    let value = map(p);
                    if !value.iter().all(|v| v.is_finite()) {
                        return false;
                    }
                    if row == 0 && col % step == 0 {
                        dst[col / step] = value;
                    }
                }
            }
            true
        });
    if !valid {
        return Err("non-finite AI output".into());
    }
    Ok(pixels)
}

#[test]
fn sampled_worker_rows_match_full_calibration_and_reject_unsampled_nonfinite() {
    for (w, h, edge) in [(8, 6, 3), (1, 79, 10), (97, 1, 4), (29, 31, 8), (2, 2, 20)] {
        let bytes = (0..w * h * 3)
            .flat_map(|n| ((n as f32) * 0.125).to_le_bytes())
            .collect::<Vec<_>>();
        let map = |p: &[u8]| {
            std::array::from_fn(|i| {
                f32::from_le_bytes(p[i * 4..i * 4 + 4].try_into().unwrap()) * (i as f32 + 1.25)
            })
        };
        let step = usize::max(w, h).div_ceil(edge as usize);
        let want = bytes
            .chunks_exact(w * 12)
            .step_by(step)
            .flat_map(|row| row.as_chunks::<12>().0.iter().step_by(step).map(|p| map(p)))
            .collect::<Vec<_>>();
        assert_eq!(sample_worker_rgb(&bytes, w, h, edge, map).unwrap(), want);
    }
    let bytes = vec![0; 8 * 8 * 12];
    let bad = |p: &[u8]| {
        if p.as_ptr() == bytes[12..].as_ptr() {
            [f32::NAN, 0., 0.]
        } else {
            [0.; 3]
        }
    };
    assert!(sample_worker_rgb(&bytes, 8, 8, 2, bad).is_err());
}

fn publish_worker_cache(key: [u8; 32], candidate: Option<Arc<Vec<u8>>>) {
    if let Some(bytes) = candidate
        && let Ok(mut slot) = ai_cache().lock()
    {
        *slot = Some((key, bytes));
    }
}

fn read_worker_output(
    path: &std::path::Path,
    expected: usize,
    control: Option<&AiControl<'_>>,
) -> Result<Vec<u8>> {
    use std::io::Read;
    check_cancel(control)?;
    let file = File::open(path)?;
    let meta = file.metadata()?;
    let expected_u64 = u64::try_from(expected)?;
    if !meta.is_file() || meta.len() != expected_u64 {
        return Err("invalid AI worker output length".into());
    }
    // An output that grows after the metadata check must not trigger an
    // unbounded allocation. One extra byte detects growth; cancellation is
    // polled while reading bounded chunks.
    let bound = expected
        .checked_add(1)
        .ok_or("AI worker output size overflow")?;
    let mut reader = file.take(u64::try_from(bound)?);
    let mut bytes = Vec::new();
    bytes.try_reserve_exact(bound)?;
    let mut chunk = vec![0u8; (256 * 1024).min(bound)];
    loop {
        check_cancel(control)?;
        let n = reader.read(&mut chunk)?;
        if n == 0 {
            break;
        }
        bytes.extend_from_slice(&chunk[..n]);
    }
    if bytes.len() != expected || !expected.is_multiple_of(4) {
        return Err("invalid AI worker output length".into());
    }
    // All worker contracts are little-endian float32. Validate the source
    // values before highlights/max() can mask NaNs and before any cache write.
    for group in bytes.chunks(256 * 1024) {
        check_cancel(control)?;
        if group
            .as_chunks::<4>()
            .0
            .iter()
            .any(|sample| !f32::from_le_bytes(*sample).is_finite())
        {
            return Err("non-finite AI worker output".into());
        }
    }
    Ok(bytes)
}

#[test]
fn worker_output_read_rejects_nonfinite_values_even_at_exact_length() {
    let file = tempfile::NamedTempFile::new().unwrap();
    for invalid in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&0.5f32.to_le_bytes());
        bytes.extend_from_slice(&invalid.to_le_bytes());
        std::fs::write(file.path(), bytes).unwrap();
        let error = read_worker_output(file.path(), 8, None).unwrap_err();
        assert!(error.to_string().contains("non-finite"));
    }
}

#[test]
fn worker_output_read_rejects_truncated_and_oversized_files() {
    let file = tempfile::NamedTempFile::new().unwrap();
    for size in [7, 9, 1024 * 1024] {
        std::fs::write(file.path(), vec![0x55; size]).unwrap();
        assert!(read_worker_output(file.path(), 8, None).is_err());
    }
    std::fs::write(file.path(), [0x33; 8]).unwrap();
    assert_eq!(read_worker_output(file.path(), 8, None).unwrap(), [0x33; 8]);
    let cancel = AiControl {
        cancelled: &|| true,
        progress: &|_| {},
    };
    assert!(read_worker_output(file.path(), 8, Some(&cancel)).is_err());
}

fn check_cancel(control: Option<&AiControl<'_>>) -> Result<()> {
    if let Some(c) = control {
        c.check()?;
    }
    Ok(())
}
fn report(control: Option<&AiControl<'_>>, progress: AiProgress) {
    if let Some(c) = control {
        (c.progress)(progress);
    }
}
fn parse_progress(line: &str) -> Option<AiProgress> {
    let mut fields = line.split_whitespace();
    if fields.next()? != "NEFKON_AI_PROGRESS" {
        return None;
    }
    let done: usize = fields.next()?.parse().ok()?;
    let total = match fields.next()? {
        "?" => None,
        text => Some(text.parse::<usize>().ok()?),
    };
    if fields.next().is_some() || total.is_some_and(|n| n == 0 || done > n) {
        return None;
    }
    Some(AiProgress::Inference { done, total })
}
// Read both pipes concurrently so ONNX warnings cannot deadlock the process.
// Poll the child independently of the pipes; cancel terminates and reaps it.
fn run_worker(cmd: Command, control: Option<&AiControl<'_>>) -> Result<std::process::Output> {
    // A configurable hard bound even if a provider deadlocks or the viewer did not
    // supply a cancellation callback. CPU inference can take several minutes.
    let seconds = std::env::var("NEFKON_AI_TIMEOUT_SECONDS")
        .ok()
        .and_then(|value| value.parse::<u64>().ok())
        .filter(|seconds| (5..=7200).contains(seconds))
        .unwrap_or(1800);
    run_worker_with_timeout(cmd, control, std::time::Duration::from_secs(seconds))
}

const MAX_WORKER_LINE: usize = 65536;

// Keep the protocol line-oriented without allocating unbounded memory for a
// malformed progress/logger line. An oversized line is discarded entirely,
// not split into fragments that could be misinterpreted as progress.
fn read_worker_line(
    reader: &mut impl std::io::BufRead,
    bytes: &mut Vec<u8>,
) -> std::io::Result<Option<bool>> {
    bytes.clear();
    let mut overflow = false;
    let mut seen = false;
    loop {
        let buffer = reader.fill_buf()?;
        if buffer.is_empty() {
            return Ok(seen.then_some(!overflow));
        }
        seen = true;
        let end = buffer.iter().position(|&v| v == b'\n');
        let count = end.map_or(buffer.len(), |pos| pos + 1);
        if !overflow {
            if count > MAX_WORKER_LINE.saturating_sub(bytes.len()) {
                overflow = true;
                bytes.clear();
            } else {
                bytes.extend_from_slice(&buffer[..count]);
            }
        }
        reader.consume(count);
        if end.is_some() {
            return Ok(Some(!overflow));
        }
    }
}

#[test]
fn oversized_worker_line_is_discarded_without_losing_following_progress() {
    let mut payload = vec![b'x'; MAX_WORKER_LINE * 32];
    payload.extend_from_slice(b"NEFKON_AI_PROGRESS 99 99\nNEFKON_AI_PROGRESS 1 9\n");
    let mut input = std::io::BufReader::with_capacity(113, std::io::Cursor::new(payload));
    let mut line = Vec::new();
    assert_eq!(
        read_worker_line(&mut input, &mut line).unwrap(),
        Some(false)
    );
    assert!(line.is_empty());
    assert!(line.capacity() <= MAX_WORKER_LINE * 2);
    assert_eq!(read_worker_line(&mut input, &mut line).unwrap(), Some(true));
    assert_eq!(
        parse_progress(&String::from_utf8_lossy(&line)),
        Some(AiProgress::Inference {
            done: 1,
            total: Some(9)
        })
    );
    assert_eq!(read_worker_line(&mut input, &mut line).unwrap(), None);
}

fn run_worker_with_timeout(
    mut cmd: Command,
    control: Option<&AiControl<'_>>,
    timeout: std::time::Duration,
) -> Result<std::process::Output> {
    use std::{
        io::{BufReader, Read},
        process::Stdio,
        sync::mpsc,
        time::{Duration, Instant},
    };
    check_cancel(control)?;
    cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
    #[cfg(windows)]
    let (job, mut child) = nefkon_windows_worker_job::Job::spawn(&mut cmd)?;
    #[cfg(not(windows))]
    let mut child = cmd.spawn()?;
    let started = Instant::now();
    let stdout = child.stdout.take().expect("piped stdout");
    let mut stderr = child.stderr.take().expect("piped stderr");
    let (tx, rx) = mpsc::sync_channel(64);
    let reader = std::thread::spawn(move || {
        let mut pipe = BufReader::new(stdout);
        let mut bytes = Vec::new();
        while let Some(complete) = read_worker_line(&mut pipe, &mut bytes)? {
            if complete && tx.send(std::mem::take(&mut bytes)).is_err() {
                return Ok::<_, std::io::Error>(());
            }
        }
        Ok(())
    });
    let errors = std::thread::spawn(move || {
        let mut buf = Vec::new();
        let mut chunk = [0u8; 8192];
        while let Ok(n) = stderr.read(&mut chunk) {
            if n == 0 {
                break;
            }
            buf.extend_from_slice(&chunk[..n]);
            if buf.len() > 65536 {
                buf.drain(..buf.len() - 65536);
            }
        }
        buf
    });
    let mut output = Vec::new();
    let mut consume = |bytes: Vec<u8>| {
        if let Some(p) = parse_progress(&String::from_utf8_lossy(&bytes)) {
            report(control, p);
        } else if output.len() < 65536 {
            output.extend_from_slice(&bytes[..bytes.len().min(65536 - output.len())]);
        }
    };
    // Session setup/model verification is indeterminate. Tile totals arrive only after known.
    report(
        control,
        AiProgress::Inference {
            done: 0,
            total: None,
        },
    );
    let status = loop {
        if let Err(error) = check_cancel(control) {
            break Err(error);
        }
        if started.elapsed() >= timeout {
            break Err(format!("AI worker timed out after {} seconds", timeout.as_secs()).into());
        }
        match child.try_wait() {
            Ok(Some(status)) => break Ok(status),
            Ok(None) => {}
            Err(error) => break Err(error.into()),
        }
        match rx.recv_timeout(Duration::from_millis(20)) {
            Ok(bytes) => consume(bytes),
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                std::thread::sleep(Duration::from_millis(20))
            }
        }
    };
    // Closing the private job also kills any launcher children, before joining
    // readers. This is necessary even when the immediate child exited first.
    #[cfg(windows)]
    drop(job);
    if status.is_err() {
        let _ = child.kill();
    }
    // Bounded pipe drain and child reap: an inherited handle / misbehaving
    // provider must never trap a cancelled render in JoinHandle::join().
    let drain_until = Instant::now() + Duration::from_secs(3);
    while !(reader.is_finished()
        && errors.is_finished()
        && child.try_wait().ok().flatten().is_some())
        && Instant::now() < drain_until
    {
        match rx.recv_timeout(Duration::from_millis(20)) {
            Ok(bytes) if status.is_ok() => consume(bytes),
            Ok(_) | Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                std::thread::sleep(Duration::from_millis(20))
            }
        }
    }
    if !(reader.is_finished() && errors.is_finished()) {
        return Err(status
            .err()
            .unwrap_or_else(|| "AI worker pipes did not close".into()));
    }
    let reader_status = reader
        .join()
        .map_err(|_| "AI worker stdout reader failed")?;
    if status.is_ok() {
        reader_status?;
        for bytes in rx.try_iter() {
            consume(bytes);
        }
    }
    let stderr = errors
        .join()
        .map_err(|_| "AI worker stderr reader failed")?;
    Ok(std::process::Output {
        status: status?,
        stdout: output,
        stderr,
    })
}
#[test]
fn actual_worker_progress_protocol_rejects_invalid_counts() {
    assert_eq!(
        parse_progress("NEFKON_AI_PROGRESS 3 7"),
        Some(AiProgress::Inference {
            done: 3,
            total: Some(7)
        })
    );
    assert_eq!(
        parse_progress("NEFKON_AI_PROGRESS 0 ?"),
        Some(AiProgress::Inference {
            done: 0,
            total: None
        })
    );
    for invalid in [
        "NEFKON_AI_PROGRESS 3 2",
        "NEFKON_AI_PROGRESS 0 0",
        "NEFKON_AI_PROGRESS 1 3 extra",
        "provider warning",
    ] {
        assert_eq!(parse_progress(invalid), None);
    }
}
#[test]
fn worker_fixture() {
    if std::env::var_os("NEFKON_TEST_AI_FIXTURE").is_some() {
        println!(
            "
NEFKON_AI_PROGRESS 1 9"
        );
        std::io::stdout().flush().unwrap();
        std::thread::sleep(std::time::Duration::from_secs(15));
    }
}

#[cfg(windows)]
#[test]
fn worker_descendant_fixture() {
    use std::time::Duration;
    let Some(mode) = std::env::var_os("NEFKON_TEST_AI_DESCENDANT") else {
        return;
    };
    let marker = std::path::PathBuf::from(std::env::var_os("NEFKON_TEST_AI_MARKER").unwrap());
    if mode == "leaf" {
        // Report only after a grandchild has really started and owns inherited pipes.
        println!("\nNEFKON_AI_PROGRESS 1 9");
        std::io::stdout().flush().unwrap();
        std::thread::sleep(Duration::from_secs(3));
        std::fs::write(marker, b"escaped job").unwrap();
    } else {
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "render::bayer::ai::worker_descendant_fixture",
                "--nocapture",
            ])
            .env("NEFKON_TEST_AI_DESCENDANT", "leaf")
            .spawn()
            .unwrap();
        let _ = child.wait();
    }
}

#[cfg(windows)]
#[test]
fn worker_cancels_descendants_and_inherited_pipes() {
    use std::{
        cell::Cell,
        time::{Duration, Instant},
    };
    let dir = tempfile::tempdir().unwrap();
    let marker = dir.path().join("late.txt");
    let mut cmd = Command::new(std::env::current_exe().unwrap());
    cmd.args([
        "--exact",
        "render::bayer::ai::worker_descendant_fixture",
        "--nocapture",
    ])
    .env("NEFKON_TEST_AI_DESCENDANT", "parent")
    .env("NEFKON_TEST_AI_MARKER", &marker);
    let observed = Cell::new(false);
    let started = Instant::now();
    let control = AiControl {
        cancelled: &|| observed.get(),
        progress: &|p| {
            if p == (AiProgress::Inference {
                done: 1,
                total: Some(9),
            }) {
                observed.set(true);
            }
        },
    };
    let err = run_worker_with_timeout(cmd, Some(&control), Duration::from_secs(8)).unwrap_err();
    assert!(observed.get(), "grandchild never started");
    assert!(err.to_string().contains("cancelled"));
    assert!(
        started.elapsed() < Duration::from_secs(3),
        "inherited pipes delayed cancellation"
    );
    std::thread::sleep(Duration::from_millis(3200));
    assert!(!marker.exists(), "descendant escaped job termination");
}

// Optional real Windows venv-launcher integration test. The main unit
// suite is independent of Python; CI or a developer supplies a test venv.
#[cfg(windows)]
#[test]
fn worker_venv_launcher_cancellation() {
    use std::{
        cell::Cell,
        time::{Duration, Instant},
    };
    let Some(python) = std::env::var_os("NEFKON_TEST_PYTHON_VENV") else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let marker = dir.path().join("escaped.txt");
    let mut cmd = Command::new(python);
    cmd.args(["-u", "-c", "import pathlib,sys,time; print('NEFKON_AI_PROGRESS 1 9',flush=True); time.sleep(3); pathlib.Path(sys.argv[1]).write_text('escaped')"])
        .arg(&marker);
    let saw_worker = Cell::new(false);
    let start = Instant::now();
    let control = AiControl {
        cancelled: &|| saw_worker.get(),
        progress: &|p| {
            if p == (AiProgress::Inference {
                done: 1,
                total: Some(9),
            }) {
                saw_worker.set(true);
            }
        },
    };
    let error = run_worker_with_timeout(cmd, Some(&control), Duration::from_secs(8)).unwrap_err();
    assert!(saw_worker.get(), "venv worker did not emit progress");
    assert!(error.to_string().contains("cancelled"));
    assert!(start.elapsed() < Duration::from_secs(3));
    std::thread::sleep(Duration::from_millis(3200));
    assert!(!marker.exists(), "venv worker survived cancellation");
}

#[test]
fn worker_timeout_does_not_block_on_pipes() {
    use std::time::{Duration, Instant};
    let mut cmd = Command::new(std::env::current_exe().unwrap());
    cmd.args([
        "--exact",
        "render::bayer::ai::worker_fixture",
        "--nocapture",
    ])
    .env("NEFKON_TEST_AI_FIXTURE", "1");
    let start = Instant::now();
    let error = run_worker_with_timeout(cmd, None, Duration::from_millis(150)).unwrap_err();
    assert!(error.to_string().contains("timed out"));
    assert!(start.elapsed() < Duration::from_secs(5));
}

#[test]
fn worker_is_cancelled_immediately_after_real_progress() {
    use std::{
        cell::Cell,
        time::{Duration, Instant},
    };
    let mut cmd = Command::new(std::env::current_exe().unwrap());
    cmd.args([
        "--exact",
        "render::bayer::ai::worker_fixture",
        "--nocapture",
    ])
    .env("NEFKON_TEST_AI_FIXTURE", "1");
    let tile_seen = Cell::new(false);
    let started = Instant::now();
    let control = AiControl {
        cancelled: &|| tile_seen.get() || started.elapsed() > Duration::from_secs(3),
        progress: &|progress| {
            if progress
                == (AiProgress::Inference {
                    done: 1,
                    total: Some(9),
                })
            {
                tile_seen.set(true);
            }
        },
    };
    let err = run_worker(cmd, Some(&control)).unwrap_err();
    assert!(tile_seen.get(), "child tile event was not observed");
    assert!(err.to_string().contains("cancelled"));
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "worker was not promptly reaped"
    );
}

// One additional bounded exact-sampling preview pair; no full-size duplicate
// retained. Pixel-wise blending commutes with the nearest-sample preview.
pub(crate) struct PreviewPair {
    pub(crate) runtime_key: [u8; 32],
    dimensions: [u32; 2],
    plain: LinearRgb,
    ai: LinearRgb,
}
impl PreviewPair {
    fn bytes(&self) -> usize {
        (self.ai.pixels.len() + self.plain.pixels.len()) * std::mem::size_of::<[f32; 3]>()
    }
    pub(crate) fn blended(
        &self,
        amount: u8,
        detail: u8,
        control: Option<&AiControl<'_>>,
    ) -> Result<(LinearRgb, [u32; 2])> {
        let pixels = self
            .ai
            .pixels
            .par_iter()
            .zip(self.plain.pixels.par_iter())
            .map(|(&ai, &plain)| apply_detail(blend(ai, plain, amount), ai, plain, amount, detail))
            .collect::<Vec<_>>();
        check_cancel(control)?;
        Ok((
            LinearRgb {
                orientation: self.ai.orientation,
                width: self.ai.width,
                height: self.ai.height,
                pixels: pixels.into(),
            },
            self.dimensions,
        ))
    }
}
#[test]
fn sampled_pair_blends_exactly_like_full_frame_then_preview() {
    let make = |offset: f32| LinearRgb {
        orientation: image::metadata::Orientation::NoTransforms,
        width: 8,
        height: 6,
        pixels: (0..48)
            .map(|i| [i as f32 * 0.01 + offset, 0.3 + offset, 0.7])
            .collect::<Vec<_>>()
            .into(),
    };
    let (plain, ai) = (make(0.1), make(0.0));
    let pair = PreviewPair {
        runtime_key: [0; 32],
        dimensions: [8, 6],
        plain: plain.preview(3),
        ai: ai.preview(3),
    };
    for amount in [15, 50, 85, 100] {
        let full = LinearRgb {
            orientation: ai.orientation,
            width: ai.width,
            height: ai.height,
            pixels: ai
                .pixels
                .iter()
                .zip(plain.pixels.iter())
                .map(|(&a, &b)| apply_detail(blend(a, b, amount), a, b, amount, 15))
                .collect::<Vec<_>>()
                .into(),
        }
        .preview(3);
        let (hot, dimensions) = pair.blended(amount, 15, None).unwrap();
        assert_eq!(dimensions, [8, 6]);
        assert_eq!(&*hot.pixels, &*full.pixels);
    }
}
type CachedAi = Option<([u8; 32], Arc<Vec<u8>>)>;
fn ai_cache() -> &'static std::sync::Mutex<CachedAi> {
    static SLOT: std::sync::Mutex<CachedAi> = std::sync::Mutex::new(None);
    &SLOT
}
struct ResolvedRuntime {
    python: PathBuf,
    model: PathBuf,
    greycard_code: Option<PathBuf>,
    provider: &'static str,
    dependencies: Option<PathBuf>,
    dll_paths: Vec<PathBuf>,
}

impl ResolvedRuntime {
    fn load(model_id: u8) -> Result<Self> {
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
        let provider = configured_provider(
            cfg.cpu,
            cfg.backend.as_deref(),
            std::env::var("NEFKON_AI_BACKEND").ok().as_deref(),
            std::env::var_os("NEFKON_AI_CPU").is_some_and(|v| !v.is_empty() && v != "0"),
        )?;
        // The worker uses a private temporary working directory. Resolve
        // path-bearing values against the caller's directory first; a bare
        // Python executable name retains PATH lookup semantics.
        let python = if python.components().count() == 1 {
            python
        } else {
            std::path::absolute(python)?
        };
        Ok(Self {
            python,
            model: std::path::absolute(model)?,
            greycard_code: greycard_code.map(std::path::absolute).transpose()?,
            provider,
            dependencies: cfg.dependencies.map(std::path::absolute).transpose()?,
            dll_paths: cfg
                .dll_paths
                .into_iter()
                .map(std::path::absolute)
                .collect::<std::io::Result<Vec<_>>>()?,
        })
    }

    fn identity(&self, id: u8, control: Option<&AiControl<'_>>) -> Result<[u8; 32]> {
        let Self {
            python,
            model,
            greycard_code,
            provider,
            dependencies,
            dll_paths,
        } = self;
        let code = greycard_code.as_deref();
        let dependencies = dependencies.as_deref();
        let python = python.as_path();
        let mut sha = Sha256::new();
        sha.update(b"NefKonAIRuntimeV4");
        sha.update(include_bytes!("../../../../../scripts/z30_denoise.py"));
        sha.update(include_bytes!("../../../../../scripts/ai_ort_backend.py"));
        sha.update([id]);
        sha.update(provider.as_bytes());
        for name in [
            "NEFKON_AI_COREML_UNITS",
            "NEFKON_AI_PROFILE",
            "PATH",
            "PYTHONPATH",
        ] {
            hash_runtime_field(&mut sha, name, std::env::var_os(name).as_deref());
        }
        // Cache hits must never skip the model/filter integrity check: file paths,
        // lengths and mtimes can collide. Hash actual bytes with bounded memory.
        let (model_hash, code_hash) = match id {
            1 => (
                "c20aed71a45b2a984570e09d8456c54ce8eff43a334b54c7ebb480c21518f9be",
                Some("023c69ee1009cd3e1d40a39d7c8ef2d615d6bdc9353e7dac7711db12a53a50eb"),
            ),
            2 => (
                "ba788a97f247058ea03d14bbf2f289adc8f4666039f27d0d530e6f67d23dd73c",
                Some("ac5faab5f82c49dda9bd71a390e007a32e78fa8b92a0941a109816991b03ae12"),
            ),
            _ => (
                "5111f19a66a9377002e2ff4ca87de8e3303085b33e6dc11746e42ce811bf6cc1",
                None,
            ),
        };
        sha.update(verified_digest(model, model_hash, control)?);
        match (code, code_hash) {
            (Some(path), Some(expected)) => sha.update(verified_digest(path, expected, control)?),
            (None, None) => {}
            _ => return Err("AI auxiliary code identity mismatch".into()),
        }
        // Role tags matter: a directory supplied as PYTHONPATH and the same
        // directory supplied as DLL search path are not the same runtime.
        hash_runtime_paths(&mut sha, python, dependencies, dll_paths);
        Ok(sha.finalize().into())
    }
}

fn hash_runtime_field(sha: &mut Sha256, tag: &str, value: Option<&std::ffi::OsStr>) {
    sha.update(tag.len().to_le_bytes());
    sha.update(tag.as_bytes());
    sha.update([u8::from(value.is_some())]);
    if let Some(value) = value {
        let data = value.as_encoded_bytes();
        sha.update(data.len().to_le_bytes());
        sha.update(data);
    }
}

fn hash_runtime_paths(
    sha: &mut Sha256,
    python: &std::path::Path,
    dependencies: Option<&std::path::Path>,
    dll_paths: &[PathBuf],
) {
    let mut path_field = |tag: &str, path: Option<&std::path::Path>| {
        hash_runtime_field(sha, tag, path.map(|p| p.as_os_str()));
        let metadata = path.and_then(|p| std::fs::metadata(p).ok());
        sha.update([u8::from(metadata.is_some())]);
        if let Some(meta) = metadata {
            sha.update(meta.len().to_le_bytes());
            let modified = meta.modified().ok().map(|t| format!("{t:?}"));
            hash_runtime_field(sha, "mtime", modified.as_deref().map(std::ffi::OsStr::new));
        }
    };
    path_field("python", Some(python));
    path_field("dependencies", dependencies);
    for p in dll_paths {
        path_field("dll", Some(p));
    }
    // Distinguish an empty ordered DLL path list from one with a single entry.
    sha.update(dll_paths.len().to_le_bytes());
}

#[test]
fn runtime_fingerprint_distinguishes_path_roles_and_field_boundaries() {
    let dir = tempfile::tempdir().unwrap();
    let python = dir.path().join("python.exe");
    let deps = dir.path().join("deps");
    std::fs::write(&python, b"python").unwrap();
    std::fs::create_dir(&deps).unwrap();
    let mut a = Sha256::new();
    let mut b = Sha256::new();
    hash_runtime_paths(&mut a, &python, Some(&deps), &[]);
    hash_runtime_paths(&mut b, &python, None, &[deps]);
    assert_ne!(a.finalize(), b.finalize());
    let mut a = Sha256::new();
    let mut b = Sha256::new();
    hash_runtime_field(&mut a, "a", Some(std::ffi::OsStr::new("xy")));
    hash_runtime_field(&mut a, "b", Some(std::ffi::OsStr::new("z")));
    hash_runtime_field(&mut b, "a", Some(std::ffi::OsStr::new("x")));
    hash_runtime_field(&mut b, "b", Some(std::ffi::OsStr::new("yz")));
    assert_ne!(a.finalize(), b.finalize());
}

/// Revalidate model/auxiliary code and the selected backend prior to reusing
/// cached immutable preview pixels, without decoding the RAW again.
pub(crate) fn verified_runtime_identity(
    id: u8,
    control: Option<&AiControl<'_>>,
) -> Result<[u8; 32]> {
    ResolvedRuntime::load(id)?.identity(id, control)
}

fn cache_key(
    src: &[u16],
    width: usize,
    crop: Rect,
    black: [f32; 4],
    white: [f32; 4],
    runtime_key: [u8; 32],
    control: Option<&AiControl<'_>>,
) -> Result<[u8; 32]> {
    let mut sha = Sha256::new();
    sha.update(b"NefKonAIFrameV3");
    sha.update(runtime_key);
    for x in [width, crop.p.x, crop.p.y, crop.d.w, crop.d.h] {
        sha.update(x.to_le_bytes());
    }
    for x in black.into_iter().chain(white) {
        sha.update(x.to_le_bytes());
    }
    hash_sensor_rows(&mut sha, src, width, control)?;
    Ok(sha.finalize().into())
}

fn hash_sensor_rows(
    sha: &mut Sha256,
    src: &[u16],
    width: usize,
    control: Option<&AiControl<'_>>,
) -> Result<()> {
    #[cfg(target_endian = "big")]
    let mut buf = Vec::with_capacity(width * 2);
    for row in src.chunks(width) {
        check_cancel(control)?;
        #[cfg(target_endian = "little")]
        sha.update(bytemuck::cast_slice::<u16, u8>(row));
        #[cfg(target_endian = "big")]
        {
            buf.clear();
            for sample in row {
                buf.extend_from_slice(&sample.to_le_bytes());
            }
            sha.update(&buf);
        }
    }
    Ok(())
}

#[cfg(test)]
fn reference_sensor_digest(src: &[u16], width: usize) -> [u8; 32] {
    let mut sha = Sha256::new();
    let mut buf = Vec::with_capacity(width * 2);
    for row in src.chunks(width) {
        buf.clear();
        for sample in row {
            buf.extend_from_slice(&sample.to_le_bytes());
        }
        sha.update(&buf);
    }
    sha.finalize().into()
}

#[test]
fn sensor_hash_is_exact_for_rows_and_changed_samples() {
    let mut src: Vec<u16> = (0..979).map(|i| (i * 373) as u16).collect();
    for width in [1, 7, 64, 1500] {
        let mut sha = Sha256::new();
        hash_sensor_rows(&mut sha, &src, width, None).unwrap();
        let digest: [u8; 32] = sha.finalize().into();
        assert_eq!(digest, reference_sensor_digest(&src, width));
        src[83] ^= 1;
        let mut changed = Sha256::new();
        hash_sensor_rows(&mut changed, &src, width, None).unwrap();
        assert_ne!(digest, <[u8; 32]>::from(changed.finalize()));
    }
}

#[test]
#[ignore = "synthetic sensor hash timing in release mode"]
fn compare_sensor_hash_cost() {
    let width = 5568;
    let src: Vec<u16> = (0..width * 3712).map(|i| (i * 373) as u16).collect();
    let mut before = Vec::new();
    let mut after = Vec::new();
    for i in 0..12 {
        let mut digests = [[0; 32]; 2];
        for j in 0..2 {
            let pass = (i + j) % 2;
            let now = std::time::Instant::now();
            digests[pass] = if pass == 0 {
                reference_sensor_digest(&src, width)
            } else {
                let mut sha = Sha256::new();
                hash_sensor_rows(&mut sha, &src, width, None).unwrap();
                sha.finalize().into()
            };
            if i > 1 {
                if pass == 0 { &mut before } else { &mut after }.push(now.elapsed().as_micros());
            }
        }
        assert_eq!(digests[0], digests[1]);
    }
    before.sort_unstable();
    after.sort_unstable();
    eprintln!(
        "sensor hash 10 rounds: old median={}us new median={}us",
        (before[4] + before[5]) / 2,
        (after[4] + after[5]) / 2
    );
}
fn verified_digest(
    path: &std::path::Path,
    expected: &str,
    control: Option<&AiControl<'_>>,
) -> Result<[u8; 32]> {
    use std::io::Read;
    let mut file = File::open(path)?;
    let mut sha = Sha256::new();
    let mut bytes = vec![0u8; 256 * 1024];
    loop {
        check_cancel(control)?;
        let count = file.read(&mut bytes)?;
        if count == 0 {
            break;
        }
        sha.update(&bytes[..count]);
    }
    let digest = sha.finalize();
    if format!("{digest:x}") != expected {
        return Err("AI model or auxiliary code checksum mismatch".into());
    }
    Ok(digest.into())
}

#[test]
fn verified_digest_rejects_same_length_replacement() {
    let path = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(path.path(), b"first").unwrap();
    let expected = format!("{:x}", Sha256::digest(b"first"));
    assert!(verified_digest(path.path(), &expected, None).is_ok());
    std::fs::write(path.path(), b"other").unwrap();
    assert!(verified_digest(path.path(), &expected, None).is_err());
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
pub fn runtime_config_path() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("NEFKON_AI_CONFIG").filter(|v| !v.is_empty()) {
        return Some(PathBuf::from(p));
    }
    if cfg!(target_os = "windows") {
        std::env::var_os("LOCALAPPDATA").map(|p| PathBuf::from(p).join("NefKonAI/runtime.toml"))
    } else if cfg!(target_os = "macos") {
        std::env::var_os("HOME").map(|p| {
            let root = PathBuf::from(p).join("Library/Application Support/NefKonAI");
            let normal = root.join("runtime.toml");
            let local = root.join("r38-test/runtime.toml");
            if matches!(normal.try_exists(), Ok(false)) && local.is_file() {
                local
            } else {
                normal
            }
        })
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
    } else if let Some(s) = requested.map(str::trim).filter(|s| !s.is_empty()) {
        s
    } else if legacy_cpu {
        "cpu"
    } else {
        config
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(default)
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
    assert_eq!(
        configured_provider(false, Some("cuda"), Some(""), false).unwrap(),
        "CUDAExecutionProvider"
    );
}
fn runtime_path(env: &str, config: Option<PathBuf>) -> Option<PathBuf> {
    std::env::var_os(env)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or(config.filter(|p| !p.as_os_str().is_empty()))
}
