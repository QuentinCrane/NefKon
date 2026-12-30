//! Fast concrete-type Nikon NEF Huffman decoder.
//! Reuses rawler's camera metadata, white balance, black/white levels and crop
//! via dummy decode, then runs a zero-vtable 64-bit bitpump with a 2-symbol
//! packed L1-resident Huffman table matching rawler's sensor samples bit-for-bit.
use crate::Result;
use rawler::{
    RawImage, RawImageData,
    bits::{Endian, LEu16},
    decoders::nef::NikonMakernote,
    formats::tiff::{GenericTiffReader, Value, ifd::OffsetMode, reader::TiffReader},
    rawsource::RawSource,
    tags::{ExifTag, TiffCommonTag},
};
use std::sync::OnceLock;

const PAIR_BITS: u32 = 14;
const PAIR_SIZE: usize = 1 << PAIR_BITS;
const SINGLE_BITS: u32 = 14;
const SINGLE_SIZE: usize = 1 << SINGLE_BITS;
const MAX_DIM: usize = 65_536;
const MAX_PIXELS: usize = 256_000_000;
const MAX_EOF_PAD_BITS: usize = 64;
const MAX_SLAB_POOL: usize = 8;
const MAX_POOLED_SLAB_LEN: usize = 2 * 1024 * 1024;

fn slab_pool() -> &'static std::sync::Mutex<Vec<Vec<u16>>> {
    static POOL: OnceLock<std::sync::Mutex<Vec<Vec<u16>>>> = OnceLock::new();
    POOL.get_or_init(|| std::sync::Mutex::new(Vec::new()))
}

fn take_slab(slab_len: usize) -> Result<Vec<u16>> {
    if slab_len <= MAX_POOLED_SLAB_LEN
        && let Ok(mut pool) = slab_pool().lock()
        && let Some(mut slab) = pool.pop()
    {
        if slab.len() < slab_len {
            slab.try_reserve_exact(slab_len - slab.len())
                .map_err(|_| "insufficient memory for NEF preview slab")?;
            slab.resize(slab_len, 0);
        }
        return Ok(slab);
    }
    let mut slab = Vec::new();
    slab.try_reserve_exact(slab_len)
        .map_err(|_| "insufficient memory for NEF preview slab")?;
    slab.resize(slab_len, 0);
    Ok(slab)
}

fn return_slab(slab: Vec<u16>) {
    if slab.capacity() <= MAX_POOLED_SLAB_LEN
        && !slab.is_empty()
        && let Ok(mut pool) = slab_pool().lock()
        && pool.len() < MAX_SLAB_POOL
    {
        pool.push(slab);
    }
}

// Extracted Nikon Huffman tables (12/14-bit lossy, lossy-split, and lossless).
const NIKON_TREE: [[[u8; 16]; 3]; 6] = [
    [
        // 12-bit lossy
        [0, 0, 1, 5, 1, 1, 1, 1, 1, 1, 2, 0, 0, 0, 0, 0],
        [5, 4, 3, 6, 2, 7, 1, 0, 8, 9, 11, 10, 12, 0, 0, 0],
        [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
    ],
    [
        // 12-bit lossy after split
        [0, 0, 1, 5, 1, 1, 1, 1, 1, 1, 2, 0, 0, 0, 0, 0],
        [6, 5, 5, 5, 5, 5, 4, 3, 2, 1, 0, 11, 12, 12, 0, 0],
        [3, 5, 3, 2, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
    ],
    [
        // 12-bit lossless
        [0, 0, 1, 4, 2, 3, 1, 2, 0, 0, 0, 0, 0, 0, 0, 0],
        [5, 4, 6, 3, 7, 2, 8, 1, 9, 0, 10, 11, 12, 0, 0, 0],
        [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
    ],
    [
        // 14-bit lossy
        [0, 0, 1, 4, 3, 1, 1, 1, 1, 1, 2, 0, 0, 0, 0, 0],
        [5, 6, 4, 7, 8, 3, 9, 2, 1, 0, 10, 11, 12, 13, 14, 0],
        [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
    ],
    [
        // 14-bit lossy after split
        [0, 0, 1, 5, 1, 1, 1, 1, 1, 1, 1, 2, 0, 0, 0, 0],
        [8, 7, 7, 7, 7, 7, 6, 5, 4, 3, 2, 1, 0, 13, 14, 0],
        [0, 5, 4, 3, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
    ],
    [
        // 14-bit lossless
        [0, 0, 1, 4, 2, 2, 3, 1, 2, 0, 0, 0, 0, 0, 0, 0],
        [7, 6, 8, 5, 9, 4, 10, 3, 11, 12, 2, 0, 1, 13, 14, 0],
        [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
    ],
];

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
use nefkon_apple::NefDirectEntry as DirectEntry;

#[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
#[derive(Clone, Copy)]
#[repr(C, align(16))]
struct DirectEntry {
    // Bit 0..=7: code_bits, 8..=15: total_bits, 16..=23: rshift = (64 - dl) & 63, 24..=31: shift.
    meta: u32,
    // 0 when diff_len == 0, !0u32 otherwise (eliminates shift-by-64 branch).
    mask: u32,
    // 0 when diff_len == 0 or shift == 0, else 1 << (shift - 1).
    add_bias: i32,
    // 0 when diff_len == 0, else (shift == 0) as i32 - (1 << (diff_len + shift)).
    neg_bias: i32,
}

enum FastLookup {
    /// For all zero-shift trees (0, 2, 3, 5 — 12/14-bit lossless & lossy):
    /// 64 KiB 14-bit prefix-pair table indexing `(total0 + cb1 <= 14)` so pixel 0's
    /// full value + pixel 1's Huffman code prefix resolve in ONE L1D lookup (~97–99%
    /// hit rate on both 12-bit and 14-bit NEFs), while pixel 1's extra bits (`dl1`)
    /// are extracted branchlessly off the critical path.
    ///
    /// Packed `u32` layout (0 = miss -> cold `decode_direct` fallback):
    /// - bits 0..6:   `total_both = total0 + total1` (1..=28)
    /// - bits 6..10:  `dl1` (0..=14)
    /// - bits 10..14: `off1 = total0 + cb1` (4..=14)
    /// - bits 17..32: signed 15-bit `d0` (`-16384..=16383`)
    PairPrefix(Box<[u32; PAIR_SIZE]>),
    /// For split-lossy trees (1, 4, where `shiftval != 0`): 64 KiB 14-bit single table.
    Single(Box<[i32; SINGLE_SIZE]>),
}

struct FastHuffTable {
    lookup: FastLookup,
    // Cold branchless direct fallback for rare symbols exceeding table width.
    direct: Vec<DirectEntry>,
    direct_mask: usize,
    prefix_shift: u32,
}

impl FastHuffTable {
    fn build(num: usize) -> Self {
        let bits = &NIKON_TREE[num][0];
        let huffval = &NIKON_TREE[num][1];
        let shiftval = &NIKON_TREE[num][2];

        let mut nbits = 15u32;
        while nbits > 0 && bits[nbits as usize] == 0 {
            nbits -= 1;
        }
        let zero = DirectEntry {
            meta: 0,
            mask: 0,
            add_bias: 0,
            neg_bias: 0,
        };
        let mut direct = vec![zero; 1usize << nbits];
        let mut h = 0usize;
        let mut pos = 0usize;
        for len in 0..nbits {
            for _ in 0..bits[len as usize + 1] {
                let repeat = 1usize << (nbits - len - 1);
                let cb = len + 1;
                let dl = u32::from(huffval[pos]);
                let sh = u32::from(shiftval[pos]);
                let total = cb + dl;
                let rshift = (64 - dl) & 63;
                let mask = if dl == 0 { 0 } else { u32::MAX };
                let add_bias = if dl == 0 || sh == 0 {
                    0
                } else {
                    1i32 << (sh - 1)
                };
                let neg_bias = if dl == 0 {
                    0
                } else {
                    i32::from(sh == 0) - (1i32 << (dl + sh))
                };
                let entry = DirectEntry {
                    meta: cb | (total << 8) | (rshift << 16) | (sh << 24),
                    mask,
                    add_bias,
                    neg_bias,
                };
                for slot in &mut direct[h..h + repeat] {
                    *slot = entry;
                }
                h += repeat;
                pos += 1;
            }
        }
        let direct_mask = direct.len() - 1;
        let prefix_shift = 64 - nbits;

        let decode_direct = |w: u64| -> (u32, i32) {
            let e = direct[((w >> prefix_shift) as usize) & direct_mask];
            let cb = e.meta & 0xff;
            let total = (e.meta >> 8) & 0xff;
            let rshift = (e.meta >> 16) & 0xff;
            let sh = e.meta >> 24;
            let shifted = w << cb;
            let raw = (((shifted >> rshift) as u32) & e.mask) as i32;
            let val = (raw << sh) + e.add_bias;
            let is_neg = !((shifted as i64) >> 63) as i32;
            (total, val + (e.neg_bias & is_neg))
        };

        let lookup = if shiftval.iter().all(|&s| s == 0) {
            let mut pair_prefix = Box::new([0u32; PAIR_SIZE]);
            for (i, slot) in pair_prefix.iter_mut().enumerate() {
                let w0 = (i as u64) << (64 - PAIR_BITS);
                let (t0, d0) = decode_direct(w0);
                if t0 == 0 || t0 >= PAIR_BITS || !(-16384..=16383).contains(&d0) {
                    continue;
                }
                let w1 = w0 << t0;
                let e1 = direct[((w1 >> prefix_shift) as usize) & direct_mask];
                let cb1 = e1.meta & 0xff;
                let t1 = (e1.meta >> 8) & 0xff;
                let dl1 = t1.saturating_sub(cb1);
                let off1 = t0 + cb1;
                let total_both = t0 + t1;
                if cb1 > 0 && off1 <= PAIR_BITS && dl1 <= 14 && total_both <= 28 {
                    *slot = ((d0 as u32) << 17) | (off1 << 10) | (dl1 << 6) | total_both;
                }
            }
            FastLookup::PairPrefix(pair_prefix)
        } else {
            let mut single_cache = Box::new([0i32; SINGLE_SIZE]);
            for (i, slot) in single_cache.iter_mut().enumerate() {
                let w0 = (i as u64) << (64 - SINGLE_BITS);
                let (t0, d0) = decode_direct(w0);
                if t0 > 0 && t0 <= SINGLE_BITS {
                    *slot = (d0 << 8) | (t0 as i32);
                }
            }
            FastLookup::Single(single_cache)
        };

        Self {
            lookup,
            direct,
            direct_mask,
            prefix_shift,
        }
    }

    #[cold]
    #[inline(never)]
    fn decode_direct_cold(&self, w: u64) -> (u32, i32) {
        self.decode_direct(w)
    }

    /// Branchlessly decode one symbol from an MSB-aligned window with >= 25 valid bits.
    #[inline(always)]
    fn decode_direct(&self, w: u64) -> (u32, i32) {
        let e = self.direct[((w >> self.prefix_shift) as usize) & self.direct_mask];
        let cb = e.meta & 0xff;
        let total = (e.meta >> 8) & 0xff;
        let rshift = (e.meta >> 16) & 0xff;
        let sh = e.meta >> 24;
        let shifted = w << cb;
        let raw = (((shifted >> rshift) as u32) & e.mask) as i32;
        let val = (raw << sh) + e.add_bias;
        let is_neg = !((shifted as i64) >> 63) as i32;
        (total, val + (e.neg_bias & is_neg))
    }
}

fn tables() -> &'static [FastHuffTable; 6] {
    static TABLES: OnceLock<[FastHuffTable; 6]> = OnceLock::new();
    TABLES.get_or_init(|| std::array::from_fn(FastHuffTable::build))
}

#[inline(always)]
fn load_be64(src: &[u8], pos: usize) -> u64 {
    if let Some(chunk) = src.get(pos..pos + 8) {
        let arr: [u8; 8] = chunk.try_into().unwrap();
        u64::from_be_bytes(arr)
    } else {
        load_be64_tail(src, pos)
    }
}

#[cold]
#[inline(never)]
fn load_be64_tail(src: &[u8], pos: usize) -> u64 {
    let mut arr = [0u8; 8];
    if pos < src.len() {
        let avail = src.len() - pos;
        arr[..avail].copy_from_slice(&src[pos..]);
    }
    u64::from_be_bytes(arr)
}

#[inline(always)]
fn refill57(src: &[u8], pos: &mut usize, consumed: &mut u32, bits: &mut u64) {
    *pos += (*consumed >> 3) as usize;
    *consumed &= 7;
    *bits = load_be64(src, *pos) << *consumed;
}

trait PixelCurve {
    fn map(&self, val: i32, rand: &mut u32) -> u16;
    fn max_output(&self) -> u16;
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    fn max_i32(&self) -> i32;
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    fn dither_pairs(&self) -> Option<&[[u16; 2]]>;
}

/// Zero-lookup branchless exact dither for lossless NEF (identity linearization curve).
struct IdentityCurve {
    max_i32: i32,
    max_u16: u16,
}

impl IdentityCurve {
    fn new(max_i32: i32) -> Self {
        Self {
            max_i32,
            max_u16: max_i32 as u16,
        }
    }
}

impl PixelCurve for IdentityCurve {
    #[inline(always)]
    fn map(&self, val: i32, rand: &mut u32) -> u16 {
        let v = val.clamp(0, self.max_i32) as u16;
        let r = *rand;
        *rand = 15700u32.wrapping_mul(r & 65535).wrapping_add(r >> 16);
        let dec = u16::from(((r & 0x600) != 0x600) & (v != 0) & (v != self.max_u16));
        v - dec
    }

    fn max_output(&self) -> u16 {
        self.max_u16
    }

    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    fn max_i32(&self) -> i32 {
        self.max_i32
    }

    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    fn dither_pairs(&self) -> Option<&[[u16; 2]]> {
        None
    }
}

struct DitherCurve {
    entries: Vec<[u16; 2]>,
    max_i32: i32,
    max_out: u16,
}

impl DitherCurve {
    fn new(points: &[u16], max_i32: i32) -> Result<Self> {
        if points.len() <= max_i32 as usize {
            return Err("truncated Nikon linearization curve".into());
        }
        let mut entries = Vec::new();
        entries
            .try_reserve_exact(points.len())
            .map_err(|_| "insufficient memory for linearization curve")?;
        let mut max_out = 0u16;
        for i in 0..points.len() {
            let center = points[i];
            let lower = if i > 0 { points[i - 1] } else { center };
            let upper = if i + 1 < points.len() {
                points[i + 1]
            } else {
                center
            };
            if lower > center || center > upper {
                return Err("non-monotonic Nikon linearization curve".into());
            }
            let delta = u32::from(upper) - u32::from(lower);
            let base = if center == 0 {
                0
            } else {
                let half_span = ((delta + 2) / 4) as u16;
                center
                    .checked_sub(half_span)
                    .ok_or("invalid Nikon linearization curve step")?
            };
            let hi =
                (u32::from(base) + ((delta * 2047 + 1024) >> 12)).min(u32::from(u16::MAX)) as u16;
            if i <= max_i32 as usize && hi > max_out {
                max_out = hi;
            }
            entries.push([base, delta as u16]);
        }
        Ok(Self {
            entries,
            max_i32,
            max_out,
        })
    }
}

impl PixelCurve for DitherCurve {
    #[inline(always)]
    fn map(&self, val: i32, rand: &mut u32) -> u16 {
        let [base, delta] = self.entries[val.clamp(0, self.max_i32) as usize];
        let r = *rand;
        let pixel = u32::from(base) + ((u32::from(delta) * (r & 2047) + 1024) >> 12);
        *rand = 15700u32.wrapping_mul(r & 65535).wrapping_add(r >> 16);
        pixel as u16
    }

    fn max_output(&self) -> u16 {
        self.max_out
    }

    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    fn max_i32(&self) -> i32 {
        self.max_i32
    }

    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    fn dither_pairs(&self) -> Option<&[[u16; 2]]> {
        Some(&self.entries)
    }
}

#[inline(always)]
fn unpack_pair_prefix(w: u64, entry: u32) -> (i32, i32) {
    let d0 = (entry as i32) >> 17;
    let off1 = (entry >> 10) & 0xf;
    let dl1 = (entry >> 6) & 0xf;
    let shifted1 = w << off1;
    let raw1 = ((shifted1 >> 1) >> (63 - dl1)) as i32;
    let is_neg1 = !((shifted1 as i64) >> 63) as i32;
    let d1 = raw1 + ((1i32 - (1i32 << dl1)) & is_neg1);
    (d0, d1)
}

#[cold]
#[inline(never)]
fn decode_pair_direct_cold(
    src: &[u8],
    p: &mut usize,
    c: &mut u32,
    b: &mut u64,
    htable: &FastHuffTable,
) -> (i32, i32) {
    refill57(src, p, c, b);
    let (t0, d0) = htable.decode_direct(*b);
    *b <<= t0;
    *c += t0;
    if *c >= 36 {
        refill57(src, p, c, b);
    }
    let (t1, d1) = htable.decode_direct(*b);
    *b <<= t1;
    *c += t1;
    (d0, d1)
}

#[allow(clippy::too_many_arguments)]
#[inline(always)]
fn decode_one_row<C: PixelCurve>(
    src: &[u8],
    pos: &mut usize,
    consumed: &mut u32,
    bits: &mut u64,
    htable: &FastHuffTable,
    pred_up1: &mut [i32; 2],
    pred_up2: &mut [i32; 2],
    parity: usize,
    random: &mut u32,
    curve: &C,
    dst: &mut [u16],
) {
    let (mut p, mut c, mut b) = (*pos, *consumed, *bits);
    let mut rand = *random;

    match &htable.lookup {
        FastLookup::PairPrefix(table) => {
            #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
            if nefkon_apple::decode_nef_row_pair_prefix(
                src,
                &mut p,
                &mut c,
                &mut b,
                table,
                &htable.direct,
                htable.direct_mask,
                htable.prefix_shift,
                &mut pred_up1[parity],
                &mut pred_up2[parity],
                &mut rand,
                curve.max_i32(),
                curve.dither_pairs(),
                dst,
            ) {
                *pos = p;
                *consumed = c;
                *bits = b;
                *random = rand;
                return;
            }
            let decode_one_pair = |p: &mut usize, c: &mut u32, b: &mut u64| -> (i32, i32) {
                refill57(src, p, c, b);
                let w = *b;
                let entry = table[(w >> (64 - PAIR_BITS)) as usize];
                let total = entry & 0x3f;
                if total != 0 {
                    *b = w << total;
                    *c += total;
                    unpack_pair_prefix(w, entry)
                } else {
                    decode_pair_direct_cold(src, p, c, b, htable)
                }
            };

            let (d0, d1) = decode_one_pair(&mut p, &mut c, &mut b);
            pred_up1[parity] = pred_up1[parity].wrapping_add(d0);
            pred_up2[parity] = pred_up2[parity].wrapping_add(d1);
            let mut pred_left1 = pred_up1[parity];
            let mut pred_left2 = pred_up2[parity];
            dst[0] = curve.map(pred_left1, &mut rand);
            dst[1] = curve.map(pred_left2, &mut rand);

            // Process 4 pixels (2 pairs) per unconditional branchless refill:
            // max 2 * 28 = 56 bits <= 57 guaranteed valid bits after refill57.
            let (quads, rem) = dst[2..].as_chunks_mut::<4>();
            for quad in quads {
                refill57(src, &mut p, &mut c, &mut b);
                let wa = b;
                let ea = table[(wa >> (64 - PAIR_BITS)) as usize];
                let ta = ea & 0x3f;
                let (d0, d1, d2, d3) = if ta != 0 {
                    let wb = wa << ta;
                    let eb = table[(wb >> (64 - PAIR_BITS)) as usize];
                    let tb = eb & 0x3f;
                    if tb != 0 {
                        b = wb << tb;
                        c += ta + tb;
                        let (a0, a1) = unpack_pair_prefix(wa, ea);
                        let (b0, b1) = unpack_pair_prefix(wb, eb);
                        (a0, a1, b0, b1)
                    } else {
                        b = wb;
                        c += ta;
                        let (a0, a1) = unpack_pair_prefix(wa, ea);
                        let (b0, b1) = decode_pair_direct_cold(src, &mut p, &mut c, &mut b, htable);
                        (a0, a1, b0, b1)
                    }
                } else {
                    let (a0, a1) = decode_pair_direct_cold(src, &mut p, &mut c, &mut b, htable);
                    let (b0, b1) = decode_one_pair(&mut p, &mut c, &mut b);
                    (a0, a1, b0, b1)
                };
                pred_left1 = pred_left1.wrapping_add(d0);
                pred_left2 = pred_left2.wrapping_add(d1);
                quad[0] = curve.map(pred_left1, &mut rand);
                quad[1] = curve.map(pred_left2, &mut rand);
                pred_left1 = pred_left1.wrapping_add(d2);
                pred_left2 = pred_left2.wrapping_add(d3);
                quad[2] = curve.map(pred_left1, &mut rand);
                quad[3] = curve.map(pred_left2, &mut rand);
            }
            if rem.len() == 2 {
                let (d0, d1) = decode_one_pair(&mut p, &mut c, &mut b);
                pred_left1 = pred_left1.wrapping_add(d0);
                pred_left2 = pred_left2.wrapping_add(d1);
                rem[0] = curve.map(pred_left1, &mut rand);
                rem[1] = curve.map(pred_left2, &mut rand);
            }
        }
        FastLookup::Single(single) => {
            let decode_pair = |p: &mut usize, c: &mut u32, b: &mut u64| -> (i32, i32) {
                if *c >= 36 {
                    refill57(src, p, c, b);
                }
                let e0 = single[(*b >> (64 - SINGLE_BITS)) as usize];
                let t0 = (e0 & 0xff) as u32;
                let d0 = if t0 != 0 {
                    *b <<= t0;
                    *c += t0;
                    e0 >> 8
                } else {
                    refill57(src, p, c, b);
                    let (t, d) = htable.decode_direct_cold(*b);
                    *b <<= t;
                    *c += t;
                    d
                };
                let e1 = single[(*b >> (64 - SINGLE_BITS)) as usize];
                let t1 = (e1 & 0xff) as u32;
                let d1 = if t1 != 0 {
                    *b <<= t1;
                    *c += t1;
                    e1 >> 8
                } else {
                    refill57(src, p, c, b);
                    let (t, d) = htable.decode_direct_cold(*b);
                    *b <<= t;
                    *c += t;
                    d
                };
                (d0, d1)
            };

            let (d0, d1) = decode_pair(&mut p, &mut c, &mut b);
            pred_up1[parity] = pred_up1[parity].wrapping_add(d0);
            pred_up2[parity] = pred_up2[parity].wrapping_add(d1);
            let mut pred_left1 = pred_up1[parity];
            let mut pred_left2 = pred_up2[parity];
            dst[0] = curve.map(pred_left1, &mut rand);
            dst[1] = curve.map(pred_left2, &mut rand);

            for pair in dst[2..].as_chunks_mut::<2>().0 {
                let (d0, d1) = decode_pair(&mut p, &mut c, &mut b);
                pred_left1 = pred_left1.wrapping_add(d0);
                pred_left2 = pred_left2.wrapping_add(d1);
                pair[0] = curve.map(pred_left1, &mut rand);
                pair[1] = curve.map(pred_left2, &mut rand);
            }
        }
    }

    *pos = p;
    *consumed = c;
    *bits = b;
    *random = rand;
}

#[allow(clippy::too_many_arguments)]
#[inline(never)]
fn decode_rows<C: PixelCurve>(
    src: &[u8],
    width: usize,
    height: usize,
    mut pred_up1: [i32; 2],
    mut pred_up2: [i32; 2],
    mut htable: &'static FastHuffTable,
    split: usize,
    split_table: Option<&'static FastHuffTable>,
    curve: &C,
    mut out: Vec<u16>,
) -> Result<Vec<u16>> {
    if width < 2 || !width.is_multiple_of(2) || width > MAX_DIM || height == 0 || height > MAX_DIM {
        return Err("invalid NEF sensor dimensions".into());
    }
    let total = width
        .checked_mul(height)
        .filter(|&n| n <= MAX_PIXELS)
        .ok_or("oversized NEF sensor dimensions")?;
    if src.len() < 4 {
        return Err("truncated compressed NEF strip".into());
    }
    out.clear();
    out.try_reserve_exact(total.saturating_sub(out.capacity()))
        .map_err(|_| "insufficient memory for NEF sensor buffer")?;

    let max_bits = src.len().saturating_mul(8).saturating_add(MAX_EOF_PAD_BITS);
    let mut pos = 0usize;
    let mut consumed = 0u32;
    let mut bits = load_be64(src, 0);
    let mut random = (bits >> 40) as u32;
    let mut row_buf = vec![0u16; width];

    for row in 0..height {
        if let Some(st) = split_table
            && row == split
        {
            htable = st;
        }
        decode_one_row(
            src,
            &mut pos,
            &mut consumed,
            &mut bits,
            htable,
            &mut pred_up1,
            &mut pred_up2,
            row & 1,
            &mut random,
            curve,
            &mut row_buf,
        );
        if pos.saturating_mul(8).saturating_add(consumed as usize) > max_bits {
            return Err("truncated compressed NEF bitstream".into());
        }
        out.extend_from_slice(&row_buf);
    }
    Ok(out)
}

#[allow(clippy::too_many_arguments)]
#[inline(never)]
fn decode_rows_streaming_preview<C: PixelCurve>(
    src: &[u8],
    width: usize,
    height: usize,
    mut pred_up1: [i32; 2],
    mut pred_up2: [i32; 2],
    mut htable: &'static FastHuffTable,
    split: usize,
    split_table: Option<&'static FastHuffTable>,
    curve: &C,
    pipeline: crate::render::StreamingPreview,
) -> Result<(crate::render::LinearRgb, [u32; 2])> {
    if width < 2
        || !width.is_multiple_of(2)
        || width > MAX_DIM
        || height == 0
        || height > MAX_DIM
        || width.checked_mul(height).is_none_or(|n| n > MAX_PIXELS)
    {
        return Err("invalid NEF sensor dimensions".into());
    }
    if src.len() < 4 {
        return Err("truncated compressed NEF strip".into());
    }
    let out_w = pipeline.out_w;
    let out_h = pipeline.out_h;
    let total_out = out_w
        .checked_mul(out_h)
        .filter(|&n| n != 0 && n <= MAX_PIXELS)
        .ok_or("invalid NEF preview dimensions")?;
    const BAND_OUT: usize = 16;
    const SLABS: usize = 8;
    let total_bands = out_h.div_ceil(BAND_OUT);
    // Compute the real row extent for each emitted band, including the
    // demosaic halo and sensor clipping. `BAND_OUT * step + 8` badly
    // overestimates tiny previews (edge=1 can request gigabytes of unused rows).
    let mut max_band_rows = 0usize;
    let mut previous = None;
    for band in 0..total_bands {
        let y0 = band * BAND_OUT;
        let y1 = (y0 + BAND_OUT).min(out_h);
        let (start, end) = pipeline.sensor_row_range(y0, y1);
        if start >= end || end > height || previous.is_some_and(|(ps, pe)| start < ps || end < pe) {
            return Err("invalid NEF preview band bounds".into());
        }
        max_band_rows = max_band_rows.max(end - start);
        previous = Some((start, end));
    }
    // A producer called from a Rayon task must not block every Rayon worker
    // waiting for a free slab whose consumer is queued on the same pool.
    // Such nested calls develop bands synchronously with two reusable slabs.
    let inline = rayon::current_thread_index().is_some();
    let slabs = (if inline { 2 } else { SLABS }).min(total_bands);
    let slab_len = max_band_rows
        .checked_mul(width)
        .filter(|&n| n <= MAX_PIXELS)
        .ok_or("oversized NEF band")?;
    let mut preview = crate::render::take_preview_buf(total_out)?;
    let (free_tx, free_rx) = std::sync::mpsc::sync_channel::<Vec<u16>>(slabs);
    for _ in 0..slabs {
        let slab = take_slab(slab_len)?;
        let _ = free_tx.send(slab);
    }

    let max_bits = src.len().saturating_mul(8).saturating_add(MAX_EOF_PAD_BITS);
    let mut pos = 0usize;
    let mut consumed = 0u32;
    let mut bits = load_be64(src, 0);
    let mut random = (bits >> 40) as u32;
    let mut scratch_row = vec![0u16; width];
    let mut truncated = false;

    let mut band_idx = 0usize;
    let mut dst_iter = preview.chunks_mut(BAND_OUT * out_w);
    let mut cur_range = if total_bands > 0 {
        Some(pipeline.sensor_row_range(0, BAND_OUT.min(out_h)))
    } else {
        None
    };
    let mut cur_slab = free_rx.recv().unwrap();
    let mut cur_rows = 0usize;
    let mut cur_base_sy = cur_range.map_or(0, |(s, _)| s);

    rayon::in_place_scope(|scope| {
        let pipe = &pipeline;
        for row in 0..height {
            if let Some(st) = split_table
                && row == split
            {
                htable = st;
            }
            let keep = cur_range.is_some_and(|(s, e)| row >= s && row < e);
            if keep {
                let offset = cur_rows * width;
                decode_one_row(
                    src,
                    &mut pos,
                    &mut consumed,
                    &mut bits,
                    htable,
                    &mut pred_up1,
                    &mut pred_up2,
                    row & 1,
                    &mut random,
                    curve,
                    &mut cur_slab[offset..offset + width],
                );
                cur_rows += 1;
            } else {
                decode_one_row(
                    src,
                    &mut pos,
                    &mut consumed,
                    &mut bits,
                    htable,
                    &mut pred_up1,
                    &mut pred_up2,
                    row & 1,
                    &mut random,
                    curve,
                    &mut scratch_row,
                );
            }
            if pos.saturating_mul(8).saturating_add(consumed as usize) > max_bits {
                truncated = true;
                break;
            }
            while let Some((_, sy_end)) = cur_range
                && row + 1 >= sy_end
            {
                let out_y0 = band_idx * BAND_OUT;
                let out_y1 = (out_y0 + BAND_OUT).min(out_h);
                let dst_band = dst_iter.next().unwrap();
                let next_band = band_idx + 1;
                let next_range = if next_band < total_bands {
                    let ny0 = next_band * BAND_OUT;
                    let ny1 = (ny0 + BAND_OUT).min(out_h);
                    Some(pipe.sensor_row_range(ny0, ny1))
                } else {
                    None
                };
                let mut next_slab = if next_range.is_some() {
                    free_rx.recv().unwrap()
                } else {
                    Vec::new()
                };
                let next_base = next_range.map_or(0, |(s, _)| s);
                let mut next_rows = 0usize;
                if let Some((ns, _)) = next_range
                    && ns <= row
                {
                    let overlap_rows = (row + 1) - ns;
                    let overlap_start = (ns - cur_base_sy) * width;
                    let overlap_len = overlap_rows * width;
                    next_slab[..overlap_len]
                        .copy_from_slice(&cur_slab[overlap_start..overlap_start + overlap_len]);
                    next_rows = overlap_rows;
                }
                let finished_slab = std::mem::replace(&mut cur_slab, next_slab);
                let finished_base = cur_base_sy;
                let tx = free_tx.clone();
                if inline {
                    pipe.develop_band(&finished_slab, finished_base, out_y0, out_y1, dst_band);
                    let _ = tx.send(finished_slab);
                } else {
                    scope.spawn(move |_| {
                        pipe.develop_band(&finished_slab, finished_base, out_y0, out_y1, dst_band);
                        let _ = tx.send(finished_slab);
                    });
                }
                band_idx = next_band;
                cur_range = next_range;
                cur_base_sy = next_base;
                cur_rows = next_rows;
            }
        }
    });
    return_slab(cur_slab);
    drop(free_tx);
    while let Ok(slab) = free_rx.recv() {
        return_slab(slab);
    }

    if truncated {
        return Err("truncated compressed NEF bitstream".into());
    }
    if band_idx != total_bands {
        // Recycled preview buffers are not guaranteed zeroed; never publish
        // stale/unfilled pixels if malformed metadata results in missing bands.
        return Err("incomplete NEF preview bands".into());
    }
    pipeline.finish(preview)
}

fn read_u16(endian: Endian, buf: &[u8], pos: usize) -> Option<u16> {
    let bytes: [u8; 2] = buf.get(pos..pos.checked_add(2)?)?.try_into().ok()?;
    Some(match endian {
        Endian::Big => u16::from_be_bytes(bytes),
        Endian::Little => u16::from_le_bytes(bytes),
    })
}

struct ParsedStrip {
    pred_up1: [i32; 2],
    pred_up2: [i32; 2],
    htable: &'static FastHuffTable,
    split: usize,
    split_table: Option<&'static FastHuffTable>,
    curve: StripCurve,
}

enum StripCurve {
    Identity(IdentityCurve),
    Dither(DitherCurve),
}

impl StripCurve {
    fn max_output(&self) -> u16 {
        match self {
            Self::Identity(c) => c.max_output(),
            Self::Dither(c) => c.max_output(),
        }
    }
}

fn parse_strip_params(
    meta: &[u8],
    endian: Endian,
    width: usize,
    height: usize,
    bps: usize,
) -> Result<ParsedStrip> {
    if width < 2
        || !width.is_multiple_of(2)
        || width > MAX_DIM
        || height == 0
        || height > MAX_DIM
        || width.checked_mul(height).is_none_or(|n| n > MAX_PIXELS)
        || !matches!(bps, 12 | 14)
    {
        return Err("invalid NEF dimensions or bit depth".into());
    }
    let v0 = *meta.first().ok_or("truncated NEF metadata")?;
    let v1 = *meta.get(1).ok_or("truncated NEF metadata")?;
    let mut off = 2usize;
    let mut huff_select = 0usize;
    if v0 == 73 || v1 == 88 {
        off = off
            .checked_add(2110)
            .filter(|&o| o <= meta.len())
            .ok_or("truncated NEF metadata")?;
    }
    if v0 == 70 {
        huff_select = 2;
    }
    if bps == 14 {
        huff_select += 3;
    }

    let pred_up1 = [
        i32::from(read_u16(endian, meta, off).ok_or("truncated NEF predictors")?),
        i32::from(read_u16(endian, meta, off + 2).ok_or("truncated NEF predictors")?),
    ];
    let pred_up2 = [
        i32::from(read_u16(endian, meta, off + 4).ok_or("truncated NEF predictors")?),
        i32::from(read_u16(endian, meta, off + 6).ok_or("truncated NEF predictors")?),
    ];
    off += 8;

    let real_bps = if v0 == 68 && v1 == 64 {
        bps as u32 - 2
    } else {
        bps as u32
    };
    let mut max = 1usize << real_bps;
    let csize = usize::from(read_u16(endian, meta, off).ok_or("truncated NEF curve header")?);
    off += 2;
    let mut split = 0usize;
    let step = if csize > 1 { max / (csize - 1) } else { 0 };
    let all_tables = tables();
    let htable = &all_tables[huff_select];
    let max_i32 = (1i32 << real_bps) - 1;

    let is_identity =
        !(v0 == 68 && (v1 == 32 || v1 == 64) && step > 0) && !(v0 != 70 && csize <= 0x4001);

    if is_identity {
        return Ok(ParsedStrip {
            pred_up1,
            pred_up2,
            htable,
            split: 0,
            split_table: None,
            curve: StripCurve::Identity(IdentityCurve::new(max_i32)),
        });
    }

    let mut points = vec![0u16; 1 << 16];
    for (i, slot) in points.iter_mut().enumerate() {
        *slot = i as u16;
    }
    if v0 == 68 && (v1 == 32 || v1 == 64) && step > 0 {
        if (csize - 1)
            .checked_mul(step)
            .is_none_or(|last| last >= points.len())
        {
            return Err("invalid NEF curve table stride".into());
        }
        for i in 0..csize {
            points[i * step] = read_u16(endian, meta, off).ok_or("truncated NEF curve points")?;
            off += 2;
        }
        for i in 0..max {
            let b_scale = i % step;
            let a_pos = i - b_scale;
            let b_pos = a_pos + step;
            let a_scale = step - b_scale;
            points[i] = ((a_scale * usize::from(points[a_pos])
                + b_scale * usize::from(points[b_pos]))
                / step) as u16;
        }
        split = usize::from(read_u16(endian, meta, 562).ok_or("truncated NEF split row")?);
    } else if v0 != 70 && csize <= 0x4001 {
        for slot in &mut points[..csize] {
            *slot = read_u16(endian, meta, off).ok_or("truncated NEF curve points")?;
            off += 2;
        }
        max = csize;
    }
    if max <= max_i32 as usize {
        return Err("truncated NEF linearization table".into());
    }
    let curve = DitherCurve::new(&points[..max], max_i32)?;
    let split_table = if split > 0 {
        Some(
            all_tables
                .get(huff_select + 1)
                .ok_or("invalid NEF split Huffman table")?,
        )
    } else {
        None
    };
    Ok(ParsedStrip {
        pred_up1,
        pred_up2,
        htable,
        split,
        split_table,
        curve: StripCurve::Dither(curve),
    })
}

fn decode_compressed_strip(
    src: &[u8],
    meta: &[u8],
    endian: Endian,
    width: usize,
    height: usize,
    bps: usize,
    out: Vec<u16>,
) -> Result<Vec<u16>> {
    let params = parse_strip_params(meta, endian, width, height, bps)?;
    match &params.curve {
        StripCurve::Identity(curve) => decode_rows(
            src,
            width,
            height,
            params.pred_up1,
            params.pred_up2,
            params.htable,
            params.split,
            params.split_table,
            curve,
            out,
        ),
        StripCurve::Dither(curve) => decode_rows(
            src,
            width,
            height,
            params.pred_up1,
            params.pred_up2,
            params.htable,
            params.split,
            params.split_table,
            curve,
            out,
        ),
    }
}

fn is_uncompressed(
    width: usize,
    height: usize,
    bps: usize,
    compression: usize,
    size: usize,
) -> bool {
    let req_pixels = width.saturating_mul(height);
    let req_input_bytes = req_pixels.saturating_mul(bps).div_ceil(8);
    if compression == 1 || size == req_pixels.saturating_mul(bps) / 8 {
        return true;
    }
    if size >= req_input_bytes && height > 0 {
        let total_padding = size - req_input_bytes;
        if total_padding.is_multiple_of(height) && total_padding / height < 16 {
            return true;
        }
    }
    false
}

struct PreparedNef<'a> {
    raw: RawImage,
    buf: &'a [u8],
    meta: Vec<u8>,
    endian: Endian,
    width: usize,
    height: usize,
    bps: usize,
    needs_blackareas: bool,
}

fn prepare_nef<'a>(
    source: &'a RawSource,
    tiff: &GenericTiffReader,
) -> Result<Option<PreparedNef<'a>>> {
    let Some(raw_ifd) = tiff
        .find_first_ifd_with_tag(TiffCommonTag::CFAPattern)
        .or_else(|| tiff.find_ifd_with_new_subfile_type(0))
    else {
        return Ok(None);
    };
    let Some(width) = raw_ifd
        .get_entry(TiffCommonTag::ImageWidth)
        .and_then(|e| e.get_usize(0).ok().flatten())
    else {
        return Ok(None);
    };
    let Some(height) = raw_ifd
        .get_entry(TiffCommonTag::ImageLength)
        .and_then(|e| e.get_usize(0).ok().flatten())
    else {
        return Ok(None);
    };
    let Some(bps_entry) = raw_ifd.get_entry(TiffCommonTag::BitsPerSample) else {
        return Ok(None);
    };
    let cpp = bps_entry.value.count();
    let Some(bps) = bps_entry.get_usize(0).ok().flatten() else {
        return Ok(None);
    };
    let Some(compression) = raw_ifd
        .get_entry(TiffCommonTag::Compression)
        .and_then(|e| e.get_usize(0).ok().flatten())
    else {
        return Ok(None);
    };
    if compression != 34713 || cpp != 1 || !matches!(bps, 12 | 14) {
        return Ok(None);
    }
    let Some(exif) = tiff.find_first_ifd_with_tag(ExifTag::MakerNotes) else {
        return Ok(None);
    };
    let Some(makernote) = exif.parse_makernote(&mut source.reader(), OffsetMode::Absolute, &[])?
    else {
        return Ok(None);
    };
    if tiff.little_endian() != (makernote.endian == Endian::Little) {
        return Ok(None);
    }
    let nef_compression = if let Some(z_mn) = makernote.get_entry(NikonMakernote::Makernotes0x51) {
        let data = z_mn.get_data();
        if data.len() < 12 {
            return Ok(None);
        }
        Some(LEu16(data, 10))
    } else {
        makernote
            .get_entry(NikonMakernote::NefCompression)
            .map(|e| e.force_u16(0))
    };
    // High Efficiency / High Efficiency* are unsupported; let rawler emit its exact error.
    if matches!(nef_compression, Some(13 | 14)) {
        return Ok(None);
    }
    let Some(offset) = raw_ifd
        .get_entry(TiffCommonTag::StripOffsets)
        .and_then(|e| e.get_usize(0).ok().flatten())
    else {
        return Ok(None);
    };
    let Some(first_size) = raw_ifd
        .get_entry(TiffCommonTag::StripByteCounts)
        .and_then(|e| e.get_usize(0).ok().flatten())
    else {
        return Ok(None);
    };
    let rows_per_strip = raw_ifd
        .get_entry(TiffCommonTag::RowsPerStrip)
        .and_then(|e| e.get_usize(0).ok().flatten())
        .unwrap_or(height);
    if is_uncompressed(width, height, bps, compression, first_size)
        || first_size == width.saturating_mul(height).saturating_mul(3)
    {
        return Ok(None);
    }
    let total_size = if rows_per_strip == height {
        first_size as u64
    } else {
        match (
            raw_ifd
                .get_entry(TiffCommonTag::StripOffsets)
                .map(|e| &e.value),
            raw_ifd
                .get_entry(TiffCommonTag::StripByteCounts)
                .map(|e| &e.value),
        ) {
            (Some(Value::Long(offsets)), Some(Value::Long(counts)))
                if !offsets.is_empty() && offsets.len() == counts.len() =>
            {
                let mut cursor = u64::from(offsets[0]);
                let mut total = 0u64;
                for (&strip_off, &strip_len) in offsets.iter().zip(counts) {
                    if u64::from(strip_off) != cursor {
                        return Ok(None);
                    }
                    let len = u64::from(strip_len);
                    cursor = cursor
                        .checked_add(len)
                        .ok_or("NEF multi-strip offset overflow")?;
                    total = total
                        .checked_add(len)
                        .ok_or("NEF multi-strip byte count overflow")?;
                }
                total
            }
            _ => return Ok(None),
        }
    };
    let file_len = source.buf().len() as u64;
    if total_size == 0
        || (offset as u64)
            .checked_add(total_size)
            .is_none_or(|end| end > file_len)
    {
        return Err("truncated or invalid NEF compressed strip bounds".into());
    }
    if width > MAX_DIM
        || height > MAX_DIM
        || width.checked_mul(height).is_none_or(|n| n > MAX_PIXELS)
    {
        return Err("oversized or invalid NEF sensor dimensions".into());
    }
    let Some(meta) = makernote
        .get_entry(TiffCommonTag::NefMeta2)
        .or_else(|| makernote.get_entry(TiffCommonTag::NefMeta1))
    else {
        return Ok(None);
    };
    let decoder = rawler::get_decoder(source)?;
    let raw = decoder.raw_image(source, &Default::default(), true)?;
    if raw.camera.model == "NIKON D100"
        || raw.camera.find_hint("coolpixsplit")
        || raw.camera.find_hint("msb32")
        || raw.camera.find_hint("unpacked")
        || raw.width != width
        || raw.height != height
        || raw.cpp != 1
    {
        return Ok(None);
    }
    let has_mn_black = makernote.get_entry(NikonMakernote::BlackLevel).is_some();
    let needs_blackareas = !raw.blackareas.is_empty()
        && raw.camera.make_blacklevel(raw.cpp).is_none()
        && (raw.camera.find_hint("invalid_blacklevel") || !has_mn_black);
    let buf = source.subview(offset as u64, total_size)?;
    Ok(Some(PreparedNef {
        raw,
        buf,
        meta: meta.get_data().to_vec(),
        endian: makernote.endian,
        width,
        height,
        bps,
        needs_blackareas,
    }))
}

/// Fast path for compressed Nikon NEF files. Returns `Ok(None)` to signal
/// fallback to rawler's full decoder for NRW, uncompressed, or special models.
pub(super) fn try_decode(source: &RawSource, tiff: &GenericTiffReader) -> Result<Option<RawImage>> {
    let Some(mut prep) = prepare_nef(source, tiff)? else {
        return Ok(None);
    };
    let existing = match std::mem::replace(&mut prep.raw.data, RawImageData::Integer(Vec::new())) {
        RawImageData::Integer(v) => v,
        RawImageData::Float(_) => return Ok(None),
    };
    let pixels = decode_compressed_strip(
        prep.buf,
        &prep.meta,
        prep.endian,
        prep.width,
        prep.height,
        prep.bps,
        existing,
    )?;
    if prep.needs_blackareas
        && let Some(bl) = RawImage::calc_black_levels(
            &prep.raw.camera.cfa,
            &prep.raw.blackareas,
            prep.raw.width,
            prep.raw.height,
            &pixels,
        )
    {
        prep.raw.blacklevel = bl;
    }
    prep.raw.data = RawImageData::Integer(pixels);
    Ok(Some(prep.raw))
}

/// Pipelined streaming preview for compressed Nikon NEFs: overlaps sparse PPG
/// demosaicing on Rayon worker cores directly behind Huffman decoding in small
/// L2-resident row slabs, eliminating the full 40–90 MB sensor allocation.
pub(super) fn try_prepare_preview(
    source: &RawSource,
    tiff: &GenericTiffReader,
    orientation: Option<rawler::Orientation>,
    edge: u32,
) -> Result<Option<(crate::render::LinearRgb, String, [u32; 2])>> {
    let Some(mut prep) = prepare_nef(source, tiff)? else {
        return Ok(None);
    };
    if prep.needs_blackareas {
        return Ok(None);
    }
    if let Some(tag) = orientation {
        prep.raw.orientation = tag;
    }
    let params = parse_strip_params(&prep.meta, prep.endian, prep.width, prep.height, prep.bps)?;
    let Some(pipeline) =
        crate::render::StreamingPreview::new(&prep.raw, edge, params.curve.max_output())
    else {
        return Ok(None);
    };
    let info = format!(
        "{}   {} × {}   {} bit",
        prep.raw.clean_model, prep.raw.width, prep.raw.height, prep.bps
    );
    let (rgb, dimensions) = match &params.curve {
        StripCurve::Identity(curve) => decode_rows_streaming_preview(
            prep.buf,
            prep.width,
            prep.height,
            params.pred_up1,
            params.pred_up2,
            params.htable,
            params.split,
            params.split_table,
            curve,
            pipeline,
        )?,
        StripCurve::Dither(curve) => decode_rows_streaming_preview(
            prep.buf,
            prep.width,
            prep.height,
            params.pred_up1,
            params.pred_up2,
            params.htable,
            params.split,
            params.split_table,
            curve,
            pipeline,
        )?,
    };
    Ok(Some((rgb, info, dimensions)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    #[ignore = "requires public compressed NEF in NEFKON_BENCH_NEF"]
    fn audit_tiny_nef_streaming_bands_match_reference() -> Result<()> {
        let path = std::env::var_os("NEFKON_BENCH_NEF")
            .map(std::path::PathBuf::from)
            .ok_or("set NEFKON_BENCH_NEF")?;
        let digest = crate::decode::file_digest(&path)?;
        for edge in [1, 2, 7, 16] {
            let source = RawSource::new(&path)?;
            let tiff = GenericTiffReader::new(&mut source.reader(), 0, 0, None, &[])?;
            let orientation = crate::decode::tiff_orientation(&tiff)?;
            let mut prep = prepare_nef(&source, &tiff)?.ok_or("fixture not compressed NEF")?;
            if let Some(tag) = orientation {
                prep.raw.orientation = tag;
            }
            let params =
                parse_strip_params(&prep.meta, prep.endian, prep.width, prep.height, prep.bps)?;
            let pipe =
                crate::render::StreamingPreview::new(&prep.raw, edge, params.curve.max_output())
                    .ok_or("streaming unavailable")?;
            let exact = (0..pipe.out_h.div_ceil(16))
                .map(|i| {
                    let (a, b) = pipe.sensor_row_range(i * 16, ((i + 1) * 16).min(pipe.out_h));
                    b - a
                })
                .max()
                .unwrap();
            let old = 16 * pipe.step + 8;
            assert!(exact < old);
            if edge == 1 {
                assert!(
                    exact <= 7,
                    "one-row preview needs only demosaic halo, got {exact}"
                );
            }
            println!(
                "edge={edge} exact max slab rows={exact} old rows={old} width={}",
                prep.width
            );
            let (linear, _, _) = try_prepare_preview(&source, &tiff, orientation, edge)?
                .ok_or("tiny streaming preview unavailable")?;
            let (reference, _) =
                crate::render::develop_owned(crate::decode::sensor(&path)?, Some(edge))?;
            assert_eq!(linear.render(0.)?, reference.render(0.)?, "edge {edge}");
        }
        assert_eq!(crate::decode::file_digest(&path)?, digest);
        Ok(())
    }

    #[test]
    #[ignore = "requires public compressed NEF in NEFKON_BENCH_NEF"]
    fn audit_streaming_preview_inside_one_and_two_worker_pools() -> Result<()> {
        let path = std::env::var_os("NEFKON_BENCH_NEF")
            .map(std::path::PathBuf::from)
            .ok_or("set NEFKON_BENCH_NEF")?;
        fn preview(path: &Path) -> Result<crate::Rgb16> {
            let source = RawSource::new(path)?;
            let tiff = GenericTiffReader::new(&mut source.reader(), 0, 0, None, &[])?;
            let orient = crate::decode::tiff_orientation(&tiff)?;
            let (linear, _, _) = try_prepare_preview(&source, &tiff, orient, 2048)?
                .ok_or("fixture does not support streaming")?;
            linear.render(0.)
        }
        let digest = crate::decode::file_digest(&path)?;
        let expected = preview(&path)?;
        for threads in [1, 2] {
            let pool = rayon::ThreadPoolBuilder::new()
                .num_threads(threads)
                .build()?;
            let (left, right) = pool.install(|| rayon::join(|| preview(&path), || preview(&path)));
            assert_eq!(
                left?, expected,
                "nested decode failed with {threads} worker(s)"
            );
            assert_eq!(
                right?, expected,
                "concurrent nested decode failed with {threads} worker(s)"
            );
        }
        assert_eq!(crate::decode::file_digest(&path)?, digest);
        Ok(())
    }

    #[test]
    fn fast_huff_tables_build_all_six_variants() {
        let all = tables();
        assert_eq!(all.len(), 6);
        for (idx, t) in all.iter().enumerate() {
            let nbits = 64 - t.prefix_shift;
            assert!((7..=11).contains(&nbits), "tree {idx}");
            assert_eq!(t.direct.len(), 1usize << nbits);
            assert!(
                t.direct.iter().all(|e| (e.meta & 0xff) != 0),
                "tree {idx} has incomplete code slot"
            );
            match &t.lookup {
                FastLookup::PairPrefix(pair_prefix) => {
                    assert!(
                        pair_prefix.iter().any(|&v| (v & 0x3f) != 0),
                        "tree {idx} expected prefix-pair hits"
                    );
                }
                FastLookup::Single(single_cache) => {
                    assert!(
                        single_cache.iter().any(|&v| v != 0),
                        "tree {idx} expected single hits"
                    );
                }
            }
        }
    }

    #[test]
    fn identity_dither_matches_table_dither_across_full_range() {
        for bits in [12u32, 14] {
            let max = 1usize << bits;
            let points: Vec<u16> = (0..max).map(|i| i as u16).collect();
            let table = DitherCurve::new(&points, (max - 1) as i32).unwrap();
            let fast = IdentityCurve::new((max - 1) as i32);
            let mut r1 = 0x123456u32;
            let mut r2 = r1;
            for v in -5..=(max as i32 + 5) {
                assert_eq!(
                    fast.map(v, &mut r1),
                    table.map(v, &mut r2),
                    "bits={bits} v={v}"
                );
                assert_eq!(r1, r2);
            }
        }
    }

    #[test]
    fn rejects_corrupt_dimensions_curves_and_truncated_bitstreams() {
        // Non-monotonic curve and underflowing steep step must return Err, never panic.
        assert!(DitherCurve::new(&[0, 100, 50, 200], 3).is_err());
        assert!(DitherCurve::new(&[0, 1, 100, 200], 3).is_err());
        assert!(DitherCurve::new(&[0, 1], 3).is_err());

        // Minimal lossless 12-bit NEF metadata (v0=70, v1=0, 4 predictors=0, csize=0).
        let mut meta = vec![70u8, 0];
        meta.extend_from_slice(&[0u8; 10]);

        // Abnormal dimensions, odd width, zero height, and overflow / oversized limits.
        for (w, h, bps) in [
            (0, 10, 12),
            (3, 10, 12),
            (10, 0, 12),
            (MAX_DIM + 2, 2, 12),
            (2, MAX_DIM + 1, 12),
            (usize::MAX, 2, 12),
            (32_768, 16_384, 12), // 536 MP > MAX_PIXELS
            (16, 16, 16),
        ] {
            assert!(
                decode_compressed_strip(&[0u8; 64], &meta, Endian::Little, w, h, bps, Vec::new())
                    .is_err(),
                "expected error for {w}x{h} bps={bps}"
            );
        }

        // Truncated metadata and empty/short compressed strips must error cleanly.
        assert!(
            decode_compressed_strip(
                &[0u8; 64],
                &meta[..4],
                Endian::Little,
                16,
                16,
                12,
                Vec::new()
            )
            .is_err()
        );
        assert!(
            decode_compressed_strip(&[0u8; 2], &meta, Endian::Little, 16, 16, 12, Vec::new())
                .is_err()
        );
        // 1000x1000 pixels cannot fit into 16 bytes of Huffman data -> must detect EOF truncation.
        assert!(
            decode_compressed_strip(
                &[0xFFu8; 16],
                &meta,
                Endian::Little,
                1000,
                1000,
                12,
                Vec::new()
            )
            .is_err()
        );
        // Metadata claiming v0=73 (needs +2110 bytes) with short buffer must error.
        let mut short_v73 = vec![73u8, 0];
        short_v73.extend_from_slice(&[0u8; 100]);
        assert!(
            decode_compressed_strip(
                &[0u8; 64],
                &short_v73,
                Endian::Little,
                16,
                16,
                12,
                Vec::new()
            )
            .is_err()
        );
    }

    #[test]
    #[ignore = "profiling breakdown for NEF decode phases"]
    fn profile_nef_subphases() -> Result<()> {
        use std::time::Instant;
        let path = std::env::var_os("NEFKON_BENCH_NEF")
            .map(std::path::PathBuf::from)
            .ok_or("set NEFKON_BENCH_NEF")?;
        // Warm up once.
        let _ = crate::decode::prepare_preview(&path, 2048)?;
        for round in 0..5 {
            let t0 = Instant::now();
            let source = RawSource::new(&path)?;
            let t1 = Instant::now();
            let tiff = GenericTiffReader::new(&mut source.reader(), 0, 0, None, &[])?;
            let orient = crate::decode::tiff_orientation(&tiff)?;
            let t2 = Instant::now();
            let prep = prepare_nef(&source, &tiff)?.ok_or("not compressed nef")?;
            let t3 = Instant::now();
            let params =
                parse_strip_params(&prep.meta, prep.endian, prep.width, prep.height, prep.bps)?;
            let is_id = matches!(params.curve, StripCurve::Identity(_));
            let t4 = Instant::now();
            let mut prep_mut = prep;
            if let Some(tag) = orient {
                prep_mut.raw.orientation = tag;
            }
            let pipe = crate::render::StreamingPreview::new(
                &prep_mut.raw,
                2048,
                params.curve.max_output(),
            )
            .ok_or("no streaming pipe")?;
            let res = match &params.curve {
                StripCurve::Identity(c) => decode_rows_streaming_preview(
                    prep_mut.buf,
                    prep_mut.width,
                    prep_mut.height,
                    params.pred_up1,
                    params.pred_up2,
                    params.htable,
                    params.split,
                    params.split_table,
                    c,
                    pipe,
                )?,
                StripCurve::Dither(c) => decode_rows_streaming_preview(
                    prep_mut.buf,
                    prep_mut.width,
                    prep_mut.height,
                    params.pred_up1,
                    params.pred_up2,
                    params.htable,
                    params.split,
                    params.split_table,
                    c,
                    pipe,
                )?,
            };
            let t5 = Instant::now();
            std::hint::black_box(res);
            println!(
                "round {round}: mmap={:.2}ms tiff={:.2}ms prepare_nef={:.2}ms params={:.2}ms stream_decode={:.2}ms total={:.2}ms (v0={} v1={} identity={} split={})",
                (t1 - t0).as_secs_f64() * 1000.,
                (t2 - t1).as_secs_f64() * 1000.,
                (t3 - t2).as_secs_f64() * 1000.,
                (t4 - t3).as_secs_f64() * 1000.,
                (t5 - t4).as_secs_f64() * 1000.,
                (t5 - t0).as_secs_f64() * 1000.,
                prep_mut.meta[0],
                prep_mut.meta[1],
                is_id,
                params.split,
            );
        }
        Ok(())
    }

    #[test]
    #[ignore = "requires local Nikon RAW fixtures in NEFKON_RAW_DIR"]
    fn fast_nef_matches_rawler_bit_for_bit() -> Result<()> {
        let dir = std::env::var_os("NEFKON_RAW_DIR").ok_or("set NEFKON_RAW_DIR")?;
        let mut tested = 0usize;
        for entry in std::fs::read_dir(dir)? {
            let path = entry?.path();
            if !path
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("nef"))
            {
                continue;
            }
            let Ok(reference) = rawler::decode_file(&path) else {
                continue;
            };
            let source = RawSource::new(&path)?;
            let tiff = GenericTiffReader::new(&mut source.reader(), 0, 0, None, &[])?;
            let Some(fast) = try_decode(&source, &tiff)? else {
                continue;
            };
            tested += 1;
            assert_eq!(fast.width, reference.width, "{path:?}");
            assert_eq!(fast.height, reference.height, "{path:?}");
            assert_eq!(fast.bps, reference.bps, "{path:?}");
            assert_eq!(fast.wb_coeffs[..3], reference.wb_coeffs[..3], "{path:?}");
            assert_eq!(
                fast.blacklevel.as_vec(),
                reference.blacklevel.as_vec(),
                "{path:?}"
            );
            assert_eq!(fast.whitelevel.0, reference.whitelevel.0, "{path:?}");
            assert_eq!(fast.active_area, reference.active_area, "{path:?}");
            assert_eq!(fast.crop_area, reference.crop_area, "{path:?}");
            let (RawImageData::Integer(a), RawImageData::Integer(b)) =
                (&fast.data, &reference.data)
            else {
                panic!("expected integer sensor data for {path:?}");
            };
            assert_eq!(a.len(), b.len(), "{path:?}");
            let diff = a.iter().zip(b).position(|(x, y)| x != y);
            assert_eq!(diff, None, "pixel mismatch in {path:?} at {diff:?}");
            println!(
                "bit-exact match: {} ({}x{})",
                Path::new(&path).display(),
                fast.width,
                fast.height
            );
            // Also verify pipelined streaming preview matches rawler + develop_owned bit-for-bit.
            if let Some((stream_prev, _, stream_dims)) =
                crate::decode::prepare_preview(&path, 2048)?
            {
                let mut ref_raw = reference;
                if let Some(tag) = crate::decode::tiff_orientation(&tiff)? {
                    ref_raw.orientation = tag;
                }
                let (ref_prev, ref_dims) = crate::render::develop_owned(ref_raw, Some(2048))?;
                assert_eq!(stream_dims, ref_dims, "stream dims {path:?}");
                assert_eq!(
                    stream_prev.dimensions(),
                    ref_prev.dimensions(),
                    "stream preview dims {path:?}"
                );
                let a = stream_prev.render(0.0)?;
                let b = ref_prev.render(0.0)?;
                assert_eq!(a.dimensions(), b.dimensions(), "oriented dims {path:?}");
                let diff = a.as_raw().iter().zip(b.as_raw()).position(|(x, y)| x != y);
                assert_eq!(
                    diff, None,
                    "stream preview pixel mismatch {path:?} at {diff:?}"
                );
            }
        }
        assert!(tested > 0, "no compressed NEF fixtures tested");
        Ok(())
    }

    #[test]
    fn rejects_empty_and_truncated_files_via_sensor_api() {
        let dir = tempfile::tempdir().unwrap();
        let empty = dir.path().join("empty.NEF");
        std::fs::write(&empty, b"").unwrap();
        assert!(crate::decode::sensor(&empty).is_err());
        assert!(crate::decode::preview(&empty).is_err());

        let garbage = dir.path().join("garbage.NEF");
        std::fs::write(&garbage, b"II*\0\x08\0\0\0\xFF\xFF\xFF\xFF").unwrap();
        assert!(crate::decode::sensor(&garbage).is_err());
    }

    #[test]
    #[ignore = "requires local Nikon RAW fixtures in NEFKON_RAW_DIR"]
    fn truncated_corrupt_and_concurrent_multi_resolution_nefs_stay_safe() -> Result<()> {
        let dir = std::env::var_os("NEFKON_RAW_DIR").ok_or("set NEFKON_RAW_DIR")?;
        let mut raws = Vec::new();
        for entry in std::fs::read_dir(&dir)? {
            let path = entry?.path();
            if crate::decode::is_raw(&path) && crate::decode::sensor(&path).is_ok() {
                raws.push(path);
            }
        }
        raws.sort();
        assert!(raws.len() >= 2, "expected multiple decodable RAWs");

        // 1. Truncation stress test on a real compressed NEF copy (never touch source).
        let source = raws
            .iter()
            .find(|p| {
                p.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.contains("5812"))
            })
            .unwrap_or(&raws[0]);
        let before_hash = crate::decode::file_digest(source)?;
        let bytes = std::fs::read(source)?;
        let tmp = tempfile::tempdir()?;
        for frac in [
            0usize,
            16,
            4096,
            bytes.len() / 4,
            bytes.len() / 2,
            bytes.len() - 4096,
            bytes.len() - 64,
        ] {
            let cut = tmp.path().join(format!("trunc_{frac}.NEF"));
            std::fs::write(&cut, &bytes[..frac])?;
            let res = crate::decode::sensor(&cut);
            assert!(
                res.is_err(),
                "truncated NEF ({frac}/{} bytes) must fail cleanly",
                bytes.len()
            );
        }

        // 2. Concurrent multi-threaded decode + preview/full develop across mixed resolutions & orientations.
        let baseline: Vec<_> = raws
            .iter()
            .map(|p| {
                let raw = crate::decode::sensor(p).unwrap();
                let (prev, dims) = crate::render::develop_owned(raw, Some(2048)).unwrap();
                let img = prev.render(0.0).unwrap();
                (p.clone(), dims, img.dimensions(), img.into_raw())
            })
            .collect();

        std::thread::scope(|s| {
            let mut handles = Vec::new();
            for round in 0..4 {
                for (path, dims, out_dims, expected_px) in &baseline {
                    let path = path.clone();
                    let dims = *dims;
                    let out_dims = *out_dims;
                    handles.push(s.spawn(move || {
                        let raw = crate::decode::sensor(&path).expect("concurrent decode");
                        let (prev, got_dims) =
                            crate::render::develop_owned(raw, Some(2048)).expect("concurrent dev");
                        assert_eq!(got_dims, dims, "round {round} {path:?}");
                        let img = prev.render(0.0).expect("concurrent render");
                        assert_eq!(img.dimensions(), out_dims, "round {round} {path:?}");
                        assert_eq!(
                            img.as_raw(),
                            expected_px.as_slice(),
                            "round {round} {path:?}"
                        );
                    }));
                }
            }
            for h in handles {
                h.join().expect("worker panicked");
            }
        });

        assert_eq!(crate::decode::file_digest(source)?, before_hash);
        Ok(())
    }
}
