use crate::AlignedRgb;
use std::{
    ffi::{c_char, c_void},
    ptr::NonNull,
    sync::Arc,
};

const SOURCE: &str = concat!(include_str!("preview.metal"), "\0");

unsafe extern "C" {
    fn nk_preview_warm(shader: *const c_char);
    fn nk_preview_new(shader: *const c_char, linear: *const f32, pixels: usize) -> *mut c_void;
    fn nk_preview_new_shared(
        shader: *const c_char,
        mtl_buf: *mut c_void,
        pixels: usize,
    ) -> *mut c_void;
    fn nk_preview_update(handle: *mut c_void, linear: *const f32, pixels: usize) -> bool;
    fn nk_preview_update_shared(handle: *mut c_void, mtl_buf: *mut c_void, pixels: usize) -> bool;
    fn nk_preview_render(
        handle: *mut c_void,
        table: *const u32,
        gains: *const f32,
        params: *const u32,
        counts: *mut u32,
    ) -> *const u8;
    fn nk_preview_drop(handle: *mut c_void);
}

/// Lives on the single viewer worker. Buffers can be reused across photos via `update`
/// or zero-copy page-aligned `update_aligned`.
pub struct MetalPreview {
    handle: NonNull<c_void>,
    size: [u32; 2],
    cached_cuts: Option<[f32; 256]>,
    // Pins any active `newBufferWithBytesNoCopy` backing allocation until Metal releases it.
    pinned: Option<Arc<AlignedRgb>>,
}

impl MetalPreview {
    pub fn warm_up() {
        // SAFETY: the static shader outlives the asynchronous compilation.
        unsafe {
            nk_preview_warm(SOURCE.as_ptr().cast());
        }
    }

    pub fn new(linear: &[[f32; 3]], size: [u32; 2]) -> Option<Self> {
        let [w, h] = size;
        if w == 0 || h == 0 || w.max(h) > 2048 || linear.len() != (w * h) as usize {
            return None;
        }
        // SAFETY: the shader is a static NUL-terminated string. The native
        // side validates and copies the RGB triples during this call, and
        // returns null on non-finite input or an unavailable Metal device.
        let raw =
            unsafe { nk_preview_new(SOURCE.as_ptr().cast(), linear.as_ptr().cast(), linear.len()) };
        Some(Self {
            handle: NonNull::new(raw)?,
            size,
            cached_cuts: None,
            pinned: None,
        })
    }

    /// Zero-copy creation directly binding an `MTLBuffer`-backed `AlignedRgb`.
    /// Validates finiteness across every SIMD lane and scalar tail before dispatch.
    pub fn new_aligned(linear: Arc<AlignedRgb>, size: [u32; 2]) -> Option<Self> {
        let [w, h] = size;
        if w == 0 || h == 0 || w.max(h) > 2048 || linear.len() != (w * h) as usize {
            return None;
        }
        let mtl_buf = linear.mtl_buf();
        if mtl_buf.is_null() {
            return Self::new(&linear, size);
        }
        // SAFETY: `mtl_buf` is a live `MTLBuffer` owned by `linear` and pinned by `self.pinned`.
        let raw = unsafe { nk_preview_new_shared(SOURCE.as_ptr().cast(), mtl_buf, linear.len()) };
        Some(Self {
            handle: NonNull::new(raw)?,
            size,
            cached_cuts: None,
            pinned: Some(linear),
        })
    }

    /// Reuse existing unified-memory buffers when switching photos instead of
    /// reallocating and zero-faulting fresh Metal storage each time.
    pub fn update(&mut self, linear: &[[f32; 3]], size: [u32; 2]) -> bool {
        let [w, h] = size;
        if w == 0 || h == 0 || w.max(h) > 2048 || linear.len() != (w * h) as usize {
            return false;
        }
        // SAFETY: native side validates finiteness and grows buffers if needed.
        let ok = unsafe {
            nk_preview_update(self.handle.as_ptr(), linear.as_ptr().cast(), linear.len())
        };
        if ok {
            self.size = size;
            self.pinned = None;
        }
        ok
    }

    /// Zero-copy source switch binding an `MTLBuffer`-backed `AlignedRgb` directly
    /// (zero pixel copy, zero per-switch page-table remap) while reusing output/LUT/bins.
    pub fn update_aligned(&mut self, linear: Arc<AlignedRgb>, size: [u32; 2]) -> bool {
        let [w, h] = size;
        if w == 0 || h == 0 || w.max(h) > 2048 || linear.len() != (w * h) as usize {
            return false;
        }
        let mtl_buf = linear.mtl_buf();
        if mtl_buf.is_null() {
            return self.update(&linear, size);
        }
        // SAFETY: native side validates finiteness and swaps `p.linear` before dropping old `pinned`.
        let ok = unsafe { nk_preview_update_shared(self.handle.as_ptr(), mtl_buf, linear.len()) };
        if ok {
            self.size = size;
            self.pinned = Some(linear);
        }
        ok
    }

    pub fn render(&mut self, cuts: &[f32; 256], gains: [f32; 3], orientation: u8) -> Option<&[u8]> {
        self.render_counted(cuts, gains, orientation, &mut [[0; 256]; 3])
    }

    pub fn render_counted(
        &mut self,
        cuts: &[f32; 256],
        gains: [f32; 3],
        orientation: u8,
        counts: &mut [[u32; 256]; 3],
    ) -> Option<&[u8]> {
        let [w, h] = self.size;
        if !(1..=8).contains(&orientation) || !gains.iter().all(|v| v.is_finite()) {
            return None;
        }
        let params = [w, h, u32::from(orientation)];
        let table_storage;
        let table_ptr = if self.cached_cuts.as_ref() == Some(cuts) {
            std::ptr::null()
        } else {
            // Each bin covers 65536 consecutive positive f32 samples. Encode the
            // first change as a carry into the display byte. Reject curves that
            // have more than one boundary per bin, or a non-black low tail.
            let mut table = [0u32; 13 * 128 + 1];
            let mut code = 0;
            if cuts[1] < f32::from_bits((114 * 128 + 1) << 16) {
                return None;
            }
            for (i, entry) in table.iter_mut().enumerate().skip(1) {
                let lo = (114 * 128 + i as u32) << 16;
                let hi = lo + 65536;
                while code < 255 && cuts[code + 1].to_bits() <= lo {
                    code += 1;
                }
                *entry = (code as u32) << 16;
                if code < 255 && cuts[code + 1].to_bits() < hi {
                    if code < 254 && cuts[code + 2].to_bits() < hi {
                        return None;
                    }
                    *entry += hi - cuts[code + 1].to_bits();
                }
            }
            table_storage = table;
            self.cached_cuts = Some(*cuts);
            table_storage.as_ptr()
        };
        // SAFETY: native code copies the fixed-size arrays when non-null. The GPU
        // finishes before the pointer is returned, and the exclusive borrow prevents
        // reuse or destruction of the output buffer while the slice lives.
        unsafe {
            let ptr = nk_preview_render(
                self.handle.as_ptr(),
                table_ptr,
                gains.as_ptr(),
                params.as_ptr(),
                counts.as_flattened_mut().as_mut_ptr(),
            );
            if ptr.is_null() {
                return None;
            }
            Some(std::slice::from_raw_parts(ptr, (w * h * 4) as usize))
        }
    }
}
impl Drop for MetalPreview {
    fn drop(&mut self) {
        // SAFETY: release Metal's `MTLBuffer` wrapper BEFORE dropping `self.pinned`.
        unsafe {
            nk_preview_drop(self.handle.as_ptr());
        }
        self.pinned = None;
    }
}

#[test]
#[ignore = "requires a Metal device"]
fn metal_validates_vector_lanes_and_tail_before_dispatch() {
    // Two 16-sample blocks and a 13-sample scalar tail.
    let mut linear = [[-0.25, -0.0, 1.5]; 15];
    let size = [15, 1];
    let mut first = MetalPreview::new(&linear, size).unwrap();
    for i in 0..linear.len() * 3 {
        let sample = &mut linear.as_flattened_mut()[i];
        let original = *sample;
        *sample = [f32::NAN, f32::INFINITY, f32::NEG_INFINITY][i % 3];
        assert!(MetalPreview::new(&linear, size).is_none(), "sample {i}");
        let mut aligned = AlignedRgb::try_new(linear.len()).unwrap();
        aligned.copy_from_slice(&linear);
        let aligned = Arc::new(aligned);
        assert!(
            MetalPreview::new_aligned(Arc::clone(&aligned), size).is_none(),
            "aligned new sample {i}"
        );
        assert!(
            !first.update_aligned(aligned, size),
            "aligned update sample {i}"
        );
        linear.as_flattened_mut()[i] = original;
    }
    // The two previews share a queue but must own independent source buffers.
    linear.fill([1.0, 0.0, 0.0]);
    let mut second = MetalPreview::new(&linear, size).unwrap();
    let mut aligned_ok = AlignedRgb::try_new(linear.len()).unwrap();
    aligned_ok.copy_from_slice(&linear);
    let mut third = MetalPreview::new_aligned(Arc::new(aligned_ok), size).unwrap();
    let cuts = std::array::from_fn(|v| v as f32 / 256.);
    for (preview, pixel) in [
        (&mut first, [0, 0, 255, 255]),
        (&mut second, [255, 0, 0, 255]),
        (&mut third, [255, 0, 0, 255]),
    ] {
        let out = preview.render(&cuts, [1.; 3], 1).unwrap();
        assert_eq!(out, pixel.repeat(linear.len()));
    }
}

#[test]
#[ignore = "requires a Metal device and release-mode timing"]
fn metal_source_setup_latency() {
    use std::time::Instant;

    // Fit dimensions for the Z 30 fixture. Isolate a change of source from
    // RAW decoding, shader compilation and edits of an already loaded photo.
    let size = [1856, 1238];
    let linear = (0..size[0] * size[1])
        .map(|i| [(i % 256) as f32 / 256., 0.5, 0.25])
        .collect::<Vec<_>>();
    let cuts = std::array::from_fn(|v| v as f32 / 256.);
    let mut setup = Vec::new();
    let mut first_frame = Vec::new();
    let mut reuse_setup = Vec::new();
    let mut reuse_frame = Vec::new();
    for trial in 0..32 {
        let start = Instant::now();
        let mut preview = MetalPreview::new(&linear, size).unwrap();
        let ready = start.elapsed();
        let bytes = preview.render(&cuts, [1.; 3], 8).unwrap();
        let elapsed = start.elapsed();
        assert_eq!(bytes.len(), linear.len() * 4);
        if trial >= 2 {
            setup.push(ready);
            first_frame.push(elapsed);
        }
    }
    let mut reused = MetalPreview::new(&linear, size).unwrap();
    let _ = reused.render(&cuts, [1.; 3], 8).unwrap();
    for trial in 0..32 {
        let start = Instant::now();
        assert!(reused.update(&linear, size));
        let ready = start.elapsed();
        let bytes = reused.render(&cuts, [1.; 3], 8).unwrap();
        let elapsed = start.elapsed();
        assert_eq!(bytes.len(), linear.len() * 4);
        if trial >= 2 {
            reuse_setup.push(ready);
            reuse_frame.push(elapsed);
        }
    }
    let mut aligned_a = AlignedRgb::try_new(linear.len()).unwrap();
    aligned_a.copy_from_slice(&linear);
    let aligned_a = Arc::new(aligned_a);
    let mut aligned_b = AlignedRgb::try_new(linear.len()).unwrap();
    aligned_b.copy_from_slice(&linear);
    let aligned_b = Arc::new(aligned_b);
    let mut nocopy_setup = Vec::new();
    let mut nocopy_frame = Vec::new();
    let mut reused_nc = MetalPreview::new_aligned(Arc::clone(&aligned_a), size).unwrap();
    let _ = reused_nc.render(&cuts, [1.; 3], 8).unwrap();
    for trial in 0..32 {
        let src = if trial % 2 == 0 {
            Arc::clone(&aligned_b)
        } else {
            Arc::clone(&aligned_a)
        };
        let start = Instant::now();
        assert!(reused_nc.update_aligned(src, size));
        let ready = start.elapsed();
        let bytes = reused_nc.render(&cuts, [1.; 3], 8).unwrap();
        let elapsed = start.elapsed();
        assert_eq!(bytes.len(), linear.len() * 4);
        if trial >= 2 {
            nocopy_setup.push(ready);
            nocopy_frame.push(elapsed);
        }
    }
    for (name, mut samples) in [
        ("source", setup),
        ("source + first render", first_frame),
        ("reused update", reuse_setup),
        ("reused update + render", reuse_frame),
        ("zero-copy aligned update", nocopy_setup),
        ("zero-copy aligned update + render", nocopy_frame),
    ] {
        samples.sort_unstable();
        println!(
            "Metal {name} n=30 p50={:?} p95={:?}",
            samples[14], samples[28]
        );
    }
}

#[test]
#[ignore = "requires a Metal device"]
fn metal_orientations_and_timing() {
    use std::time::Instant;
    let (w, h) = (1857, 1237);
    let linear = (0..w * h)
        .map(|i| [i % 256, (i / 256) % 256, (i / 65536) % 256].map(|v| v as f32 / 256.))
        .collect::<Vec<_>>();
    let cuts = std::array::from_fn(|v| v as f32 / 256.);
    let t = Instant::now();
    let mut metal = MetalPreview::new(&linear, [w, h]).unwrap();
    println!("pipeline and source: {:?}", t.elapsed());
    for o in [1, 8, 2, 3, 4, 5, 6, 7] {
        let mut times = vec![];
        for _ in 0..if o == 1 || o == 8 { 11 } else { 1 } {
            let t = Instant::now();
            std::hint::black_box(metal.render(&cuts, [1.; 3], o).unwrap());
            times.push(t.elapsed());
        }
        times.sort();
        println!("orient {o} dispatch: {:?}", times[times.len() / 2]);
        let mut histogram = [[0; 256]; 3];
        let mut reference = [[0; 256]; 3];
        let bytes = metal
            .render_counted(&cuts, [1.; 3], o, &mut histogram)
            .unwrap();
        for i in 0..w * h {
            let x = i % w;
            let y = i / w;
            let (x, y, width) = match o {
                1 => (x, y, w),
                2 => (w - 1 - x, y, w),
                3 => (w - 1 - x, h - 1 - y, w),
                4 => (x, h - 1 - y, w),
                5 => (y, x, h),
                6 => (h - 1 - y, x, h),
                7 => (h - 1 - y, w - 1 - x, h),
                8 => (y, w - 1 - x, h),
                _ => unreachable!(),
            };
            for (c, bins) in reference.iter_mut().enumerate() {
                bins[((i >> (8 * c)) & 255) as usize] += 1;
            }
            let index = (y * width + x) as usize * 4;
            assert_eq!(
                &bytes[index..index + 4],
                &[i as u8, (i >> 8) as u8, (i >> 16) as u8, 255]
            );
        }
        assert_eq!(histogram, reference);
    }
    // Maximum contention, followed by a fresh frame without any stale counts.
    let mut histogram = [[0; 256]; 3];
    metal
        .render_counted(&cuts, [0.; 3], 1, &mut histogram)
        .unwrap();
    for bins in histogram {
        assert_eq!(bins[0], w * h);
        assert_eq!(bins[1..], [0; 255]);
    }
    metal
        .render_counted(&cuts, [1.; 3], 1, &mut histogram)
        .unwrap();
    for bins in histogram {
        assert_eq!(bins.iter().sum::<u32>(), w * h);
    }
}
