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
    let count: usize = args.get(3).map(|s| s.parse().unwrap()).unwrap_or(10);
    let registry = Registry::default();
    let prepared = registry
        .select(Mode::Independent, path, &Edits::default())
        .unwrap()
        .prepare(path, Quality::Preview(edge))
        .unwrap();
    let cases = [
        (
            "exposure",
            Edits {
                ev: 0.4,
                ..Default::default()
            },
        ),
        (
            "denoise",
            Edits {
                denoise: 0.7,
                ..Default::default()
            },
        ),
        (
            "tone",
            Edits {
                shadows: 0.5,
                highlights: -0.4,
                contrast: 0.18,
                saturation: 0.22,
                ..Default::default()
            },
        ),
        (
            "tone-slider",
            Edits {
                shadows: 0.2,
                highlights: -0.4,
                contrast: 0.18,
                saturation: 0.22,
                ..Default::default()
            },
        ),
        (
            "lch",
            Edits {
                lch: [0.15, 0.25, -0.08],
                ..Default::default()
            },
        ),
        (
            "detail",
            Edits {
                sharpness: 0.6,
                clarity: 0.2,
                ..Default::default()
            },
        ),
        (
            "geometry",
            Edits {
                straighten: 3.0,
                perspective: [0.1, -0.15],
                turns: 1,
                ..Default::default()
            },
        ),
    ];
    for (label, e) in cases {
        if args.get(4).is_some_and(|filter| !label.starts_with(filter)) {
            continue;
        }
        let mut times = Vec::new();
        let mut hash = Sha256::new();
        for n in 0..=count {
            let mut edit = e;
            if label == "tone-slider" {
                edit.shadows += n as f32 * 0.01;
            } else {
                edit.ev += n as f32 * 0.01;
            }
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
            "{label} edge={edge} p50={:.3} p95={:.3} pixels_sha256={:x}",
            times[(count - 1) / 2],
            times[((count * 95).div_ceil(100) - 1).min(count - 1)],
            hash.finalize()
        );
    }
}
