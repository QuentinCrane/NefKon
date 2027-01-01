//! Bounded, display-geometry alpha plane. No color conversion or recipe writes.
const MAX_EDGE: u32 = 1280;

pub(super) fn encode(
    width: u32,
    height: u32,
    rgb: &[[u16; 3]],
    cancelled: &dyn Fn() -> bool,
) -> Option<Vec<u8>> {
    if !(1..=MAX_EDGE).contains(&width) || !(1..=MAX_EDGE).contains(&height) {
        return None;
    }
    let count = width as usize * height as usize;
    if rgb.len() != count || cancelled() {
        return None;
    }
    let mut out = Vec::with_capacity(8 + count);
    out.extend_from_slice(&width.to_le_bytes());
    out.extend_from_slice(&height.to_le_bytes());
    for (i, pixel) in rgb.iter().enumerate() {
        if (i % 65536 == 0 && cancelled()) || pixel[0] != pixel[1] || pixel[1] != pixel[2] {
            return None;
        }
        out.push(((u32::from(pixel[0]) + 128) / 257) as u8);
    }
    (!cancelled()).then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn alpha_rounding_and_geometry() {
        let samples = [0, 128, 129, 256, 32767, 32768, 65535].map(|v| [v; 3]);
        let out = encode(7, 1, &samples, &|| false).unwrap();
        assert_eq!(&out[..8], &[7, 0, 0, 0, 1, 0, 0, 0]);
        assert_eq!(&out[8..], &[0, 0, 1, 1, 127, 128, 255]);
    }
    #[test]
    fn reject_bad_size_chroma_and_cancelled() {
        assert!(encode(1281, 1, &[[0; 3]], &|| false).is_none());
        assert!(encode(2, 1, &[[0; 3]], &|| false).is_none());
        assert!(encode(1, 1, &[[1, 2, 1]], &|| false).is_none());
        assert!(encode(1, 1, &[[0; 3]], &|| true).is_none());
        let checks = std::cell::Cell::new(0);
        let pixels = vec![[0; 3]; 512 * 512];
        assert!(encode(512, 512, &pixels, &|| { checks.set(checks.get()+1); checks.get() > 2 }).is_none());
    }
}
