use nefkon_core::{
    catalog::Edits,
    engine::{Mode, Quality, Registry},
};
use sha2::{Digest, Sha256};
use std::{path::Path, time::Instant};
fn main() -> nefkon_core::Result<()> {
    let args = std::env::args().collect::<Vec<_>>();
    let path = Path::new(&args[1]);
    let model: u8 = args[2].parse()?;
    let edge: u32 = args[3].parse()?;
    let registry = Registry::default();
    for (round, amount) in [("cold", 100), ("hot", 65), ("hot", 100)] {
        let edit = Edits {
            ai_denoise: amount,
            ai_model: model,
            ..Default::default()
        };
        let start = Instant::now();
        let selected = registry.select(Mode::Independent, path, &edit)?;
        let prepared = selected.prepare_for_view(path, Quality::Preview(edge))?;
        let result = prepared.render(&edit)?;
        let wait = start.elapsed().as_secs_f64() * 1000.;
        let mut hash = Sha256::new();
        for v in result.as_raw() {
            hash.update(v.to_le_bytes());
        }
        println!(
            "{round} model={model} amount={amount} size={}x{} ms={wait:.3} pixels_sha={:x}",
            result.width(),
            result.height(),
            hash.finalize()
        );
    }
    Ok(())
}
