use nefkon_core::{
    Result, decode, nikon, output, render,
    verify::{self, Reference},
};
use std::{env, fs, path::Path, time::Instant};

fn main() -> Result<()> {
    let args: Vec<_> = env::args_os().skip(1).collect();
    match (args.first().and_then(|a| a.to_str()), args.len()) {
        (Some("sidecar"), 2) => println!("{:?}", nikon::read(Path::new(&args[1]))?),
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
        (Some("render"), 4 | 5) => {
            let ev = args[2].to_str().ok_or("invalid EV")?.parse()?;
            let raw = decode::sensor(Path::new(&args[1]))?;
            println!(
                "{} ev={ev} method=experimental-linear-srgb",
                decode::describe(&raw)
            );
            let linear = render::develop(&raw)?;
            let pixels = linear.render(ev)?;
            println!("output={}x{}", pixels.width(), pixels.height());
            let profile = args.get(4).map(fs::read).transpose()?;
            output::export(Path::new(&args[3]), pixels, profile)?;
        }
        (Some("inspect"), 2) => println!("{}", Reference::open(Path::new(&args[1]))?.summary()),
        (Some("compare"), 3) => {
            let a = Reference::open(Path::new(&args[1]))?;
            let b = Reference::open(Path::new(&args[2]))?;
            println!("expected={}\nactual={}", a.summary(), b.summary());
            let same_profile = a.icc.as_ref().is_some_and(|v| !v.is_empty()) && a.icc == b.icc;
            let diff = verify::compare(&a.pixels, &b.pixels)?;
            println!("icc_equal_and_present={same_profile} {diff:?}");
            if diff.changed_pixels != 0 || !same_profile || a.orientation != b.orientation {
                return Err("pixel, orientation or ICC mismatch / missing ICC".into());
            }
        }
        _ => return Err(concat!(
            "nefkon-lab probe RAW | sidecar FILE.nksc | render RAW EV OUT.tif|OUT.jpg [sRGB.icm] ",
            "| inspect REF.tif | compare REF.tif TEST.tif"
        )
        .into()),
    }
    Ok(())
}
