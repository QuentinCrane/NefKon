//! Exact sRGB transfer for large Windows x64 and Apple Silicon renders.
use super::srgb;
use rayon::prelude::*;
use std::sync::OnceLock;

// Within each group of 256 adjacent positive floats there is at most
// one transition in the 16-bit output. Store the base code in the upper
// half and a bias that carries into that code at the first changed value.
// Below 2^-21 all inputs round to black.
const START: u32 = 106 << 15;
const END: u32 = 127 << 15;

pub(super) fn table() -> &'static [u32] {
    static DATA: OnceLock<Vec<u32>> = OnceLock::new();
    DATA.get_or_init(|| {
        (START..=END)
            .into_par_iter()
            .map(|bin| {
                let at = |i| u32::from(srgb(f32::from_bits((bin << 8) + i)));
                let base = at(0);
                if at(255) == base {
                    return base << 16;
                }
                let (mut lo, mut hi) = (1, 255);
                while lo < hi {
                    let mid = (lo + hi) / 2;
                    if at(mid) == base {
                        lo = mid + 1;
                    } else {
                        hi = mid;
                    }
                }
                (base << 16) + (65536 - lo)
            })
            .collect()
    })
}

#[inline(always)]
pub(super) fn encode(table: &[u32], x: f32) -> u16 {
    let bits = x.clamp(f32::from_bits(START << 8), 1.).to_bits();
    ((table[((bits >> 8) - START) as usize] + (bits & 255)) >> 16) as u16
}

#[test]
#[ignore = "exhaustive transfer sweep on the host's math library"]
fn compare_all_transfer_codes() {
    let t = table();
    (START..END).into_par_iter().for_each(|i| {
        for j in 0..256 {
            let x = f32::from_bits((i << 8) + j);
            assert_eq!(encode(t, x), srgb(x), "input {x:?}");
        }
    });
    for x in [-10., -0., 0., 1e-40, 1., 2., f32::MAX] {
        assert_eq!(encode(t, x), srgb(x));
    }
}
