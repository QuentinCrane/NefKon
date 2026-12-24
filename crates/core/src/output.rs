use crate::{Result, Rgb16};
use image::{
    DynamicImage, ImageEncoder,
    codecs::{jpeg::JpegEncoder, tiff::TiffEncoder},
};
use std::{
    fs::File,
    io::{BufWriter, Write},
    path::Path,
};

/// Encode to a newly created file. Never truncate an existing source or export.
pub fn export(path: &Path, rgb: Rgb16, profile: Option<Vec<u8>>) -> Result<()> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    if !matches!(ext.as_str(), "tiff" | "tif" | "jpg" | "jpeg") {
        return Err("use .tif or .jpg".into());
    }
    let mut file = BufWriter::new(File::create_new(path)?);
    let result = (|| -> Result<()> {
        let img = DynamicImage::ImageRgb16(rgb);
        if matches!(ext.as_str(), "jpg" | "jpeg") {
            let mut enc = JpegEncoder::new_with_quality(&mut file, 95);
            if let Some(icc) = profile {
                enc.set_icc_profile(icc)?;
            }
            enc.encode_image(&img.into_rgb8())?;
        } else {
            let mut enc = TiffEncoder::new(&mut file);
            if let Some(icc) = profile {
                enc.set_icc_profile(icc)?;
            }
            enc.write_image(
                img.as_bytes(),
                img.width(),
                img.height(),
                image::ExtendedColorType::Rgb16,
            )?;
        }
        file.flush()?;
        file.get_ref().sync_all()?;
        Ok(())
    })();
    drop(file);
    if result.is_err() {
        let _ = std::fs::remove_file(path);
    }
    result
}
