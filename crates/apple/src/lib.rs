//! Small Apple Silicon kernels. No platform code is built on other targets.
#![cfg(all(target_os = "macos", target_arch = "aarch64"))]
#![deny(unsafe_op_in_unsafe_fn)]

use rayon::prelude::*;

/// Transpose interleaved RGB16 in independent bands. Reversing source rows
/// or destination rows gives a clockwise or anticlockwise quarter turn.
pub fn rotate_rgb16(src: &[u16], w: usize, h: usize, clockwise: bool) -> Option<Vec<u16>> {
    if w == 0 || h == 0 || w.checked_mul(h)?.checked_mul(3)? != src.len() {
        return None;
    }
    let mut out = vec![0; src.len()];
    let stride = h * 3;
    const ROWS: usize = 32;
    out.par_chunks_mut(stride * ROWS)
        .enumerate()
        .for_each(|(i, band)| {
            let start = i * ROWS;
            let count = band.len() / stride;
            let x = if clockwise { start } else { w - start - count };
            // SAFETY: x..x+count is within each source row. This thread owns
            // exactly count complete output rows. NEON is baseline on arm64 Macs.
            unsafe {
                rotate_band(src, w, h, x, band, clockwise);
            }
        });
    Some(out)
}

use std::arch::aarch64::*;

#[inline(always)]
unsafe fn transpose(a: uint16x4_t, b: uint16x4_t, c: uint16x4_t, d: uint16x4_t) -> [uint16x4_t; 4] {
    // SAFETY: all operations only permute lanes within four NEON registers.
    unsafe {
        let ab = vtrn_u16(a, b);
        let cd = vtrn_u16(c, d);
        let even = vtrn_u32(vreinterpret_u32_u16(ab.0), vreinterpret_u32_u16(cd.0));
        let odd = vtrn_u32(vreinterpret_u32_u16(ab.1), vreinterpret_u32_u16(cd.1));
        [
            vreinterpret_u16_u32(even.0),
            vreinterpret_u16_u32(odd.0),
            vreinterpret_u16_u32(even.1),
            vreinterpret_u16_u32(odd.1),
        ]
    }
}

unsafe fn rotate_band(
    src: &[u16],
    w: usize,
    h: usize,
    x: usize,
    band: &mut [u16],
    clockwise: bool,
) {
    let n = band.len() / (3 * h);
    let dest_row = |i| if clockwise { i } else { n - 1 - i };
    let source_row = |j| if clockwise { h - 1 - j } else { j };
    // Working in 4×4 tiles avoids strided single-pixel writes. vld3/vst3
    // unpack and repack RGB directly, with no 4th channel or planar scratch.
    for j in (0..h).step_by(4) {
        let mut i = 0;
        if j + 4 <= h {
            while i + 4 <= n {
                // SAFETY: both extents of the tile were checked. Each load
                // and store accesses exactly four consecutive RGB triples.
                unsafe {
                    let load = |row| vld3_u16(src.as_ptr().add(3 * (source_row(row) * w + x + i)));
                    let (a, b, c, d) = (load(j), load(j + 1), load(j + 2), load(j + 3));
                    let r = transpose(a.0, b.0, c.0, d.0);
                    let g = transpose(a.1, b.1, c.1, d.1);
                    let b = transpose(a.2, b.2, c.2, d.2);
                    for k in 0..4 {
                        let pos = 3 * (dest_row(i + k) * h + j);
                        vst3_u16(band.as_mut_ptr().add(pos), uint16x4x3_t(r[k], g[k], b[k]));
                    }
                }
                i += 4;
            }
        }
        for u in i..n {
            for v in j..(j + 4).min(h) {
                let from = 3 * (source_row(v) * w + x + u);
                let to = 3 * (dest_row(u) * h + v);
                band[to..to + 3].copy_from_slice(&src[from..from + 3]);
            }
        }
    }
}

#[test]
fn tails_and_partial_bands_preserve_all_channels() {
    for w in [1, 3, 4, 5, 31, 32, 33, 68, 97] {
        for h in [1, 2, 4, 7, 64, 77] {
            let src: Vec<u16> = (0..w * h * 3).map(|x| (x * 113) as u16).collect();
            for cw in [false, true] {
                let out = rotate_rgb16(&src, w, h, cw).unwrap();
                for y in 0..h {
                    for x in 0..w {
                        let a = 3 * (y * w + x);
                        let b = 3 * if cw {
                            x * h + h - 1 - y
                        } else {
                            (w - 1 - x) * h + y
                        };
                        assert_eq!(src[a..a + 3], out[b..b + 3]);
                    }
                }
            }
        }
    }
    assert!(rotate_rgb16(&[0; 8], 3, 1, true).is_none());
}

mod metal;
pub use metal::MetalPreview;

/// Call once on a dedicated thread serving the currently selected image.
pub fn user_initiated_worker() {
    unsafe extern "C" {
        fn nk_user_initiated();
    }
    // SAFETY: updates only the scheduler hint of the calling thread.
    unsafe {
        nk_user_initiated();
    }
}

/// Keep speculative decoding below interactive work in the system scheduler.
pub fn utility_worker() {
    unsafe extern "C" {
        fn nk_utility();
    }
    // SAFETY: updates only the calling thread's scheduling hint.
    unsafe {
        nk_utility();
    }
}
