//! Explicit desktop option. Keep existing Auto queues and Rust recipes reproducible.
use nefkon_core::{
    Result, Rgb16,
    catalog::Edits,
    decode,
    engine::{Prepared, Provider, Quality, Registry},
    render,
};
use std::{path::Path, sync::Arc};

pub fn registry(base: Registry) -> Registry {
    if nefkon_desktop::raw_available() {
        base.with_core_image(Arc::new(AppleRaw))
    } else {
        base
    }
}

struct AppleRaw;

impl Provider for AppleRaw {
    fn id(&self) -> &'static str {
        "Core Image"
    }
    fn automatic(&self) -> bool {
        false
    }
    fn supports(&self, path: &Path, edits: &Edits) -> bool {
        decode::is_raw(path)
            && edits.validate().is_ok()
            && edits.camera_fit.is_none()
            && !nefkon_core::native_raw::active(&edits.effective())
    }
    fn prepare(&self, path: &Path, quality: Quality) -> Result<Box<dyn Prepared>> {
        let edge = match quality {
            Quality::Full => 0,
            Quality::Preview(n) => n.max(1),
        };
        let ([w, h], native, pixels) = nefkon_desktop::raw_rgb16_with_dimensions(path, edge)
            .ok_or("macOS 无法显影此 RAW，请检查相机型号、压缩格式和文件完整性")?;
        Ok(Box::new(ApplePrepared {
            native,
            info: format!("macOS   {w} × {h}"),
            pixels: Rgb16::from_raw(w, h, pixels).ok_or("Core Image 像素尺寸无效")?,
        }))
    }
}

struct ApplePrepared {
    native: [u32; 2],
    info: String,
    pixels: Rgb16,
}
impl Prepared for ApplePrepared {
    fn source_dimensions(&self) -> Option<[u32; 2]> {
        Some(self.native)
    }
    fn description(&self) -> &str {
        &self.info
    }
    fn render(&self, edits: &Edits) -> Result<Rgb16> {
        self.render_with_progress(edits, &|_| {})
    }
    fn render_with_mask_view(
        &self,
        edits: &Edits,
        assets: &nefkon_core::mask_assets::MaskAssets,
        view: render::MaskView<'_>,
    ) -> Option<Result<Rgb16>> {
        if (view.cancelled)()
            || nefkon_core::native_raw::active(&edits.effective())
            || edits.camera_fit.is_some()
        {
            return None;
        }
        Some(render::adjust_rgb_mask_view(
            self.pixels.clone(),
            edits,
            assets,
            view,
        ))
    }
    fn render_mask_preview(
        &self,
        edits: &Edits,
        layer: Option<usize>,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<Option<Rgb16>> {
        if cancelled()
            || nefkon_core::native_raw::active(&edits.effective())
            || edits.camera_fit.is_some()
        {
            return Ok(None);
        }
        let img = image::DynamicImage::ImageRgb16(self.pixels.clone());
        let result = match layer {
            Some(index) => render::adjust_rgb_mask_preview(img, edits, index)?,
            None => render::adjust_rgb_mask_base_preview(img, edits)?,
        };
        if cancelled() {
            return Ok(None);
        }
        Ok(Some(result))
    }
    fn render_with_assets(
        &self,
        edits: &Edits,
        assets: &nefkon_core::mask_assets::MaskAssets,
    ) -> Result<Rgb16> {
        self.render_with_progress_and_assets(edits, &|_| {}, assets)
    }
    fn render_with_progress_and_assets(
        &self,
        edits: &Edits,
        report: &render::Reporter<'_>,
        assets: &nefkon_core::mask_assets::MaskAssets,
    ) -> Result<Rgb16> {
        if nefkon_core::native_raw::active(&edits.effective()) || edits.camera_fit.is_some() {
            return Err("Core Image does not support these RAW parameters".into());
        }
        Ok(render::adjust_rgb_with_progress_and_assets(
            image::DynamicImage::ImageRgb16(self.pixels.clone()),
            edits,
            report,
            assets,
        )?
        .into_rgb16())
    }
    fn render_mask_preview_with_assets(
        &self,
        edits: &Edits,
        layer: Option<usize>,
        assets: &nefkon_core::mask_assets::MaskAssets,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<Option<Rgb16>> {
        if cancelled()
            || nefkon_core::native_raw::active(&edits.effective())
            || edits.camera_fit.is_some()
        {
            return Ok(None);
        }
        let img = image::DynamicImage::ImageRgb16(self.pixels.clone());
        let result = match layer {
            Some(index) => render::adjust_rgb_mask_preview_with_assets(img, edits, index, assets)?,
            None => render::adjust_rgb_mask_base_preview_with_assets(img, edits, assets)?,
        };
        if cancelled() {
            return Ok(None);
        }
        Ok(Some(result))
    }
    fn render_with_progress(&self, edits: &Edits, report: &render::Reporter<'_>) -> Result<Rgb16> {
        if nefkon_core::native_raw::active(&edits.effective()) {
            return Err("Core Image 不执行原厂 SDK 参数，请切换独立或已接入的原厂显影".into());
        }
        if edits.camera_fit.is_some() {
            return Err("请先移除针对独立显影的机内观感估算".into());
        }
        let image = image::DynamicImage::ImageRgb16(self.pixels.clone());
        Ok(render::adjust_rgb_with_progress(image, edits, report)?.into_rgb16())
    }
}

#[test]
fn core_image_is_never_implicitly_selected() {
    use nefkon_core::engine::Mode;
    let engines = registry(Registry::default());
    let path = Path::new("sample.NEF");
    for mode in [Mode::Independent, Mode::Auto] {
        assert_eq!(
            engines
                .select(mode, path, &Edits::default())
                .unwrap()
                .source
                .provider,
            "rust"
        );
    }
    if nefkon_desktop::raw_available() {
        assert_eq!(
            engines
                .select(Mode::CoreImage, path, &Edits::default())
                .unwrap()
                .source
                .provider,
            "Core Image"
        );
        assert!(
            engines
                .select(Mode::CoreImage, Path::new("photo.jpg"), &Edits::default())
                .is_err()
        );
    }
}

#[test]
fn core_image_cannot_claim_original_sdk_parameters() {
    let provider = AppleRaw;
    let path = Path::new("sample.NEF");
    assert!(provider.supports(path, &Edits::default()));
    assert!(!provider.supports(
        path,
        &Edits {
            native_pc_contrast: Some(0.),
            ..Default::default()
        }
    ));
    assert!(!provider.supports(
        path,
        &Edits {
            native_picture: 3,
            ..Default::default()
        }
    ));
}
