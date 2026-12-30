//! Estimate noise per Bayer phase from mixed second differences, then
//! interpolate along low-gradient directions. Always read the original mosaic.
use super::*;

pub(crate) fn denoise_raw(raw: &mut RawImage, amount: u8) -> Result<()> {
    if amount == 0 {
        return Ok(());
    }
    let sensor = Rect::new(Point::new(0, 0), raw.dim());
    let area = raw.active_area.unwrap_or(sensor);
    if camera_matrix(raw).is_none() || !contains(sensor, area) || area.d.w < 8 || area.d.h < 8 {
        return Err("RAW 降噪需要支持的 Bayer 传感器和有效区域".into());
    }
    let white = raw.whitelevel.as_bayer_array();
    let RawImageData::Integer(data) = &mut raw.data else {
        return Err("RAW 降噪需要整数 Bayer 采样".into());
    };
    if raw.width.checked_mul(raw.height) != Some(data.len()) {
        return Err("invalid RAW buffer".into());
    }
    reduce(data, raw.width, area, white, amount);
    Ok(())
}

fn reduce(data: &mut [u16], stride: usize, area: Rect, white: [f32; 4], amount: u8) {
    let src = data.to_vec();
    let x0 = area.p.x;
    let y0 = area.p.y;
    let end = x0 + area.d.w;
    let bottom = y0 + area.d.h;
    let mut sigma = [0f32; 4];
    let phase = |x: usize, y: usize| (y & 1) * 2 + (x & 1);
    let step = 2 * (area.d.w.max(area.d.h) / 512 + 1);
    for dy in 0..2 {
        for dx in 0..2 {
            let mut residuals = Vec::new();
            for y in (y0 + dy..bottom - 2).step_by(step) {
                for x in (x0 + dx..end - 2).step_by(step) {
                    let i = y * stride + x;
                    let j = i + 2 * stride;
                    residuals.push(
                        (src[i] as i32 - src[i + 2] as i32 - src[j] as i32 + src[j + 2] as i32)
                            .unsigned_abs(),
                    );
                }
            }
            // Four independent samples give a standard deviation of twice sigma.
            let mid = residuals.len() / 2;
            sigma[phase(x0 + dx, y0 + dy)] = *residuals.select_nth_unstable(mid).1 as f32 / 1.349;
        }
    }
    let mix = amount as f32 * 0.01;
    data.par_chunks_exact_mut(stride)
        .enumerate()
        .skip(y0 + 2)
        .take(area.d.h - 4)
        .for_each(|(y, row)| {
            for (x, pixel) in row.iter_mut().enumerate().take(end - 2).skip(x0 + 2) {
                let k = phase(x, y);
                let s = sigma[k];
                let c = *pixel as f32;
                if s == 0. || c >= white[k] {
                    continue;
                }
                let i = y * stride + x;
                let mut total = 0.;
                let mut weight = 0.;
                for d in [2, 2 * stride, 2 * stride - 2, 2 * stride + 2] {
                    let a = src[i - d] as f32;
                    let b = src[i + d] as f32;
                    let w = 1. / (4. * s * s + (a - b) * (a - b));
                    total += w * (a + b);
                    weight += w;
                }
                let delta = 0.5 * total / weight - c;
                // Suppress changes to isolated features and edges crossing all directions.
                let t = delta / (3.5 * s);
                *pixel = (c + mix * delta / (1. + t * t * t * t)).round() as u16;
            }
        });
}

#[test]
fn noisy_edge_and_point_source() {
    let w = 256;
    let mut state = 12345u32;
    let mut clean = vec![0u16; w * w];
    for (i, v) in clean.iter_mut().enumerate() {
        *v = 500 + ((i % 2) * 150 + (i / w % 2) * 230) as u16 + if i % w >= 128 { 1600 } else { 0 };
    }
    clean[70 * w + 70] = 3500;
    let input: Vec<u16> = clean
        .iter()
        .map(|v| {
            state = state.wrapping_mul(1664525).wrapping_add(1013904223);
            v + (state >> 26) as u16 - 32
        })
        .collect();
    let mut previous = f64::INFINITY;
    for strength in [0, 50, 100] {
        let mut result = input.clone();
        reduce(
            &mut result,
            w,
            Rect::new(Point::new(1, 1), rawler::imgop::Dim2::new(w - 2, w - 2)),
            [4095.; 4],
            strength,
        );
        if strength == 0 {
            assert_eq!(result, input);
        }
        assert_eq!(result[70 * w + 70], input[70 * w + 70]);
        assert_eq!(&result[..3 * w], &input[..3 * w]);
        let mse = result
            .iter()
            .zip(&clean)
            .map(|(&v, &r)| (v as f64 - r as f64).powi(2))
            .sum::<f64>()
            / result.len() as f64;
        eprintln!("strength {strength}: RMSE {:.2}", mse.sqrt());
        assert!(mse < previous);
        previous = mse;
    }
    assert!(previous.sqrt() < 10.);
}
