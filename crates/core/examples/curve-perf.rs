use nefkon_core::{
    catalog::Edits,
    engine::{Mode, Quality, Registry},
};
use sha2::{Digest, Sha256};
use std::{path::Path, time::Instant};
fn main() {
    let args = std::env::args().collect::<Vec<_>>();
    let path = Path::new(&args[1]);
    let edge: u32 = args[2].parse().unwrap();
    let mut curve = Edits {
        smooth_curves: true,
        ..Default::default()
    };
    curve.free_curves[0].active = true;
    curve.free_curves[0].insert([0.28, 0.40]);
    curve.free_curves[0].insert([0.68, 0.80]);
    curve.free_curves[1].active = true;
    curve.free_curves[1].insert([0.49, 0.54]);
    let registry = Registry::default();
    let prepared = registry
        .select(Mode::Independent, path, &curve)
        .unwrap()
        .prepare(path, Quality::Preview(edge))
        .unwrap();
    for (case, smooth) in [("linear", false), ("smooth", true)] {
        curve.smooth_curves = smooth;
        let mut times = Vec::new();
        let mut hash = Sha256::new();
        for n in 0..=30 {
            let mut edit = curve;
            edit.ev = (n as f32 - 15.) / 20.;
            edit.warmth = (n as f32 - 15.) / 40.;
            let start = Instant::now();
            let result = prepared.render(&edit).unwrap();
            let elapsed = start.elapsed().as_secs_f64() * 1000.;
            if n != 0 {
                times.push(elapsed);
            }
            for v in result.as_raw() {
                hash.update(v.to_le_bytes());
            }
        }
        times.sort_by(f64::total_cmp);
        println!(
            "{case} edge={edge} p50={:.3} p95={:.3} pixels_sha256={:x}",
            times[14],
            times[28],
            hash.finalize()
        );
    }
}
