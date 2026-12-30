//! Small Apple Silicon kernels. No platform code is built on other targets.
#![cfg(all(target_os = "macos", target_arch = "aarch64"))]
#![deny(unsafe_op_in_unsafe_fn)]

use rayon::prelude::*;
use std::{
    mem::MaybeUninit,
    sync::atomic::{AtomicBool, Ordering},
};

const TRANSFER_START: u32 = 106 << 15;
const TRANSFER_END: u32 = 127 << 15;
const TRANSFER_LEN: usize = (TRANSFER_END - TRANSFER_START + 1) as usize;
const TRANSFER_LO: f32 = f32::from_bits(TRANSFER_START << 8);

#[inline(always)]
unsafe fn encode_sample(table: *const u32, x: f32) -> u16 {
    let bits = x.clamp(TRANSFER_LO, 1.0).to_bits();
    let idx = ((bits >> 8) - TRANSFER_START) as usize;
    // SAFETY: clamping to [TRANSFER_LO, 1.0] guarantees idx < TRANSFER_LEN.
    let entry = unsafe { *table.add(idx) };
    ((entry + (bits & 255)) >> 16) as u16
}

/// Fused linear-gain + finite-check + exact sRGB RGB16 encode + EXIF orientation
/// into a single output allocation (eliminating both intermediate buffers and
/// single-threaded zero-fill on large RAW frames).
pub fn render_simple_rgb16(
    linear: &[[f32; 3]],
    w: usize,
    h: usize,
    gains: [f32; 3],
    table: &[u32],
    orientation: u8,
) -> Option<Vec<u16>> {
    let total_px = w.checked_mul(h)?;
    let total_samples = total_px.checked_mul(3)?;
    if total_px == 0
        || linear.len() != total_px
        || table.len() < TRANSFER_LEN
        || !(1..=8).contains(&orientation)
        || !gains.iter().all(|v| v.is_finite())
    {
        return None;
    }
    let mut out = Vec::<u16>::with_capacity(total_samples);
    let spare = &mut out.spare_capacity_mut()[..total_samples];
    let failed = AtomicBool::new(false);
    let [g0, g1, g2] = gains;

    match orientation {
        1 => {
            const CHUNK: usize = 8192;
            spare
                .par_chunks_mut(CHUNK * 3)
                .enumerate()
                .for_each(|(block, dst)| {
                    let start = block * CHUNK;
                    let n = dst.len() / 3;
                    let src = &linear[start..start + n];
                    // SAFETY: NEON is baseline on aarch64 macOS; slices are in bounds.
                    let ok =
                        unsafe { encode_contiguous_neon(src, dst, [g0, g1, g2], table.as_ptr()) };
                    if !ok {
                        failed.store(true, Ordering::Relaxed);
                    }
                });
        }
        6 | 8 => {
            // Two-pass uninitialized sequential NEON encode + NEON 4x4 rotate:
            // Pass 1 streams the larger 248 MB f32 source sequentially while keeping
            // the 2.75 MB transfer LUT warm in L2 (~5.5 ms on 20.7 MP).
            // Pass 2 transposes the 2x-smaller 124 MB u16 buffer without LUT contention (~3.5 ms).
            let mut encoded = Vec::<u16>::with_capacity(total_samples);
            let enc_spare = &mut encoded.spare_capacity_mut()[..total_samples];
            const CHUNK: usize = 8192;
            enc_spare
                .par_chunks_mut(CHUNK * 3)
                .enumerate()
                .for_each(|(block, dst)| {
                    let start = block * CHUNK;
                    let n = dst.len() / 3;
                    let src = &linear[start..start + n];
                    // SAFETY: NEON is baseline on aarch64 macOS; slices are in bounds.
                    let ok =
                        unsafe { encode_contiguous_neon(src, dst, [g0, g1, g2], table.as_ptr()) };
                    if !ok {
                        failed.store(true, Ordering::Relaxed);
                    }
                });
            if failed.load(Ordering::Relaxed) {
                return None;
            }
            // SAFETY: every element in `encoded` was written by `encode_contiguous_neon`.
            unsafe {
                encoded.set_len(total_samples);
            }
            let clockwise = orientation == 6;
            let stride = h * 3;
            const ROWS: usize = 32;
            spare
                .par_chunks_mut(stride * ROWS)
                .enumerate()
                .for_each(|(i, band)| {
                    let start = i * ROWS;
                    let count = band.len() / stride;
                    let x = if clockwise { start } else { w - start - count };
                    // SAFETY: band has `count * h * 3` elements initialized by `rotate_band_uninit`.
                    unsafe {
                        rotate_band_uninit(&encoded, w, h, x, band, clockwise);
                    }
                });
        }
        _ => {
            let (out_w, out_h) = if orientation >= 5 { (h, w) } else { (w, h) };
            let stride = out_w * 3;
            const ROWS: usize = 32;
            spare
                .par_chunks_mut(stride * ROWS)
                .enumerate()
                .for_each(|(band_idx, band)| {
                    let tptr = table.as_ptr();
                    let y0 = band_idx * ROWS;
                    let rows = band.len() / stride;
                    for dy in 0..rows {
                        let oy = y0 + dy;
                        if oy >= out_h {
                            break;
                        }
                        let dst_row = &mut band[dy * stride..(dy + 1) * stride];
                        for ox in 0..out_w {
                            let (sx, sy) = match orientation {
                                2 => (w - 1 - ox, oy),
                                3 => (w - 1 - ox, h - 1 - oy),
                                4 => (ox, h - 1 - oy),
                                5 => (oy, ox),
                                7 => (w - 1 - oy, h - 1 - ox),
                                _ => unreachable!(),
                            };
                            let rgb = linear[sy * w + sx];
                            if !rgb[0].is_finite() || !rgb[1].is_finite() || !rgb[2].is_finite() {
                                failed.store(true, Ordering::Relaxed);
                                return;
                            }
                            let p = ox * 3;
                            // SAFETY: table has >= TRANSFER_LEN entries.
                            unsafe {
                                dst_row[p].write(encode_sample(tptr, rgb[0] * g0));
                                dst_row[p + 1].write(encode_sample(tptr, rgb[1] * g1));
                                dst_row[p + 2].write(encode_sample(tptr, rgb[2] * g2));
                            }
                        }
                    }
                });
        }
    }

    if failed.load(Ordering::Relaxed) {
        return None;
    }
    // SAFETY: every element in 0..total_samples was initialized above.
    unsafe {
        out.set_len(total_samples);
    }
    Some(out)
}

unsafe fn encode_contiguous_neon(
    src: &[[f32; 3]],
    dst: &mut [MaybeUninit<u16>],
    gains: [f32; 3],
    table: *const u32,
) -> bool {
    let n = src.len();
    let src_ptr = src.as_ptr().cast::<f32>();
    let dst_ptr = dst.as_mut_ptr().cast::<u16>();
    // SAFETY: NEON loads/stores stay strictly within 0..3*n; table has >= TRANSFER_LEN entries.
    unsafe {
        let vr_g = vdupq_n_f32(gains[0]);
        let vg_g = vdupq_n_f32(gains[1]);
        let vb_g = vdupq_n_f32(gains[2]);
        let vlo = vdupq_n_f32(TRANSFER_LO);
        let vhi = vdupq_n_f32(1.0);
        let mut max_bits = vdupq_n_u32(0);

        let mut i = 0usize;
        while i + 4 <= n {
            let px = vld3q_f32(src_ptr.add(i * 3));
            let m0 = vmaxq_u32(
                vreinterpretq_u32_f32(vabsq_f32(px.0)),
                vreinterpretq_u32_f32(vabsq_f32(px.1)),
            );
            max_bits = vmaxq_u32(
                max_bits,
                vmaxq_u32(m0, vreinterpretq_u32_f32(vabsq_f32(px.2))),
            );

            let r = vminnmq_f32(vmaxnmq_f32(vmulq_f32(px.0, vr_g), vlo), vhi);
            let g = vminnmq_f32(vmaxnmq_f32(vmulq_f32(px.1, vg_g), vlo), vhi);
            let b = vminnmq_f32(vmaxnmq_f32(vmulq_f32(px.2, vb_g), vlo), vhi);

            let mut rb = [0u32; 4];
            let mut gb = [0u32; 4];
            let mut bb = [0u32; 4];
            vst1q_u32(rb.as_mut_ptr(), vreinterpretq_u32_f32(r));
            vst1q_u32(gb.as_mut_ptr(), vreinterpretq_u32_f32(g));
            vst1q_u32(bb.as_mut_ptr(), vreinterpretq_u32_f32(b));

            for k in 0..4 {
                let p = (i + k) * 3;
                let r_bits = rb[k];
                let g_bits = gb[k];
                let b_bits = bb[k];
                *dst_ptr.add(p) = ((*table.add(((r_bits >> 8) - TRANSFER_START) as usize)
                    + (r_bits & 255))
                    >> 16) as u16;
                *dst_ptr.add(p + 1) = ((*table.add(((g_bits >> 8) - TRANSFER_START) as usize)
                    + (g_bits & 255))
                    >> 16) as u16;
                *dst_ptr.add(p + 2) = ((*table.add(((b_bits >> 8) - TRANSFER_START) as usize)
                    + (b_bits & 255))
                    >> 16) as u16;
            }
            i += 4;
        }
        if vmaxvq_u32(max_bits) >= 0x7f80_0000 {
            return false;
        }
        while i < n {
            let rgb = *src.get_unchecked(i);
            if !rgb[0].is_finite() || !rgb[1].is_finite() || !rgb[2].is_finite() {
                return false;
            }
            let p = i * 3;
            *dst_ptr.add(p) = encode_sample(table, rgb[0] * gains[0]);
            *dst_ptr.add(p + 1) = encode_sample(table, rgb[1] * gains[1]);
            *dst_ptr.add(p + 2) = encode_sample(table, rgb[2] * gains[2]);
            i += 1;
        }
    }
    true
}

unsafe fn rotate_band_uninit(
    src: &[u16],
    w: usize,
    h: usize,
    x: usize,
    band: &mut [MaybeUninit<u16>],
    clockwise: bool,
) {
    let n = band.len() / (3 * h);
    let dest_row = |i| if clockwise { i } else { n - 1 - i };
    let source_row = |j| if clockwise { h - 1 - j } else { j };
    let dst_ptr = band.as_mut_ptr().cast::<u16>();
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
                        vst3_u16(dst_ptr.add(pos), uint16x4x3_t(r[k], g[k], b[k]));
                    }
                }
                i += 4;
            }
        }
        for u in i..n {
            for v in j..(j + 4).min(h) {
                let from = 3 * (source_row(v) * w + x + u);
                let to = 3 * (dest_row(u) * h + v);
                // SAFETY: `from + 3 <= src.len()` and `to + 3 <= band.len()`.
                unsafe {
                    std::ptr::copy_nonoverlapping(src.as_ptr().add(from), dst_ptr.add(to), 3);
                }
            }
        }
    }
}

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
fn render_simple_matches_scalar_across_all_orientations_and_rejects_nan() {
    let table: Vec<u32> = (TRANSFER_START..=TRANSFER_END)
        .map(|bin| ((bin - TRANSFER_START) & 0xffff) << 16)
        .collect();
    let gains = [1.25f32, 0.9, 1.1];
    for (w, h) in [(1, 1), (3, 5), (4, 4), (33, 35), (68, 77)] {
        let linear: Vec<[f32; 3]> = (0..w * h)
            .map(|i| {
                [
                    ((i * 17) % 1000) as f32 / 1000.0,
                    ((i * 31) % 1000) as f32 / 1000.0,
                    ((i * 53) % 1000) as f32 / 1000.0,
                ]
            })
            .collect();
        for o in 1..=8u8 {
            let got = render_simple_rgb16(&linear, w, h, gains, &table, o).unwrap();
            let (ow, oh) = if o >= 5 { (h, w) } else { (w, h) };
            assert_eq!(got.len(), ow * oh * 3);
            for oy in 0..oh {
                for ox in 0..ow {
                    let (sx, sy) = match o {
                        1 => (ox, oy),
                        2 => (w - 1 - ox, oy),
                        3 => (w - 1 - ox, h - 1 - oy),
                        4 => (ox, h - 1 - oy),
                        5 => (oy, ox),
                        6 => (oy, h - 1 - ox),
                        7 => (w - 1 - oy, h - 1 - ox),
                        8 => (w - 1 - oy, ox),
                        _ => unreachable!(),
                    };
                    let rgb = linear[sy * w + sx];
                    let p = (oy * ow + ox) * 3;
                    for c in 0..3 {
                        let expected = unsafe { encode_sample(table.as_ptr(), rgb[c] * gains[c]) };
                        assert_eq!(got[p + c], expected, "{w}x{h} o={o} ({ox},{oy}) c={c}");
                    }
                }
            }
        }
        let mut bad = linear.clone();
        bad[w * h - 1][1] = f32::NAN;
        for o in [1u8, 6, 8, 3] {
            assert!(render_simple_rgb16(&bad, w, h, gains, &table, o).is_none());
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

const APPLE_PAGE_SIZE: usize = 16_384;
const MAX_RECYCLED_ALIGNED_PIXELS: usize = 4_500_000;

fn aligned_pool() -> &'static std::sync::Mutex<Option<AlignedRgb>> {
    static POOL: std::sync::OnceLock<std::sync::Mutex<Option<AlignedRgb>>> =
        std::sync::OnceLock::new();
    POOL.get_or_init(|| std::sync::Mutex::new(None))
}

/// Unified-memory `MTLBuffer`-backed linear RGB buffer (with page-aligned fallback
/// when no Metal device is present). CPU demosaic writes directly into shared GPU memory,
/// eliminating both the 26+ MiB copy and per-switch GPU page-table mapping.
pub struct AlignedRgb {
    ptr: std::ptr::NonNull<[f32; 3]>,
    len: usize,
    cap_bytes: usize,
    mtl_buf: *mut std::ffi::c_void,
}

// SAFETY: `AlignedRgb` uniquely owns its buffer (or shares it immutably via `Arc`).
unsafe impl Send for AlignedRgb {}
// SAFETY: Shared references only allow reading `&[[f32; 3]]` (Sync) and Metal reads immutably.
unsafe impl Sync for AlignedRgb {}

impl AlignedRgb {
    /// Allocate or recycle a unified-memory buffer of `len` initialized RGB triples.
    pub fn try_new(len: usize) -> Option<Self> {
        let raw_bytes = len.checked_mul(std::mem::size_of::<[f32; 3]>())?;
        let needed_bytes = raw_bytes.max(1).checked_next_multiple_of(APPLE_PAGE_SIZE)?;
        let layout = std::alloc::Layout::from_size_align(needed_bytes, APPLE_PAGE_SIZE).ok()?;
        if len <= MAX_RECYCLED_ALIGNED_PIXELS
            && let Ok(mut slot) = aligned_pool().lock()
            && let Some(mut recycled) = slot.take()
        {
            if recycled.cap_bytes == needed_bytes {
                recycled.len = len;
                return Some(recycled);
            }
            drop(recycled);
        }
        unsafe extern "C" {
            fn nk_shared_buf_new(
                bytes: usize,
                out_ptr: *mut *mut std::ffi::c_void,
            ) -> *mut std::ffi::c_void;
        }
        let mut contents: *mut std::ffi::c_void = std::ptr::null_mut();
        // SAFETY: allocates a zeroed MTLResourceStorageModeShared buffer >= needed_bytes.
        let mtl_buf = unsafe { nk_shared_buf_new(needed_bytes, &mut contents) };
        if !mtl_buf.is_null()
            && let Some(ptr) = std::ptr::NonNull::new(contents.cast::<[f32; 3]>())
        {
            return Some(Self {
                ptr,
                len,
                cap_bytes: needed_bytes,
                mtl_buf,
            });
        }
        // SAFETY: `needed_bytes` is non-zero and a multiple of `APPLE_PAGE_SIZE`.
        let raw = unsafe { std::alloc::alloc_zeroed(layout) };
        let ptr = std::ptr::NonNull::new(raw.cast::<[f32; 3]>())?;
        Some(Self {
            ptr,
            len,
            cap_bytes: needed_bytes,
            mtl_buf: std::ptr::null_mut(),
        })
    }

    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub(crate) fn mtl_buf(&self) -> *mut std::ffi::c_void {
        self.mtl_buf
    }
}

impl std::ops::Deref for AlignedRgb {
    type Target = [[f32; 3]];

    fn deref(&self) -> &Self::Target {
        // SAFETY: `ptr` is valid, aligned, and initialized for `cap_bytes >= len * 12`.
        unsafe { std::slice::from_raw_parts(self.ptr.as_ptr(), self.len) }
    }
}

impl std::ops::DerefMut for AlignedRgb {
    fn deref_mut(&mut self) -> &mut Self::Target {
        // SAFETY: unique `&mut self` access to initialized `len` elements.
        unsafe { std::slice::from_raw_parts_mut(self.ptr.as_ptr(), self.len) }
    }
}

impl Drop for AlignedRgb {
    fn drop(&mut self) {
        if self.cap_bytes == 0 {
            return;
        }
        let max_recycled_bytes = (MAX_RECYCLED_ALIGNED_PIXELS * std::mem::size_of::<[f32; 3]>())
            .next_multiple_of(APPLE_PAGE_SIZE);
        if self.cap_bytes >= 65_536 * std::mem::size_of::<[f32; 3]>()
            && self.cap_bytes <= max_recycled_bytes
            && let Ok(mut slot) = aligned_pool().try_lock()
            && slot.is_none()
        {
            let recycled = Self {
                ptr: self.ptr,
                len: self.len,
                cap_bytes: self.cap_bytes,
                mtl_buf: self.mtl_buf,
            };
            self.cap_bytes = 0;
            self.mtl_buf = std::ptr::null_mut();
            *slot = Some(recycled);
            return;
        }
        if !self.mtl_buf.is_null() {
            unsafe extern "C" {
                fn nk_shared_buf_drop(mtl_buf: *mut std::ffi::c_void);
            }
            // SAFETY: balances `__bridge_retained` in `nk_shared_buf_new`.
            unsafe {
                nk_shared_buf_drop(self.mtl_buf);
            }
            self.mtl_buf = std::ptr::null_mut();
        } else if let Ok(layout) =
            std::alloc::Layout::from_size_align(self.cap_bytes, APPLE_PAGE_SIZE)
        {
            // SAFETY: matches the exact layout used in `alloc_zeroed`.
            unsafe {
                std::alloc::dealloc(self.ptr.as_ptr().cast::<u8>(), layout);
            }
        }
        self.cap_bytes = 0;
    }
}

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

/// FFI-compatible direct Huffman fallback entry for Apple Silicon NEF row decoding.
#[derive(Clone, Copy)]
#[repr(C, align(16))]
pub struct NefDirectEntry {
    pub meta: u32,
    pub mask: u32,
    pub add_bias: i32,
    pub neg_bias: i32,
}

/// Apple Silicon native C row decoder for 14-bit prefix-pair Nikon Huffman tables.
/// Validates all slice lengths and masks upfront before entering the unchecked inner loop.
#[allow(clippy::too_many_arguments)]
pub fn decode_nef_row_pair_prefix(
    src: &[u8],
    pos: &mut usize,
    consumed: &mut u32,
    bits: &mut u64,
    pair_table: &[u32; 1 << 14],
    direct: &[NefDirectEntry],
    direct_mask: usize,
    prefix_shift: u32,
    pred_up1: &mut i32,
    pred_up2: &mut i32,
    random: &mut u32,
    max_i32: i32,
    dither_pairs: Option<&[[u16; 2]]>,
    dst: &mut [u16],
) -> bool {
    if dst.len() < 2
        || !dst.len().is_multiple_of(2)
        || direct.is_empty()
        || !direct.len().is_power_of_two()
        || direct_mask != direct.len() - 1
        || prefix_shift >= 64
        || max_i32 < 0
    {
        return false;
    }
    let dither_ptr = match dither_pairs {
        Some(entries) => {
            if entries.len() <= max_i32 as usize {
                return false;
            }
            entries.as_ptr().cast::<u16>()
        }
        None => std::ptr::null(),
    };
    unsafe extern "C" {
        fn nk_decode_nef_row_pair_prefix(
            src: *const u8,
            src_len: usize,
            pos_io: *mut usize,
            consumed_io: *mut u32,
            bits_io: *mut u64,
            pair_table: *const u32,
            direct: *const NefDirectEntry,
            direct_mask: usize,
            prefix_shift: u32,
            pred_up1: *mut i32,
            pred_up2: *mut i32,
            rand_io: *mut u32,
            max_i32: i32,
            dither_pairs: *const u16,
            dst: *mut u16,
            width: usize,
        );
    }
    // SAFETY: all slice bounds, power-of-two direct_mask, prefix_shift, and
    // dither curve length (> max_i32) were validated above.
    unsafe {
        nk_decode_nef_row_pair_prefix(
            src.as_ptr(),
            src.len(),
            pos,
            consumed,
            bits,
            pair_table.as_ptr(),
            direct.as_ptr(),
            direct_mask,
            prefix_shift,
            pred_up1,
            pred_up2,
            random,
            max_i32,
            dither_ptr,
            dst.as_mut_ptr(),
            dst.len(),
        );
    }
    true
}
