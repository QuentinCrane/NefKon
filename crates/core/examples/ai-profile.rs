use nefkon_core::{
    catalog::Edits,
    engine::{Mode, Quality, Registry},
};
use sha2::Digest;
use std::{path::Path, time::Instant};
fn main() -> nefkon_core::Result<()> {
    let a: Vec<_> = std::env::args().skip(1).collect();
    if a.len() != 2 {
        return Err("usage: ai-profile RAW MODEL_ID".into());
    };
    let path = Path::new(&a[0]);
    let id: u8 = a[1].parse()?;
    let original = sha2::Sha256::digest(std::fs::read(path)?);
    let reg = Registry::default();
    let mut edit = Edits {
        ai_denoise: 100,
        ai_model: id,
        ..Default::default()
    };
    let t = Instant::now();
    let select = reg.select(Mode::Independent, path, &edit)?;
    let first = select
        .prepare_for_view(path, Quality::Full)?
        .render(&edit)?;
    println!(
        "FULL_COLD {:.3} {}x{} {}",
        t.elapsed().as_secs_f64(),
        first.width(),
        first.height(),
        select.source.label()
    );
    let t = Instant::now();
    let second = select.prepare(path, Quality::Full)?.render(&edit)?;
    assert_eq!(first.as_raw(), second.as_raw());
    println!("FULL_WARM {:.3}", t.elapsed().as_secs_f64());
    drop(second);
    edit.ai_detail = 15;
    let t = Instant::now();
    let select = reg.select(Mode::Independent, path, &edit)?;
    let preview = select
        .prepare_for_view(path, Quality::Preview(2048))?
        .render(&edit)?;
    println!(
        "PREVIEW_WARM_DETAIL {:.3} {}x{}",
        t.elapsed().as_secs_f64(),
        preview.width(),
        preview.height()
    );
    let t = Instant::now();
    let full = select.prepare(path, Quality::Full)?.render(&edit)?;
    println!("FULL_WARM_DETAIL {:.3}", t.elapsed().as_secs_f64());
    assert_ne!(first.as_raw(), full.as_raw());
    assert_eq!(sha2::Sha256::digest(std::fs::read(path)?), original);
    println!("PASS identical same model output, detail changes pixels, source untouched");
    Ok(())
}
