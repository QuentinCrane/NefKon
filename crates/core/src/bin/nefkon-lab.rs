#[cfg(any(windows, target_os = "macos"))]
use nefkon_core::Rgb16;
use nefkon_core::{
    Result,
    catalog::Edits,
    decode,
    engine::{Mode, Quality, Registry},
    nikon, output, render,
    verify::{self, Reference},
};
use std::{
    env,
    ffi::OsString,
    fs,
    path::{Path, PathBuf},
    time::Instant,
};

/// Isolate a single tool. Use two NX exports of the same image with exactly
/// the same remaining settings. This tests neither camera development nor
/// our TIFF encoder; the input is already display-referred RGB16.
fn verify_curves(straight: &Path, record: &Path, curved: &Path) -> Result<()> {
    let packet = nikon::Snapshot::open(record)?;
    let edit = packet.curves()?.apply(Edits::default())?;
    if !edit.smooth_curves {
        return Err("expected at least one curve node".into());
    }
    let input = Reference::open(straight)?;
    let output =
        render::adjust_rgb(image::DynamicImage::ImageRgb16(input.pixels), &edit)?.into_rgb16();
    let target = Reference::open(curved)?;
    if input.orientation != target.orientation
        || input.icc.as_ref().is_none_or(Vec::is_empty)
        || input.icc != target.icc
    {
        return Err("curve references require the same orientation and embedded ICC".into());
    }
    let diff = verify::compare(&target.pixels, &output)?;
    println!(
        "curves only: {}x{} RGB16, nodes {:?}, {diff:?}",
        output.width(),
        output.height(),
        edit.free_curves.map(|c| c.count)
    );
    if diff.changed_pixels != 0 {
        return Err("curve output differs".into());
    }
    Ok(())
}

/// Render only from the selected RAW and its independent fit. Open the
/// external reference after encoding, so it cannot affect image formation.
fn measure_reference(
    photo: &Path,
    reference: &Path,
    profile: &Path,
    control: &str,
    ev: &str,
    convert: bool,
) -> Result<()> {
    let style = match control {
        "PT" => 0, // As-shot portrait, estimated from the RAW preview
        "VI" => 2, // NefKon's independent vivid-style adjustment
        _ => return Err("expected PT or VI".into()),
    };
    let ev = match ev {
        "0" => 0.,
        "1" => 1.,
        _ => return Err("expected EV 0 or 1".into()),
    };
    let (snapshot, recipe) = nefkon_core::recipe::load(photo)?;
    let fit = recipe
        .and_then(|e| e.camera_fit)
        .ok_or("missing camera estimate")?;
    if !fit.tone {
        return Err("no reliable tone estimate".into());
    }
    let edits = Edits {
        camera_fit: Some(fit),
        ev,
        style,
        ..Default::default()
    };
    let temp = tempfile::tempdir()?;
    let out = temp.path().join("render.tif");
    let start = Instant::now();
    let raw = Registry::default()
        .select(Mode::Independent, photo, &edits)?
        .prepare(photo, Quality::Full)?;
    let mut pixels = raw.render(&edits)?;
    drop(raw);
    let ms = start.elapsed().as_millis();
    snapshot.verify(photo)?;
    let icc = if convert {
        let target = nefkon_core::color::Target::open(profile)?;
        target.convert(&mut pixels)?;
        target.icc().to_owned()
    } else {
        fs::read(profile)?
    };
    output::export(&out, pixels, Some(icc))?;
    let actual = Reference::open(&out)?;
    let expected = Reference::open(reference)?;
    let diff = verify::compare(&expected.pixels, &actual.pixels)?;
    let stats = verify::statistics(&expected.pixels, &actual.pixels)?;
    let mean = stats.channels.iter().map(|s| s.mae).sum::<f64>() / 3.;
    let icc = expected.icc.as_ref().is_some_and(|v| !v.is_empty()) && expected.icc == actual.icc;
    println!(
        "Width,Height,MeanAbsoluteError,P95,P99,ChangedPixels,MaxDelta,ICC,Orientation,Compression,RenderMs"
    );
    println!(
        "{},{},{mean:.6},{},{},{},{},{icc},{},{},{ms}",
        actual.pixels.width(),
        actual.pixels.height(),
        stats.pixel_max_p95,
        stats.pixel_max_p99,
        diff.changed_pixels,
        diff.max_delta,
        expected.orientation == actual.orientation,
        expected.compression == actual.compression,
    );
    Ok(())
}

#[derive(Default)]
struct QaOutputPaths {
    heatmap: Option<PathBuf>,
    json: Option<PathBuf>,
    csv: Option<PathBuf>,
}

fn write_qa_outputs(
    report: &verify::QaReport,
    expected_aligned: &nefkon_core::Rgb16,
    actual_aligned: &nefkon_core::Rgb16,
    outputs: &QaOutputPaths,
) -> Result<()> {
    if let Some(path) = &outputs.heatmap {
        verify::write_de00_heatmap(expected_aligned, actual_aligned, path)?;
        println!("wrote_heatmap={}", path.display());
    }
    if let Some(path) = &outputs.json {
        report.write_json(path)?;
        println!("wrote_json={}", path.display());
    }
    if let Some(path) = &outputs.csv {
        report.write_csv(path)?;
        println!("wrote_csv={}", path.display());
    }
    Ok(())
}

fn run_qa_report(args: &[OsString]) -> Result<()> {
    let mut positional: Vec<PathBuf> = Vec::new();
    let mut outputs = QaOutputPaths::default();
    let mut i = 0;
    while i < args.len() {
        match args[i].to_str() {
            Some("--heatmap") => {
                i += 1;
                let value = args.get(i).ok_or("missing path after --heatmap")?;
                outputs.heatmap = Some(PathBuf::from(value));
            }
            Some("--json") => {
                i += 1;
                let value = args.get(i).ok_or("missing path after --json")?;
                outputs.json = Some(PathBuf::from(value));
            }
            Some("--csv") => {
                i += 1;
                let value = args.get(i).ok_or("missing path after --csv")?;
                outputs.csv = Some(PathBuf::from(value));
            }
            Some(flag) if flag.starts_with('-') => {
                return Err(format!("unknown option for qa-report: {flag}").into());
            }
            _ => positional.push(PathBuf::from(&args[i])),
        }
        i += 1;
    }
    if positional.len() != 2 {
        return Err(
            "usage: nefkon-lab qa-report EXPECTED.tif ACTUAL.tif [--heatmap OUT.png] [--json OUT.json] [--csv OUT.csv]"
                .into(),
        );
    }
    let expected_path = &positional[0];
    let actual_path = &positional[1];
    let expected = Reference::open(expected_path)?;
    let actual = Reference::open(actual_path)?;
    let (alignment, exp_aligned, act_aligned) = verify::align_references(&expected, &actual)?;
    let report = verify::evaluate_aligned(
        alignment,
        &exp_aligned,
        &act_aligned,
        expected_path.display().to_string(),
        actual_path.display().to_string(),
    )?;
    print!("{}", report.format_summary());
    if report.alignment.orientation_normalized {
        println!(
            "note: orientation differed (expected={:?}, actual={:?}); aligned upright before computing pixel metrics",
            report.alignment.expected_orientation, report.alignment.actual_orientation
        );
    }
    if !report.alignment.icc_match {
        println!(
            "note: ICC mismatch or missing ICC (expected={} bytes, actual={} bytes)",
            report.alignment.expected_icc_bytes, report.alignment.actual_icc_bytes
        );
    }
    write_qa_outputs(&report, &exp_aligned, &act_aligned, &outputs)
}

fn run_qa_raw_vs_ref(engines: &Registry, args: &[OsString]) -> Result<()> {
    let mut positional: Vec<PathBuf> = Vec::new();
    let mut outputs = QaOutputPaths::default();
    let mut ev: f32 = 0.0;
    let mut camera_fit = false;
    let mut i = 0;
    while i < args.len() {
        match args[i].to_str() {
            Some("--ev") => {
                i += 1;
                let value = args
                    .get(i)
                    .and_then(|v| v.to_str())
                    .ok_or("missing EV value after --ev")?;
                ev = value.parse::<f32>().map_err(|_| "invalid --ev value")?;
            }
            Some("--camera-fit") => {
                camera_fit = true;
            }
            Some("--heatmap") => {
                i += 1;
                let value = args.get(i).ok_or("missing path after --heatmap")?;
                outputs.heatmap = Some(PathBuf::from(value));
            }
            Some("--json") => {
                i += 1;
                let value = args.get(i).ok_or("missing path after --json")?;
                outputs.json = Some(PathBuf::from(value));
            }
            Some("--csv") => {
                i += 1;
                let value = args.get(i).ok_or("missing path after --csv")?;
                outputs.csv = Some(PathBuf::from(value));
            }
            Some(flag) if flag.starts_with('-') => {
                return Err(format!("unknown option for qa-raw-vs-ref: {flag}").into());
            }
            _ => positional.push(PathBuf::from(&args[i])),
        }
        i += 1;
    }
    if positional.len() != 2 {
        return Err(
            "usage: nefkon-lab qa-raw-vs-ref PHOTO.NEF REF.tif [--ev EV] [--camera-fit] [--heatmap OUT.png] [--json OUT.json] [--csv OUT.csv]"
                .into(),
        );
    }
    let photo_path = &positional[0];
    let ref_path = &positional[1];
    let fit = if camera_fit {
        Some(nefkon_core::calibration::estimate(photo_path)?.fit)
    } else {
        None
    };
    let edits = Edits {
        ev,
        camera_fit: fit,
        ..Default::default()
    };
    edits.validate()?;

    // Render exclusively from the RAW with NefKon's independent engine before opening
    // the external reference, so the reference cannot influence image formation.
    let start = Instant::now();
    let selected = engines.select(Mode::Independent, photo_path, &edits)?;
    let prepared = selected.prepare(photo_path, Quality::Full)?;
    let source_desc = prepared.description().to_owned();
    let rendered = prepared.render(&edits)?;
    drop(prepared);
    let render_ms = start.elapsed().as_millis();

    let expected = Reference::open(ref_path)?;
    let actual = Reference::from_rgb16(rendered, None);
    let (alignment, exp_aligned, act_aligned) = verify::align_references(&expected, &actual)?;
    let actual_label = format!("nefkon:rust({})", photo_path.display());
    let report = verify::evaluate_aligned(
        alignment,
        &exp_aligned,
        &act_aligned,
        ref_path.display().to_string(),
        actual_label,
    )?;

    println!(
        "raw_render: photo={} engine={} ev={ev:+.3} camera_fit={camera_fit} render_ms={render_ms} source={source_desc}",
        photo_path.display(),
        selected.source.provider,
    );
    print!("{}", report.format_summary());
    if report.alignment.orientation_normalized {
        println!(
            "note: reference orientation ({:?}) differed from NefKon upright render ({:?}); normalized reference to upright before computing pixel metrics",
            report.alignment.expected_orientation, report.alignment.actual_orientation
        );
    }
    if let Some(sha) = &report.alignment.expected_icc_sha256 {
        println!(
            "note: reference carries embedded ICC ({} bytes, sha256={sha}); NefKon independent render is in-memory sRGB RGB16 (verify reference was exported in sRGB)",
            report.alignment.expected_icc_bytes
        );
    } else {
        println!("note: reference TIFF has no embedded ICC profile (icc_match=false)");
    }
    write_qa_outputs(&report, &exp_aligned, &act_aligned, &outputs)
}

fn main() -> Result<()> {
    let args: Vec<_> = env::args_os().skip(1).collect();
    let engines = Registry::configured();
    match (args.first().and_then(|a| a.to_str()), args.len()) {
        (Some("verify-curves"), 4) => verify_curves(
            Path::new(&args[1]), Path::new(&args[2]), Path::new(&args[3]),
        )?,
        (Some(command @ ("measure-reference" | "measure-reference-icc")), 6) => measure_reference(
            Path::new(&args[1]), Path::new(&args[2]), Path::new(&args[3]),
            args[4].to_str().ok_or("invalid control")?, args[5].to_str().ok_or("invalid EV")?,
            command == "measure-reference-icc",
        )?,
        (Some("builtin-icc"), 3) => {
            use nefkon_core::color::BuiltinRgb;
            use std::io::Write;
            let space = match args[1].to_str() {
                Some("p3") => BuiltinRgb::DisplayP3,
                Some("adobe-rgb") => BuiltinRgb::AdobeRgb,
                _ => return Err("choose p3 or adobe-rgb".into()),
            };
            let target = space.target()?;
            std::fs::OpenOptions::new().write(true).create_new(true)
                .open(Path::new(&args[2]))?.write_all(target.icc())?;
            println!("Built-in ICC SHA-256 {}", target.fingerprint());
        }
        (Some("verify-icc"), 4) => {
            let mut source = Reference::open(Path::new(&args[1]))?;
            let target = nefkon_core::color::Target::open(Path::new(&args[2]))?;
            let result = Reference::open(Path::new(&args[3]))?;
            if result.icc.as_deref() != Some(target.icc()) || source.orientation != result.orientation {
                return Err("output ICC or orientation differs".into());
            }
            let before = verify::compare(&source.pixels, &result.pixels)?;
            target.convert(&mut source.pixels)?;
            let after = verify::compare(&source.pixels, &result.pixels)?;
            println!("ICC bytes match. Before conversion {before:?}, after conversion {after:?}");
            if after.changed_pixels != 0 { return Err("transformed pixels differ".into()); }
        }
        (Some("engines"),1)=>println!("rust=available alternate={:?}",engines.alternate_id()),
        #[cfg(any(windows, target_os = "macos"))]
        (Some("provider-enroll"),3)=>{
            use nefkon_core::local_provider as lp;
            let p=lp::enroll(Path::new(&args[1]))?;
            let dest=Path::new(&args[2]);
            if dest.exists(){return Err("provider-enroll requires a new manifest path".into());}
            lp::save_at(dest,Some(&p))?;
            println!("Validated {} {}, runtime {}, {} files",p.info.adapter_name,p.info.adapter_version,p.info.runtime_version,p.dependencies.len());
        }
        #[cfg(any(windows, target_os = "macos"))]
        (Some("provider-register"),3)=>{
            use nefkon_core::local_provider as lp;
            let p=lp::enroll(Path::new(&args[1]))?;
            let preference=Path::new(&args[2]);
            lp::save(preference,Some(&p))?;
            nefkon_core::preferences::update_engine(preference,true,false)?;
            println!("Validated and registered {} {}, runtime {}",p.info.adapter_name,p.info.adapter_version,p.info.runtime_version);
        }
        #[cfg(any(windows, target_os = "macos"))]
        (Some("provider-import"),3)=>{
            let pref=Path::new(&args[2]);
            let p=nefkon_core::local_provider::register_selected(Path::new(&args[1]),pref)?;
            nefkon_core::preferences::update_engine(pref,true,false)?;
            println!("Ready {} SDK {}",p.info.adapter_name,p.info.runtime_version);
        }
        #[cfg(any(windows, target_os = "macos"))]
        (Some("provider-check"),2)=>{
            use nefkon_core::local_provider as lp;
            match lp::load(None,Some(Path::new(&args[1]))){
                lp::State::Ready(p)=>println!("Ready {} {}, runtime {}, {} files",p.info.adapter_name,p.info.adapter_version,p.info.runtime_version,p.dependencies.len()),
                lp::State::Invalid(e)=>return Err(e.into()),
                _=>return Err("provider is not enabled".into()),
            }
        }
        #[cfg(any(windows, target_os = "macos"))]
        (Some("provider-capability-test"),4)=>{
            use nefkon_core::{local_provider as lp,native_capabilities::Selection};
            let lp::State::Ready(p)=lp::load(None,Some(Path::new(&args[1])))else{return Err("provider is not valid".into());};
            let engines=Registry::with_local_provider(p)?;
            let raw=Path::new(&args[2]);
            let output=Path::new(&args[3]);
            let base=Edits::default();
            let started=std::time::Instant::now();
            let caps=engines.native_capabilities(raw,Selection::from_edits(&base),&||false)?;
            println!("capability-ms={:.3}",started.elapsed().as_secs_f64()*1000.);
            std::fs::write(output,toml::to_string_pretty(&caps)?)?;
            let sel=engines.select(Mode::AlternateRequired,raw,&base)?;
            let prep=sel.prepare(raw,Quality::Preview(1024))?;
            let reference=prep.render(&base)?;
            if let Some([v,_,_,_])=caps.pc_contrast{
                let selected=Edits{native_pc_contrast:Some(v),..base};
                assert_eq!(reference,prep.render(&selected)?);
                println!("contrast-current={v} activation=pixel-identical");
            }
            if let Some([v,_,_,_])=caps.pc_saturation{
                let selected=Edits{native_pc_saturation:Some(v),..base};
                assert_eq!(reference,prep.render(&selected)?);
                println!("saturation-current={v} activation=pixel-identical");
            }
            if let Some([v,_,_,_])=caps.pc_sharpness{
                let selected=Edits{native_pc_sharpness:Some(v),..base};
                assert_eq!(reference,prep.render(&selected)?);
                println!("sharpness-current={v} activation=pixel-identical");
            }
            println!("NATIVE_CAPABILITY_TEST_PASS");
        }
        #[cfg(any(windows, target_os = "macos"))]
        (Some("provider-hybrid-test"),5)=>{
            use nefkon_core::local_provider as lp;
            use std::time::{Instant,Duration};
            let lp::State::Ready(p)=lp::load(None,Some(Path::new(&args[1])))else{return Err("provider is not valid".into());};
            let engines=Registry::with_local_provider(p)?;
            let raw=Path::new(&args[2]);
            let target=nefkon_core::color::Target::open(Path::new(&args[3]))?;
            let output=Path::new(&args[4]);
            let base=Edits{ev:0.5,native_picture:1,..Default::default()};
            let mixed=Edits{contrast:0.12, saturation:0.15, turns:1, crop:[0.1,0.1,0.05,0.05],..base};
            let post=Edits{contrast:mixed.contrast,saturation:mixed.saturation,turns:mixed.turns,crop:mixed.crop,..Default::default()};
            assert!(engines.select(Mode::AlternateRequired,raw,&mixed).is_err());
            let sel=engines.select(Mode::Auto,raw,&base)?;
            let prepared=sel.prepare(raw,Quality::Preview(2048))?;
            let started=Instant::now();
            let native=prepared.render(&base)?;
            println!("cold-native-preview-ms={:.3}",started.elapsed().as_secs_f64()*1000.);
            let started=Instant::now();
            let hybrid=prepared.render(&mixed)?;
            println!("warm-hybrid-preview-ms={:.3}",started.elapsed().as_secs_f64()*1000.);
            assert_eq!(prepared.actual_source().unwrap().provider,"local RGB16 + Rust raster");
            let expected=nefkon_core::render::adjust_rgb(image::DynamicImage::ImageRgb16(native.clone()),&post)?.into_rgb16();
            assert_eq!(hybrid,expected);
            let started=Instant::now();
            let warm=prepared.render(&base)?;
            println!("warm-native-preview-ms={:.3}",started.elapsed().as_secs_f64()*1000.);
            assert_eq!(warm,native);
            let different=Edits{ev:1.2,..base};
            let now=Instant::now();
            assert!(prepared.render_controlled(&different,&||now.elapsed()>Duration::from_millis(150)).is_err());
            println!("cancelled-preview-ms={:.3}",now.elapsed().as_secs_f64()*1000.);
            assert!(prepared.actual_source().is_none());
            let started=Instant::now();
            let actual=prepared.render(&different)?;
            println!("changed-native-preview-ms={:.3}",started.elapsed().as_secs_f64()*1000.);
            assert_ne!(actual,native);
            let full=sel.prepare(raw,Quality::Full)?;
            let native_full=full.render(&base)?;
            let mut expected=nefkon_core::render::adjust_rgb(image::DynamicImage::ImageRgb16(native_full),&post)?.into_rgb16();
            target.convert(&mut expected)?;
            let hybrid_full=full.render_target(&mixed,&target)?.ok_or("missing hybrid target")?;
            assert_eq!(hybrid_full,expected);
            println!("full-hybrid-pixel-exact={}x{}",hybrid_full.width(),hybrid_full.height());
            nefkon_core::output::export(output,hybrid_full,Some(target.icc().to_vec()))?;
            assert_eq!(engines.select(Mode::Auto,raw,&Edits{raw_denoise:20,..base})?.source.provider,"rust");
            println!("HYBRID_TEST_PASS");
        }
        #[cfg(any(windows, target_os = "macos"))]
        (Some("provider-cache-test"),4)=>{
            use nefkon_core::local_provider as lp;
            let lp::State::Ready(p)=lp::load(None,Some(Path::new(&args[1])))else{return Err("provider not valid".into());};
            let engines=Registry::with_local_provider(p)?;
            let (a,b)=(Path::new(&args[2]),Path::new(&args[3]));
            let base=Edits::default();let q=Quality::Preview(1600);
            let run=|raw:&Path,edit:&Edits,desc:&str|->Result<Rgb16>{
                let t=Instant::now();
                let prepared=engines.select(Mode::Auto,raw,edit)?.prepare(raw,q)?;
                let image=prepared.render(edit)?;
                assert!(prepared.actual_source().is_none_or(|s|s.provider!="rust"));
                println!("{desc}={:.3}",t.elapsed().as_secs_f64()*1000.);
                Ok(image)
            };
            let one=run(a,&base,"cold-a-ms")?;
            let two=run(b,&base,"cold-b-ms")?;
            assert_ne!(one,two);
            assert_eq!(run(a,&base,"return-a-ms")?,one);
            let post=Edits{contrast:0.2,..base};
            let expected=render::adjust_rgb(image::DynamicImage::ImageRgb16(one.clone()),&post)?.into_rgb16();
            assert_eq!(run(a,&post,"return-a-post-ms")?,expected);
            let changed=Edits{ev:0.8,..base};
            assert_ne!(run(a,&changed,"changed-a-ms")?,one);
            assert_eq!(run(a,&base,"undo-a-ms")?,one);
            assert_eq!(run(b,&base,"return-b-ms")?,two);
            // Each Registry has its own LRU; no cross-session caches.
            println!("PROVIDER_SHARED_LRU_PASS");
        }
        #[cfg(windows)]
        (Some("provider-runtime-guard-test"),3)=>{
            use nefkon_core::local_provider as lp;
            use std::fs::{File,FileTimes};
            let lp::State::Ready(original)=lp::load(None,Some(Path::new(&args[1])))else{return Err("provider not valid".into());};
            let raw=Path::new(&args[2]);
            let scratch=tempfile::Builder::new().prefix("nefkon-guard-").tempdir()?;
            let exe=scratch.path().join(original.adapter.file_name().ok_or("missing adapter filename")?);
            fs::copy(&original.adapter,&exe)?;
            let src=original.adapter.parent().ok_or("missing adapter directory")?;
            for dep in &original.dependencies{fs::copy(src.join(&dep.name),scratch.path().join(&dep.name))?;}
            let local=lp::enroll(&exe)?;
            let engines=Registry::with_local_provider(local.clone())?;
            let q=Quality::Preview(1024);
            let e=Edits::default();
            let strict=engines.select(Mode::AlternateRequired,raw,&e)?.prepare(raw,q)?;
            let baseline=strict.render(&e)?;
            let dep=local.dependencies.iter().find(|d| !d.name.to_ascii_lowercase().ends_with(".dll") && d.bytes<=32*1024*1024).ok_or("no suitable private data dependency")?;
            let path=scratch.path().join(&dep.name);
            let initial=fs::read(&path)?;
            assert!(!initial.is_empty());
            let mut modified=initial.clone();modified[0]^=0x01;
            let mtime=fs::metadata(&path)?.modified()?;
            let stamp=nefkon_windows_file_ops::file_stamp(&path)?;
            fs::write(&path,&modified)?;
            File::options().write(true).open(&path)?.set_times(FileTimes::new().set_modified(mtime))?;
            let changed=nefkon_windows_file_ops::file_stamp(&path)?;
            assert_eq!(stamp.bytes,changed.bytes);
            assert_eq!(stamp.identity,changed.identity);
            assert_ne!(stamp.change,changed.change);
            // A previous valid cached preview cannot conceal runtime replacement.
            let error=strict.render(&e).err().ok_or("modified runtime was accepted")?;
            println!("strict-cache-refused={error}");
            assert!(error.to_string().contains("runtime dependency changed"));
            let auto=engines.select(Mode::Auto,raw,&e)?.prepare(raw,q)?;
            auto.render(&e)?;
            assert_eq!(auto.actual_source().unwrap().provider,"rust");
            assert!(engines.native_capabilities(raw,nefkon_core::native_capabilities::Selection::from_edits(&e),&||false).is_err());
            fs::write(&path,&initial)?;
            File::options().write(true).open(&path)?.set_times(FileTimes::new().set_modified(mtime))?;
            lp::verify(&local)?;
            assert_eq!(strict.render(&e)?,baseline);
            lp::verify(&original)?;
            println!("PROVIDER_RUNTIME_GUARD_PASS");
        }
        #[cfg(any(windows, target_os = "macos"))]
        (Some("provider-render"),5)=>{
            use nefkon_core::local_provider as lp;
            let lp::State::Ready(p)=lp::load(None,Some(Path::new(&args[1])))else{return Err("provider is not valid".into());};
            let engines=Registry::with_local_provider(p)?;
            let raw=Path::new(&args[2]);let edit=nefkon_core::catalog::Edits::default();
            let sel=engines.select(Mode::AlternateRequired,raw,&edit)?;
            let prepared=sel.prepare(raw,Quality::Full)?;
            let target=nefkon_core::color::Target::open(Path::new(&args[4]))?;
            let output=prepared.render_target(&edit,&target)?.ok_or("provider did not support target")?;
            nefkon_core::output::export(Path::new(&args[3]),output,Some(target.icc().to_vec()))?;
            println!("Validated provider full RGB16 render");
        }

        (Some("render-with"),5|6)=>{
            let mode=match args[1].to_str(){Some("rust")=>Mode::Independent,Some("camera")=>Mode::CameraMatched,Some("auto")=>Mode::Auto,Some("alternate")=>Mode::AlternateRequired,_=>return Err("choose rust, camera, auto or alternate".into())};
            let path=Path::new(&args[2]);let ev=args[3].to_str().ok_or("invalid EV")?.parse()?;
            let edit=Edits{ev,..Default::default()};let s=engines.select(mode,path,&edit)?;
            let prepared=s.prepare(path,Quality::Full)?;
            let pixels=prepared.render(&edit)?;
            let actual=prepared.actual_source().unwrap_or_else(||s.source.clone());
            println!("engine={} fallback={:?}",actual.provider,actual.fallback);
            output::export(Path::new(&args[4]),pixels,args.get(5).map(fs::read).transpose()?)?;
        }
        (Some("render-with-profile"),6|7)=>{
            let mode=match args[1].to_str(){Some("rust")=>Mode::Independent,Some("camera")=>Mode::CameraMatched,Some("auto")=>Mode::Auto,Some("alternate")=>Mode::AlternateRequired,_=>return Err("choose rust, camera, auto or alternate".into())};
            let path=Path::new(&args[2]);let ev=args[3].to_str().ok_or("invalid EV")?.parse()?;
            let style=args.get(6).map(|s|s.to_str().ok_or("invalid style").and_then(|s|s.parse::<u8>().map_err(|_|"invalid style"))).transpose()?.unwrap_or(0);
            let edit=Edits{ev,style,..Default::default()};let selected=engines.select(mode,path,&edit)?;
            let prepared=selected.prepare(path,Quality::Full)?;
            let target=nefkon_core::color::Target::open(Path::new(&args[5]))?;
            let pixels=if let Some(pixels)=prepared.render_target(&edit,&target)? {pixels} else {
                let mut pixels=prepared.render(&edit)?;
                target.convert(&mut pixels)?;
                pixels
            };
            let actual=prepared.actual_source().unwrap_or_else(||selected.source.clone());
            if actual.fallback.is_some(){println!("{}",actual.label());}
            else{println!("{} {}",actual.label(),prepared.description());}
            drop(prepared);
            output::export(Path::new(&args[4]),pixels,Some(target.icc().to_owned()))?;
        }
        (Some("render-recipe-with"),5)=>{
            let mode=match args[1].to_str(){Some("rust")=>Mode::Independent,Some("camera")=>Mode::CameraMatched,Some("auto")=>Mode::Auto,Some("alternate")=>Mode::AlternateRequired,_=>return Err("choose rust, camera, auto or alternate".into())};
            let path=Path::new(&args[2]);let edit=nefkon_core::recipe::load(path)?.1.ok_or("no independent recipe")?;
            let assets=nefkon_core::mask_assets::MaskAssets::load(path,&edit)?;
            let selected=engines.select(mode,path,&edit)?;
            let prepared=selected.prepare(path,Quality::Full)?;
            let target=nefkon_core::color::Target::open(Path::new(&args[4]))?;
            let pixels=if let Some(pixels)=prepared.render_target_with_assets(&edit,&target,&assets)? {pixels} else {
                let mut pixels=prepared.render_with_assets(&edit,&assets)?;target.convert(&mut pixels)?;pixels
            };
            let actual=prepared.actual_source().unwrap_or_else(||selected.source.clone());
            println!("{}",actual.label());
            output::export(Path::new(&args[3]),pixels,Some(target.icc().to_owned()))?;
        }
        (Some("focus"),2|3)=>{
            let p=Path::new(&args[1]);let m=nefkon_core::photo::read(p)?;
            let e=if args.get(2).is_some_and(|x|x=="recipe"){nefkon_core::recipe::load(p)?.1.unwrap_or_default()}else{Edits::default()};
            println!("orientation={} edit_turns={} straighten={} crop={:?}",m.orientation,e.turns,e.straighten,e.crop);
            println!("recorded={:?}",m.focus);println!("display_geometry={:?}",m.focus.and_then(|f|f.geometry(m.orientation,&e)));
        }
        (Some("video-info"), 2) => println!("{:?}", nefkon_core::video::read(Path::new(&args[1]))?),
        (Some("embedded-xmp"),2)=>{
            match nefkon_core::xmp::delivery::read_embedded(Path::new(&args[1]))?{
                None=>println!("No embedded XMP"),
                Some(packet)=>for (field,value) in nefkon_core::xmp::FIELDS.iter().zip(packet.values){
                    if !value.is_empty(){println!("{}={value:?}",field.id());}
                }
            }
        }
        (Some("metadata"), 2) => println!("{:?}", nefkon_core::photo::read(Path::new(&args[1]))?),
        (Some("recipe"), 2) => println!("{:?}", nefkon_core::recipe::load(Path::new(&args[1]))?.1),
        (Some("render-recipe"), 3..=5) => {
            let p=Path::new(&args[1]);
            let e=nefkon_core::recipe::load(p)?.1.ok_or("no independent recipe")?;
            let assets=nefkon_core::mask_assets::MaskAssets::load(p,&e)?;
            let pixels=if decode::is_raw(p) {
                  engines.select(Mode::Independent,p,&e)?.prepare(p,Quality::Full)?.render_with_assets(&e,&assets)?
              } else {
                  render::adjust_rgb_with_assets(decode::preview(p)?,&e,&assets)?.into_rgb16()
              };
            let edge=args.get(4).map(|v|v.to_str().ok_or("invalid size")?.parse::<u32>().map_err(|_|"invalid size")).transpose()?;
            let pixels=render::limit_edge(pixels,edge)?;
            println!("{}x{} {e:?}", pixels.width(), pixels.height());
            output::export(Path::new(&args[2]),pixels,args.get(3).map(fs::read).transpose()?)?;
        }
        (Some("exchange-curves"), 3) => {
            let photo = Path::new(&args[1]);
            let record = nikon::sidecar_for(photo).ok_or("missing record path")?;
            let snapshot = nikon::Snapshot::open(&record)?;
            let (recipe, local) = nefkon_core::recipe::load(photo)?;
            let edit = local.ok_or("no saved local recipe")?;
            recipe.verify(photo)?;
            let copy = snapshot.copy_with_curves(photo, &edit, Path::new(&args[2]))?;
            println!("exchange={} curves={:?}", copy.display(), nikon::CurveSet::from_edits(&edit)?);
        }
        (Some("exchange-marks"), 5) => {
            let photo=Path::new(&args[1]);
            let record=nikon::sidecar_for(photo).ok_or("missing record path")?;
            let snapshot=nikon::Snapshot::open(&record)?;
            let rating=args[2].to_str().ok_or("invalid rating")?.parse()?;
            let label=args[3].to_str().ok_or("invalid label")?.parse()?;
            let copy=snapshot.copy_with_marks(photo,nikon::Marks{rating,label},Path::new(&args[4]))?;
            println!("exchange={} rating={rating} label={label}",copy.display());
        }
        (Some("exchange-copy"), 4) => {
            let photo=Path::new(&args[1]);
            let record=nikon::sidecar_for(photo).ok_or("missing record path")?;
            let snapshot=nikon::Snapshot::open(&record)?;
            let ev=args[2].to_str().ok_or("invalid EV")?.parse()?;
            let copy=snapshot.copy_with_exposure(photo,ev,Path::new(&args[3]))?;
            println!("exchange={} ev={ev}",copy.display());
        }
        (Some("sidecar"), 2) => println!("{:?}", nikon::read(Path::new(&args[1]))?),
        (Some("inspect-curves"), 2) => {
            let snap = nikon::Snapshot::open(Path::new(&args[1]))?;
            let info = snap.inspect_curves()?;
            println!(
                "app_version={} state={:?} writable={} counts={:?}",
                info.app_version,
                info.state,
                info.writable(),
                info.curves.channels().map(|c| c.count)
            );
        }
        (Some("diff-sidecars"), 3) => {
            for line in nikon::diff_sidecars(Path::new(&args[1]), Path::new(&args[2]))? {
                println!("{line}");
            }
        }
        (Some("bench"),2|3) => {
            let path=Path::new(&args[1]);
            let n=args.get(2).and_then(|a|a.to_str()).map(str::parse::<usize>).transpose()?.unwrap_or(30);
            if !(3..=100).contains(&n){return Err("benchmark iterations 3..100".into());}
            let choice=engines.select(Mode::Independent,path,&Edits::default())?;
            let mut cold=Vec::with_capacity(n);let mut preview=Vec::with_capacity(n);let mut full=Vec::with_capacity(n);
            for _ in 0..n{let t=Instant::now();let p=choice.prepare(path,Quality::Preview(2048))?;cold.push(t.elapsed().as_secs_f64()*1000.);std::hint::black_box(p);}
            let p=choice.prepare(path,Quality::Preview(2048))?;
            for i in 0..n{let edit=Edits{ev:(i%7) as f32*0.15,..Default::default()};let t=Instant::now();let img=p.render(&edit)?;preview.push(t.elapsed().as_secs_f64()*1000.);std::hint::black_box(img);}
            drop(p);
            let p=choice.prepare(path,Quality::Full)?;
            for i in 0..n{let edit=Edits{ev:(i%7) as f32*0.15,..Default::default()};let t=Instant::now();let img=p.render(&edit)?;full.push(t.elapsed().as_secs_f64()*1000.);std::hint::black_box(img);}
            println!("independent CPU engine; n={n}; disk caches not purged; full frames rendered in memory, not encoder");
            for (label,mut samples) in [("prepare_preview_each_time",cold),("cached_preview_render",preview),("cached_full_rgb16_render",full)]{
                samples.sort_by(f64::total_cmp);let q=|percent:f64|samples[((n as f64*percent).ceil() as usize).saturating_sub(1).min(n-1)];
                println!("{label}: p50_ms={:.3} p95_ms={:.3} min_ms={:.3} max_ms={:.3}",q(0.5),q(0.95),samples[0],samples[n-1]);
            }
        }
        (Some("probe"), 2) => {
            let path = Path::new(&args[1]);
            let (bits, compression) = decode::sensor_tags(path)?;
            println!("raw_bits={bits} tiff_compression={compression}");
            let start = Instant::now();
            let raw = decode::sensor(path)?;
            println!(
                "{} decode_ms={}",
                decode::describe(&raw),
                start.elapsed().as_millis()
            );
            let preview = decode::preview(path)?;
            println!("embedded={}x{}", preview.width(), preview.height());
        }
        (Some("profile"), 2) => {
            let path = Path::new(&args[1]);
            // Warm up global rawler camera loader once.
            let _ = decode::sensor(path)?;
            let t0 = Instant::now();
            let raw = decode::sensor(path)?;
            let t_decode = t0.elapsed();
            let t1 = Instant::now();
            let (preview, dims) = render::develop_owned_profiled(raw.clone(), Some(2048))?;
            let t_prev = t1.elapsed();
            let t2 = Instant::now();
            let (full, _) = render::develop_owned_profiled(raw, None)?;
            let t_full = t2.elapsed();
            println!(
                "profile {} {}x{} -> preview={}x{} decode={:.2}ms develop_preview={:.2}ms develop_full={:.2}ms",
                path.display(),
                dims[0],
                dims[1],
                preview.dimensions().0,
                preview.dimensions().1,
                t_decode.as_secs_f64() * 1000.,
                t_prev.as_secs_f64() * 1000.,
                t_full.as_secs_f64() * 1000.,
            );
            std::hint::black_box((preview, full));
        }
        (Some("estimate-camera"),2 | 3)=>{
            let path=Path::new(&args[1]);
            let m=nefkon_core::calibration::estimate(path)?;
            println!("fit={m:?}");
            if let Some(folder)=args.get(2) {
                let folder=Path::new(folder);
                fs::create_dir(folder)?;
                let photo=folder.join(path.file_name().ok_or("missing photo name")?);
                fs::copy(path,&photo)?;
                let edit=Edits{camera_fit:Some(m.fit),..Default::default()};
                nefkon_core::recipe::save(&photo,&Default::default(),edit)?;
            }
        }
        (Some("render"), 4 | 5) => {
            let ev = args[2].to_str().ok_or("invalid EV")?.parse()?;
            let path=Path::new(&args[1]);
            let edit=Edits{ev,..Default::default()};
            let selected=engines.select(Mode::Independent,path,&edit)?;
            let prepared=selected.prepare(path,Quality::Full)?;
            println!("{} ev={ev} engine={}",prepared.description(),selected.source.provider);
            let pixels=prepared.render(&edit)?;
            println!("output={}x{}", pixels.width(), pixels.height());
            let profile = args.get(4).map(fs::read).transpose()?;
            output::export(Path::new(&args[3]), pixels, profile)?;
        }
        (Some("inspect"), 2) => println!("{}", Reference::open(Path::new(&args[1]))?.summary()),
        (Some("diagnose"),3)=>{
            let a=Reference::open(Path::new(&args[1]))?;let b=Reference::open(Path::new(&args[2]))?;
            println!("expected={}\nactual={}",a.summary(),b.summary());
            println!("Encoded RGB16 diagnostics, not perceptual/colorimetric error: {:#?}", verify::statistics(&a.pixels,&b.pixels)?);
            println!("Strict gate remains independent: use compare.");
        }
        (Some("diagnose-color"), 3) => {
            let a = Reference::open(Path::new(&args[1]))?;
            let b = Reference::open(Path::new(&args[2]))?;
            let stats = verify::statistics(&a.pixels, &b.pixels)?;
            let color = verify::perceptual_statistics(&a.pixels, &b.pixels)?;
            let mae = stats.channels.iter().map(|c| c.mae).sum::<f64>() / 3.0;
            println!("expected={}\nactual={}", a.summary(), b.summary());
            println!(
                "rgb16: mae={mae:.2} p50={} p95={} p99={}",
                stats.pixel_max_p50, stats.pixel_max_p95, stats.pixel_max_p99
            );
            println!(
                "cie: mean_de76={:.3} mean_de00={:.3} p50_de00={:.2} p95_de00={:.2} p99_de00={:.2} max_de00={:.2} mean_dL={:+.3} mean_dC={:+.3}",
                color.mean_de76, color.mean_de00, color.p50_de00, color.p95_de00, color.p99_de00, color.max_de00, color.mean_dl, color.mean_dc
            );
            println!(
                "regions: shadows(n={}, de00={:.3}, dL={:+.3}) midtones(n={}, de00={:.3}, dL={:+.3}) highlights(n={}, de00={:.3}, dL={:+.3}) skin(n={}, de00={:.3}, dL={:+.3})",
                color.shadows.pixels, color.shadows.mean_de00, color.shadows.mean_dl,
                color.midtones.pixels, color.midtones.mean_de00, color.midtones.mean_dl,
                color.highlights.pixels, color.highlights.mean_de00, color.highlights.mean_dl,
                color.skin.pixels, color.skin.mean_de00, color.skin.mean_dl,
            );
        }
        (Some("compare-preview"), 2) => {
            let path = Path::new(&args[1]);
            let preview_rgb8 = decode::preview(path)?.into_rgb8();
            let (pw, ph) = preview_rgb8.dimensions();
            let target = nefkon_core::Rgb16::from_fn(pw, ph, |x, y| {
                image::Rgb(preview_rgb8[(x, y)].0.map(|v| u16::from(v) * 257))
            });
            let prepared = engines
                .select(Mode::Independent, path, &Edits::default())?
                .prepare(path, Quality::Full)?;
            let base = prepared.render(&Edits::default())?;
            if base.dimensions() != (pw, ph) {
                return Err(format!(
                    "embedded preview {}x{} differs from RAW {}x{}",
                    pw, ph, base.width(), base.height()
                )
                .into());
            }
            let base_stats = verify::statistics(&target, &base)?;
            let base_color = verify::perceptual_statistics(&target, &base)?;
            let base_mae = base_stats.channels.iter().map(|c| c.mae).sum::<f64>() / 3.0;
            let fit = nefkon_core::calibration::estimate(path)?;
            let fitted = prepared.render(&Edits {
                camera_fit: Some(fit.fit),
                ..Default::default()
            })?;
            let fit_stats = verify::statistics(&target, &fitted)?;
            let fit_color = verify::perceptual_statistics(&target, &fitted)?;
            let fit_mae = fit_stats.channels.iter().map(|c| c.mae).sum::<f64>() / 3.0;
            println!(
                "photo={} {}x{} base(mae={base_mae:.1} de00={:.3} p95_de00={:.2}) fit(mae={fit_mae:.1} de00={:.3} p95_de00={:.2} shadows={:.2} mid={:.2} hi={:.2} skin={:.2} skin_n={})",
                path.display(),
                pw,
                ph,
                base_color.mean_de00,
                base_color.p95_de00,
                fit_color.mean_de00,
                fit_color.p95_de00,
                fit_color.shadows.mean_de00,
                fit_color.midtones.mean_de00,
                fit_color.highlights.mean_de00,
                fit_color.skin.mean_de00,
                fit_color.skin.pixels,
            );
        }
        (Some("verify-consistency"), 2) => {
            let path = Path::new(&args[1]);
            let choice = engines.select(Mode::Independent, path, &Edits::default())?;
            let full_prep = choice.prepare(path, Quality::Full)?;
            let prev_prep = choice.prepare(path, Quality::Preview(2048))?;
            let mut fit_color = nefkon_core::calibration::estimate(path)?.fit;
            fit_color.geometry = false;
            fit_color.chroma = None;
            let orient = decode::exif_orientation(path)?;
            let mut smooth_curve = Edits {
                smooth_curves: true,
                ..Default::default()
            };
            smooth_curve.free_curves[0].active = true;
            smooth_curve.free_curves[0].insert([0.35, 0.42]);
            smooth_curve.free_curves[0].insert([0.70, 0.78]);
            smooth_curve.free_curves[1].active = true;
            smooth_curve.free_curves[1].insert([0.50, 0.54]);
            let mut linear_curve = smooth_curve;
            linear_curve.smooth_curves = false;
            let cases: [(&str, Edits); 7] = [
                ("smooth-curves", smooth_curve),
                ("linear-curves", linear_curve),
                (
                    "lab-lch",
                    Edits {
                        lch: [0.15, 0.25, -0.08],
                        ..Default::default()
                    },
                ),
                (
                    "camera-fit-color-refinement",
                    Edits {
                        camera_fit: Some(fit_color),
                        ..Default::default()
                    },
                ),
                (
                    "wb-kelvin-3800",
                    Edits {
                        wb_kelvin: 3800,
                        warmth: 0.1,
                        tint: -0.05,
                        ..Default::default()
                    },
                ),
                (
                    "highlights-shadows",
                    Edits {
                        ev: 0.8,
                        highlights: -0.75,
                        shadows: 0.55,
                        dynamic_tone: 0.35,
                        ..Default::default()
                    },
                ),
                (
                    "skin-tone",
                    Edits {
                        skin_tone: 0.45,
                        ..Default::default()
                    },
                ),
            ];
            for (label, edit) in cases {
                let full_img = full_prep.render(&edit)?;
                let prev_img = prev_prep.render(&edit)?;
                let (fw, fh) = full_img.dimensions();
                let (pw, ph) = prev_img.dimensions();
                let step = fw.max(fh).div_ceil(2048).max(1);
                // Map each oriented preview coordinate back to the exact unoriented
                // sensor coordinate sampled by `LinearRgb::preview(2048)`, then forward
                // through EXIF orientation into `full_img`.
                let unorient = |ox: u32, oy: u32, ow: u32, oh: u32| -> (u32, u32) {
                    use image::metadata::Orientation as O;
                    match orient {
                        O::NoTransforms => (ox, oy),
                        O::FlipHorizontal => (ow - 1 - ox, oy),
                        O::Rotate180 => (ow - 1 - ox, oh - 1 - oy),
                        O::FlipVertical => (ox, oh - 1 - oy),
                        O::Rotate90FlipH => (oy, ox),
                        O::Rotate90 => (oy, ow - 1 - ox),
                        O::Rotate270FlipH => (oh - 1 - oy, ow - 1 - ox),
                        O::Rotate270 => (oh - 1 - oy, ox),
                    }
                };
                let reorient = |rx: u32, ry: u32, rw: u32, rh: u32| -> (u32, u32) {
                    use image::metadata::Orientation as O;
                    match orient {
                        O::NoTransforms => (rx, ry),
                        O::FlipHorizontal => (rw - 1 - rx, ry),
                        O::Rotate180 => (rw - 1 - rx, rh - 1 - ry),
                        O::FlipVertical => (rx, rh - 1 - ry),
                        O::Rotate90FlipH => (ry, rx),
                        O::Rotate90 => (rh - 1 - ry, rx),
                        O::Rotate270FlipH => (rh - 1 - ry, rw - 1 - rx),
                        O::Rotate270 => (ry, rw - 1 - rx),
                    }
                };
                let (rw, rh) = match orient {
                    image::metadata::Orientation::Rotate90
                    | image::metadata::Orientation::Rotate270
                    | image::metadata::Orientation::Rotate90FlipH
                    | image::metadata::Orientation::Rotate270FlipH => (fh, fw),
                    _ => (fw, fh),
                };
                let sampled = nefkon_core::Rgb16::from_fn(pw, ph, |ox, oy| {
                    let (prx, pry) = unorient(ox, oy, pw, ph);
                    let (sx, sy) = reorient((prx * step).min(rw - 1), (pry * step).min(rh - 1), rw, rh);
                    full_img[(sx, sy)]
                });
                let diff = verify::compare(&sampled, &prev_img)?;
                let color = verify::perceptual_statistics(&sampled, &prev_img)?;
                println!(
                    "consistency {label}: preview={pw}x{ph} full={fw}x{fh} changed_px={} max_u16={} mean_de00={:.4} p95_de00={:.2}",
                    diff.changed_pixels, diff.max_delta, color.mean_de00, color.p95_de00
                );
            }
        }
        (Some("qa-report"), _) => run_qa_report(&args[1..])?,
        (Some("qa-raw-vs-ref"), _) => run_qa_raw_vs_ref(&engines, &args[1..])?,
        (Some("compare"), 3) => {
            let a = Reference::open(Path::new(&args[1]))?;
            let b = Reference::open(Path::new(&args[2]))?;
            println!("expected={}\nactual={}", a.summary(), b.summary());
            let same_profile = a.icc.as_ref().is_some_and(|v| !v.is_empty()) && a.icc == b.icc;
            let diff = verify::compare(&a.pixels, &b.pixels)?;
            println!("icc_equal_and_present={same_profile} {diff:?}");
            if diff.changed_pixels != 0
                || !same_profile
                || a.orientation != b.orientation
                || a.compression != b.compression
            {
                return Err("pixel, orientation, compression or ICC mismatch / missing ICC".into());
            }
        }
        _ => return Err(concat!(
            "nefkon-lab embedded-xmp JPEG_OR_TIFF | estimate-camera RAW [NEW_DIR] | probe RAW | profile RAW | compare-preview RAW | verify-consistency RAW | diagnose-color REF.tif TEST.tif | inspect-curves FILE.nksc | diff-sidecars BEFORE.nksc AFTER.nksc | exchange-curves PHOTO.NEF NEW_DIR | exchange-marks PHOTO.NEF RATING LABEL NEW_DIR | exchange-copy PHOTO.NEF EV NEW_DIR | sidecar FILE.nksc | render RAW EV OUT.tif|OUT.jpg [sRGB.icm] ",
            "| bench RAW [ITERATIONS] | engines | render-with rust|camera|auto|alternate RAW EV OUT [sRGB.icm] | render-with-profile rust|camera|auto|alternate RAW EV OUT TARGET.icc [STYLE] | render-recipe-with MODE RAW OUT TARGET.icc | focus PHOTO [recipe] | metadata PHOTO | video-info MP4|MOV | recipe PHOTO | render-recipe PHOTO OUT [sRGB.icm [MAX_EDGE]] | inspect REF.tif | compare REF.tif TEST.tif | diagnose REF.tif TEST.tif | qa-report EXPECTED.tif ACTUAL.tif [--heatmap OUT.png] [--json OUT.json] [--csv OUT.csv] | qa-raw-vs-ref PHOTO.NEF REF.tif [--ev EV] [--camera-fit] [--heatmap OUT.png] [--json OUT.json] [--csv OUT.csv] | measure-reference RAW REF.tif sRGB.icm PT|VI 0|1 | measure-reference-icc RAW REF.tif TARGET.icc PT|VI 0|1 | builtin-icc p3|adobe-rgb OUT.icc | verify-icc SRGB.tif TARGET.icc RESULT.tif | verify-curves STRAIGHT.tif CURVES.nksc CURVED.tif"
        )
        .into()),
    }
    Ok(())
}
