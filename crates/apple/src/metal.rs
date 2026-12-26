use std::{
    ffi::{c_char, c_void},
    ptr::NonNull,
};

const SOURCE: &str = concat!(include_str!("preview.metal"), "\0");

unsafe extern "C" {
    fn nk_preview_warm(shader: *const c_char);
    fn nk_preview_new(shader: *const c_char, linear: *const f32, pixels: usize) -> *mut c_void;
    fn nk_preview_render(
        handle: *mut c_void,
        cuts: *const f32,
        gains: *const f32,
        params: *const u32,
        seeds: *const u8,
    ) -> *const u8;
    fn nk_preview_drop(handle: *mut c_void);
}

/// Lives on the single viewer worker. The input never changes across edits.
pub struct MetalPreview {
    handle: NonNull<c_void>,
    size: [u32; 2],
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
        if w == 0
            || h == 0
            || w.max(h) > 2048
            || linear.len() != (w * h) as usize
            || !linear.as_flattened().iter().all(|v| v.is_finite())
        {
            return None;
        }
        // SAFETY: the shader is a static NUL-terminated string. The native
        // side copies exactly w*h RGB triples before the call returns.
        let raw =
            unsafe { nk_preview_new(SOURCE.as_ptr().cast(), linear.as_ptr().cast(), linear.len()) };
        Some(Self {
            handle: NonNull::new(raw)?,
            size,
        })
    }

    pub fn render(&mut self, cuts: &[f32; 256], gains: [f32; 3], orientation: u8) -> Option<&[u8]> {
        let [w, h] = self.size;
        if !(1..=8).contains(&orientation) {
            return None;
        }
        let params = [w, h, u32::from(orientation)];
        // Bins cover [2^-13, 1] plus the low tail folded into bin zero.
        let mut seeds = [0u8; 13 * 128 + 1];
        let mut code = 0;
        for (i, seed) in seeds.iter_mut().enumerate().skip(1) {
            let lo = f32::from_bits((114 * 128 + i as u32) << 16);
            while code < 255 && lo >= cuts[code + 1] {
                code += 1;
            }
            *seed = code as u8;
        }
        // SAFETY: setBytes copies the fixed-size arrays. The GPU finishes
        // before the pointer is returned, and the exclusive borrow prevents
        // reuse or destruction of the output buffer while the slice lives.
        unsafe {
            let ptr = nk_preview_render(
                self.handle.as_ptr(),
                cuts.as_ptr(),
                gains.as_ptr(),
                params.as_ptr(),
                seeds.as_ptr(),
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
        // SAFETY: this handle has one retained reference and no outstanding command.
        unsafe {
            nk_preview_drop(self.handle.as_ptr());
        }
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
        let bytes = metal.render(&cuts, [1.; 3], o).unwrap();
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
            let index = (y * width + x) as usize * 4;
            assert_eq!(
                &bytes[index..index + 4],
                &[i as u8, (i >> 8) as u8, (i >> 16) as u8, 255]
            );
        }
    }
}
