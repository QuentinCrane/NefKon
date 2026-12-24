use nefkon_core::{
    Result,
    catalog::Edits,
    decode,
    engine::{Mode, Quality, Registry},
    nikon, output, render,
    verify::{self, Reference},
};
use std::{env, fs, path::Path, time::Instant};

fn main() -> Result<()> {
    let args: Vec<_> = env::args_os().skip(1).collect();
    let engines = Registry::default();
    match (args.first().and_then(|a| a.to_str()), args.len()) {
        (Some("engines"),1)=>println!("rust=available alternate={:?}",engines.alternate_id()),
        (Some("render-with"),5|6)=>{
            let mode=match args[1].to_str(){Some("rust")=>Mode::Independent,Some("auto")=>Mode::Auto,Some("alternate")=>Mode::AlternateRequired,_=>return Err("choose rust, auto or alternate".into())};
            let path=Path::new(&args[2]);let ev=args[3].to_str().ok_or("invalid EV")?.parse()?;
            let edit=Edits{ev,..Default::default()};let s=engines.select(mode,path,&edit)?;
            println!("engine={} fallback={:?}",s.source.provider,s.source.fallback);
            output::export(Path::new(&args[4]),s.prepare(path,Quality::Full)?.render(&edit)?,args.get(5).map(fs::read).transpose()?)?;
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
            let pixels=if decode::is_raw(p) {
                  engines.select(Mode::Independent,p,&e)?.prepare(p,Quality::Full)?.render(&e)?
              } else {
                  render::adjust_rgb(decode::preview(p)?,&e)?.into_rgb16()
              };
            let edge=args.get(4).map(|v|v.to_str().ok_or("invalid size")?.parse::<u32>().map_err(|_|"invalid size")).transpose()?;
            let pixels=render::limit_edge(pixels,edge)?;
            println!("{}x{} {e:?}", pixels.width(), pixels.height());
            output::export(Path::new(&args[2]),pixels,args.get(3).map(fs::read).transpose()?)?;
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
            "nefkon-lab embedded-xmp JPEG_OR_TIFF | estimate-camera RAW [NEW_DIR] | probe RAW | exchange-marks PHOTO.NEF RATING LABEL NEW_DIR | exchange-copy PHOTO.NEF EV NEW_DIR | sidecar FILE.nksc | render RAW EV OUT.tif|OUT.jpg [sRGB.icm] ",
            "| bench RAW [ITERATIONS] | engines | render-with rust|auto|alternate RAW EV OUT [sRGB.icm] | focus PHOTO [recipe] | metadata PHOTO | video-info MP4|MOV | recipe PHOTO | render-recipe PHOTO OUT [sRGB.icm [MAX_EDGE]] | inspect REF.tif | compare REF.tif TEST.tif | diagnose REF.tif TEST.tif"
        )
        .into()),
    }
    Ok(())
}
