//! Exact source-to-bitmap row conversion without an RGBA staging allocation.
pub(super) fn rgba8(rgb: &[u8; 3]) -> [u8; 4] {
    [rgb[0], rgb[1], rgb[2], 255]
}
pub(super) fn rgba16(rgb: &[u16; 3]) -> [u8; 4] {
    let [r, g, b] = rgb.map(|v| ((u32::from(v) + 128) / 257) as u8);
    [r, g, b, 255]
}
pub(super) fn copy_rows<T>(
    source: &[T],
    width: usize,
    height: usize,
    stride: usize,
    dst: &mut [u8],
    convert: impl Fn(&T) -> [u8; 4],
) -> bool {
    let Some(count) = width.checked_mul(height) else {
        return false;
    };
    let Some(row_len) = width.checked_mul(4) else {
        return false;
    };
    let Some(length) = stride.checked_mul(height) else {
        return false;
    };
    if width == 0 || height == 0 || source.len() != count || stride < row_len || dst.len() < length
    {
        return false;
    }
    for (row, out) in source.chunks_exact(width).zip(dst.chunks_exact_mut(stride)) {
        for (pixel, data) in row
            .iter()
            .zip(out[..row_len].as_chunks_mut::<4>().0.iter_mut())
        {
            data.copy_from_slice(&convert(pixel));
        }
    }
    true
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_quantization_and_padding() {
        let source = (0..=u16::MAX)
            .map(|v| [v, !v, v.rotate_left(5)])
            .collect::<Vec<_>>();
        let mut dst = vec![77; (256 * 4 + 8) * 256];
        assert!(copy_rows(&source, 256, 256, 256 * 4 + 8, &mut dst, rgba16));
        for (y, row) in source.as_chunks::<256>().0.iter().enumerate() {
            let out = &dst[y * (256 * 4 + 8)..][..256 * 4 + 8];
            for (p, b) in row.iter().zip(out[..1024].as_chunks::<4>().0.iter()) {
                assert_eq!(b, &rgba16(p));
            }
            assert_eq!(&out[1024..], &[77; 8]);
        }
        let mut dst = [99u8; 16];
        assert!(copy_rows(
            &[[0, 1, 255], [128, 129, 130]],
            2,
            1,
            16,
            &mut dst,
            rgba8
        ));
        assert_eq!(
            dst,
            [
                0, 1, 255, 255, 128, 129, 130, 255, 99, 99, 99, 99, 99, 99, 99, 99
            ]
        );
        let old = dst;
        assert!(!copy_rows(&[[0, 0, 0]], 2, 1, 16, &mut dst, rgba8));
        assert_eq!(dst, old);
    }
}
