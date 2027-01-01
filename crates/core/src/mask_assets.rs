//! Immutable, source-bound probability rasters for authored AI masks.
//! Content-addressed gray8 data needs no image decoder or decompression.
use crate::{Result, catalog::Edits, masks::MaskShape};
use sha2::{Digest, Sha256};
use std::{
    collections::{HashMap, HashSet},
    ffi::OsStr,
    fs::{self, File},
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::Arc,
};

pub type MaskAssetId = [u8; 32];
const MAGIC: &[u8; 8] = b"NKMSK001";
pub const MAX_MASK_EDGE: u32 = 2048;
pub const MAX_MASK_BYTES: usize = (MAX_MASK_EDGE as usize) * (MAX_MASK_EDGE as usize);
const MAX_HEADER: usize = 2048;
const MAX_TOTAL: usize = 32 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MaskMetadata {
    pub source_sha256: MaskAssetId,
    pub model_sha256: MaskAssetId,
    pub model_id: String,
    pub model_version: String,
    pub label: String,
    pub preprocess: String,
    /// Full EXIF-oriented source dimensions; probability map covers the complete image.
    pub source_width: u32,
    pub source_height: u32,
    pub width: u32,
    pub height: u32,
}
impl MaskMetadata {
    pub fn validate(&self) -> Result<()> {
        if self.source_sha256 == [0; 32]
            || self.model_sha256 == [0; 32]
            || self.source_width == 0
            || self.source_height == 0
            || !(1..=MAX_MASK_EDGE).contains(&self.width)
            || !(1..=MAX_MASK_EDGE).contains(&self.height)
            || [
                &self.model_id,
                &self.model_version,
                &self.label,
                &self.preprocess,
            ]
            .into_iter()
            .any(|s| s.is_empty() || s.len() > 256 || s.chars().any(char::is_control))
        {
            return Err("invalid mask asset metadata".into());
        }
        Ok(())
    }
}
fn hex(id: MaskAssetId) -> String {
    id.iter().map(|v| format!("{v:02x}")).collect()
}
pub fn id_from_filename(name: &OsStr) -> Option<MaskAssetId> {
    let s = name.to_str()?.strip_suffix(".nkmask")?;
    if s.len() != 64
        || !s
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    {
        return None;
    }
    let mut id = [0; 32];
    for (i, v) in id.iter_mut().enumerate() {
        *v = u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).ok()?;
    }
    Some(id)
}
pub fn asset_dir(photo: &Path) -> Result<PathBuf> {
    Ok(photo
        .parent()
        .ok_or("missing photo parent")?
        .join("NefKon Masks")
        .join(photo.file_name().ok_or("missing photo name")?))
}
pub fn asset_path(photo: &Path, id: MaskAssetId) -> Result<PathBuf> {
    Ok(asset_dir(photo)?.join(format!("{}.nkmask", hex(id))))
}
pub fn sha256_file(path: &Path) -> Result<MaskAssetId> {
    if !fs::symlink_metadata(path)?.is_file() {
        return Err("mask source must be a regular file".into());
    }
    let mut f = File::open(path)?;
    let before = f.metadata()?;
    let mut hash = Sha256::new();
    let mut buf = [0u8; 65536];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hash.update(&buf[..n]);
    }
    let after = f.metadata()?;
    if before.len() != after.len() || before.modified()? != after.modified()? {
        return Err("mask source changed while hashing".into());
    }
    Ok(hash.finalize().into())
}
fn ordinary(metadata: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        metadata.file_attributes() & 0x400 == 0
    }
    #[cfg(not(windows))]
    {
        !metadata.file_type().is_symlink()
    }
}
fn verified_dir(photo: &Path, create: bool) -> Result<PathBuf> {
    let root = photo
        .parent()
        .ok_or("missing photo parent")?
        .canonicalize()?;
    let mut dir = root.clone();
    for part in [
        OsStr::new("NefKon Masks"),
        photo.file_name().ok_or("missing photo name")?,
    ] {
        dir.push(part);
        match fs::symlink_metadata(&dir) {
            Ok(m) if m.is_dir() && ordinary(&m) => {}
            Ok(_) => return Err("mask asset directory must not be a link".into()),
            Err(e) if create && e.kind() == std::io::ErrorKind::NotFound => fs::create_dir(&dir)?,
            Err(e) => return Err(format!("AI mask asset directory unavailable: {e}").into()),
        }
        let resolved = dir.canonicalize()?;
        if resolved.parent() != dir.parent() {
            return Err("mask asset directory redirects".into());
        }
        dir = resolved;
    }
    Ok(dir)
}
fn encode(meta: &MaskMetadata, pixels: &[u8]) -> Result<Vec<u8>> {
    meta.validate()?;
    if pixels.len() != meta.width as usize * meta.height as usize {
        return Err("mask raster length mismatch".into());
    }
    let mut out = Vec::with_capacity(MAX_HEADER + pixels.len());
    out.extend(MAGIC);
    out.extend(meta.source_sha256);
    out.extend(meta.model_sha256);
    for v in [
        meta.source_width,
        meta.source_height,
        meta.width,
        meta.height,
    ] {
        out.extend(v.to_le_bytes());
    }
    for s in [
        &meta.model_id,
        &meta.model_version,
        &meta.label,
        &meta.preprocess,
    ] {
        out.extend((s.len() as u16).to_le_bytes());
        out.extend(s.as_bytes());
    }
    out.extend(pixels);
    Ok(out)
}
fn take<'a>(b: &mut &'a [u8], n: usize) -> Result<&'a [u8]> {
    if b.len() < n {
        return Err("truncated mask asset".into());
    }
    let (a, r) = b.split_at(n);
    *b = r;
    Ok(a)
}
fn decode(mut b: &[u8]) -> Result<(MaskMetadata, &[u8])> {
    if take(&mut b, 8)? != MAGIC {
        return Err("unknown mask asset version".into());
    }
    let source_sha256 = take(&mut b, 32)?.try_into()?;
    let model_sha256 = take(&mut b, 32)?.try_into()?;
    let mut dim = || -> Result<u32> { Ok(u32::from_le_bytes(take(&mut b, 4)?.try_into()?)) };
    let (source_width, source_height, width, height) = (dim()?, dim()?, dim()?, dim()?);
    let mut string = || -> Result<String> {
        let n = u16::from_le_bytes(take(&mut b, 2)?.try_into()?) as usize;
        if n > 256 {
            return Err("oversize mask asset descriptor".into());
        }
        Ok(std::str::from_utf8(take(&mut b, n)?)?.to_owned())
    };
    let (model_id, model_version, label, preprocess) = (string()?, string()?, string()?, string()?);
    let meta = MaskMetadata {
        source_sha256,
        model_sha256,
        source_width,
        source_height,
        width,
        height,
        model_id,
        model_version,
        label,
        preprocess,
    };
    meta.validate()?;
    if b.len() != width as usize * height as usize {
        return Err("incorrect mask asset raster length".into());
    }
    Ok((meta, b))
}
#[derive(Debug)]
pub struct MaskAsset {
    pub metadata: MaskMetadata,
    pixels: Vec<u8>,
}
impl MaskAsset {
    pub fn alpha(&self, point: [f32; 2]) -> f32 {
        let [u, v] = point;
        if !(0.0..=1.).contains(&u) || !(0.0..=1.).contains(&v) {
            return 0.;
        }
        let w = self.metadata.width as usize;
        let h = self.metadata.height as usize;
        let x = u * (w - 1) as f32;
        let y = v * (h - 1) as f32;
        let a = x.floor() as usize;
        let b = y.floor() as usize;
        let c = (a + 1).min(w - 1);
        let d = (b + 1).min(h - 1);
        let tx = x - a as f32;
        let ty = y - b as f32;
        let at = |x: usize, y: usize| self.pixels[y * w + x] as f32 / 255.;
        let top = at(a, b) + (at(c, b) - at(a, b)) * tx;
        let bottom = at(a, d) + (at(c, d) - at(a, d)) * tx;
        (top + (bottom - top) * ty).clamp(0., 1.)
    }
}
fn open_asset(dir: &Path, id: MaskAssetId) -> Result<(File, u64)> {
    let path = dir.join(format!("{}.nkmask", hex(id)));
    let m = fs::symlink_metadata(&path)
        .map_err(|e| format!("Missing or unreadable AI mask asset {}: {e}", hex(id)))?;
    if !m.is_file()
        || !ordinary(&m)
        || path.canonicalize()? != path
        || m.len() > ((MAX_MASK_BYTES + MAX_HEADER) as u64)
    {
        return Err("invalid or redirected mask asset".into());
    }
    let f = File::open(&path).map_err(|e| format!("Cannot open AI mask asset {}: {e}", hex(id)))?;
    Ok((f, m.len()))
}

/// Open the inventoried immutable asset through the same bounded path check.
/// The copy caller verifies the complete staged file SHA before publication.
pub(crate) fn open_inventory_asset(photo: &Path, id: MaskAssetId) -> Result<std::io::Take<File>> {
    let dir = verified_dir(photo, false)?;
    let (file, _) = open_asset(&dir, id)?;
    Ok(file.take((MAX_MASK_BYTES + MAX_HEADER + 1) as u64))
}

fn read_asset_blob(
    dir: &Path,
    id: MaskAssetId,
    source_hash: MaskAssetId,
    bytes: &mut Vec<u8>,
) -> Result<(MaskMetadata, usize)> {
    let (file, size) = open_asset(dir, id)?;
    bytes.clear();
    bytes.try_reserve_exact(size as usize + 1)?;
    file.take((MAX_MASK_BYTES + MAX_HEADER + 1) as u64)
        .read_to_end(bytes)
        .map_err(|e| format!("Cannot read AI mask asset {}: {e}", hex(id)))?;
    if bytes.len() > MAX_MASK_BYTES + MAX_HEADER
        || <[u8; 32]>::from(Sha256::digest(bytes.as_slice())) != id
    {
        return Err("mask asset content SHA-256 mismatch".into());
    }
    let (metadata, pixels) = decode(bytes)?;
    if metadata.source_sha256 != source_hash {
        return Err("AI mask belongs to a different original".into());
    }
    Ok((metadata, bytes.len() - pixels.len()))
}
pub fn verify_asset(photo: &Path, id: MaskAssetId, source_hash: MaskAssetId) -> Result<()> {
    let dir = verified_dir(photo, false)?;
    read_asset_blob(&dir, id, source_hash, &mut Vec::new()).map(|_| ())
}
pub fn referenced_ids(edit: &Edits) -> Vec<MaskAssetId> {
    asset_ids(edit).collect()
}
/// Write an immutable asset before saving the recipe that refers to its ID.
pub fn store(photo: &Path, meta: &MaskMetadata, pixels: &[u8]) -> Result<MaskAssetId> {
    let source_hash = sha256_file(photo)?;
    if meta.source_sha256 != source_hash {
        return Err("AI mask source changed".into());
    }
    let bytes = encode(meta, pixels)?;
    let id = Sha256::digest(&bytes).into();
    let dir = verified_dir(photo, true)?;
    let path = dir.join(format!("{}.nkmask", hex(id)));
    if path.try_exists()? {
        read_asset_blob(&dir, id, source_hash, &mut Vec::new())?;
        return Ok(id);
    }
    let mut tmp = tempfile::NamedTempFile::new_in(&dir)?;
    tmp.write_all(&bytes)?;
    tmp.flush()?;
    tmp.as_file().sync_all()?;
    if let Err(e) = tmp.persist_noclobber(path) {
        if e.error.kind() != std::io::ErrorKind::AlreadyExists {
            return Err(e.error.into());
        }
        read_asset_blob(&dir, id, source_hash, &mut Vec::new())?;
    }
    Ok(id)
}
/// Visit fully verified assets with a single reusable buffer. Validation-only
/// callers do not allocate a render map or keep unrelated alpha rasters alive.
/// Materializing callers take ownership of each buffer and retain its alpha.
fn visit_assets(
    dir: &Path,
    hash: MaskAssetId,
    unique: HashSet<MaskAssetId>,
    mut visit: impl FnMut(MaskAssetId, MaskMetadata, &mut Vec<u8>, usize),
) -> Result<()> {
    if unique.is_empty() {
        return Ok(());
    }
    if unique.len() > 32 || hash == [0; 32] {
        return Err("invalid private mask source identity".into());
    }
    let meta = fs::symlink_metadata(dir)?;
    if !meta.is_dir() || !ordinary(&meta) {
        return Err("invalid private mask asset directory".into());
    }
    let dir = dir.canonicalize()?;
    let mut bytes = Vec::new();
    let mut total = 0;
    for id in unique {
        let (metadata, start) = read_asset_blob(&dir, id, hash, &mut bytes)?;
        total += bytes.len() - start;
        if total > MAX_TOTAL {
            return Err("mask asset memory budget exceeded".into());
        }
        visit(id, metadata, &mut bytes, start);
    }
    Ok(())
}

fn bound_assets(
    photo: &Path,
    unique: HashSet<MaskAssetId>,
    visit: impl FnMut(MaskAssetId, MaskMetadata, &mut Vec<u8>, usize),
) -> Result<()> {
    if unique.is_empty() {
        return Ok(());
    }
    if unique.len() > 32 {
        return Err("too many mask assets in recipe".into());
    }
    let hash = sha256_file(photo)?;
    let dir = verified_dir(photo, false)?;
    visit_assets(&dir, hash, unique, visit)
}

fn asset_ids(edit: &Edits) -> impl Iterator<Item = MaskAssetId> + '_ {
    edit.masks.components[..usize::from(edit.masks.count).min(crate::masks::MAX_COMPONENTS)]
        .iter()
        .filter_map(|c| {
            if let MaskShape::Raster { content_sha256 } = c.shape {
                Some(content_sha256)
            } else {
                None
            }
        })
}

/// Verify all authored references (including currently disabled components)
/// with exactly the same input, canonicalization, digest, descriptor and
/// cumulative budget checks as loading the render rasters.
pub fn verify_references(photo: &Path, edit: &Edits) -> Result<()> {
    edit.validate()?;
    bound_assets(photo, asset_ids(edit).collect(), |_, _, _, _| {})
}

#[derive(Default, Clone, Debug)]
pub struct MaskAssets {
    map: HashMap<MaskAssetId, Arc<MaskAsset>>,
}
impl MaskAssets {
    pub fn load(photo: &Path, edit: &Edits) -> Result<Self> {
        edit.validate()?;
        Self::load_ids(photo, asset_ids(edit))
    }
    pub fn load_ids(photo: &Path, ids: impl IntoIterator<Item = MaskAssetId>) -> Result<Self> {
        let mut result = Self::default();
        bound_assets(
            photo,
            ids.into_iter().collect(),
            |id, metadata, bytes, start| {
                result.materialize(id, metadata, bytes, start);
            },
        )?;
        Ok(result)
    }

    /// App-private immutable assets imported from a SAF source whose content
    /// digest was already verified by the host's staging layer.
    pub fn load_private_directory(
        dir: &Path,
        hash: MaskAssetId,
        ids: impl IntoIterator<Item = MaskAssetId>,
    ) -> Result<Self> {
        let mut result = Self::default();
        visit_assets(
            dir,
            hash,
            ids.into_iter().collect(),
            |id, metadata, bytes, start| {
                result.materialize(id, metadata, bytes, start);
            },
        )?;
        Ok(result)
    }

    fn materialize(
        &mut self,
        id: MaskAssetId,
        metadata: MaskMetadata,
        bytes: &mut Vec<u8>,
        start: usize,
    ) {
        // Keep the only owned allocation and strip its short descriptor in
        // place. The renderer sees the very same contiguous alpha buffer.
        let mut pixels = std::mem::take(bytes);
        pixels.copy_within(start.., 0);
        pixels.truncate(pixels.len() - start);
        self.map
            .insert(id, Arc::new(MaskAsset { metadata, pixels }));
    }

    pub fn get(&self, id: &MaskAssetId) -> Option<&MaskAsset> {
        self.map.get(id).map(Arc::as_ref)
    }
    pub fn require(&self, id: &MaskAssetId) -> Result<&MaskAsset> {
        self.get(id)
            .ok_or_else(|| format!("Missing AI mask asset {}", hex(*id)).into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        Rgb16,
        catalog::Edits,
        masks::{MaskOp, MaskShape},
        render,
    };
    fn meta(photo: &Path) -> Result<MaskMetadata> {
        Ok(MaskMetadata {
            source_sha256: sha256_file(photo)?,
            model_sha256: [4; 32],
            model_id: "synthetic-fixture".into(),
            model_version: "1".into(),
            label: "test".into(),
            preprocess: "exif-oriented full image".into(),
            source_width: 5,
            source_height: 3,
            width: 2,
            height: 2,
        })
    }
    #[test]
    fn mask_asset_roundtrip_bound_source_and_corruption() -> Result<()> {
        let d = tempfile::tempdir()?;
        let photo = d.path().join("fixture.NEF");
        fs::write(&photo, b"original")?;
        let meta = meta(&photo)?;
        let id = store(&photo, &meta, &[0, 255, 0, 255])?;
        assert_eq!(store(&photo, &meta, &[0, 255, 0, 255])?, id);
        let target = asset_path(&photo, id)?;
        assert_eq!(id_from_filename(target.file_name().unwrap()), Some(id));
        let assets = MaskAssets::load_ids(&photo, [id])?;
        let a = assets.require(&id)?;
        assert_eq!(a.metadata, meta);
        assert_eq!(a.alpha([0., 0.]), 0.);
        assert_eq!(a.alpha([1., 1.]), 1.);
        assert_eq!(a.alpha([0.5, 0.5]), 0.5);
        let mut other = meta.clone();
        other.width = MAX_MASK_EDGE + 1;
        assert!(store(&photo, &other, &[]).is_err());
        assert!(store(&photo, &meta, &[0]).is_err());
        fs::write(&photo, b"different original")?;
        assert!(MaskAssets::load_ids(&photo, [id]).is_err());
        fs::write(&photo, b"original")?;
        let mut bytes = fs::read(&target)?;
        let last = bytes.len() - 1;
        bytes[last] ^= 1;
        fs::write(&target, bytes)?;
        assert!(MaskAssets::load_ids(&photo, [id]).is_err());
        assert!(store(&photo, &meta, &[0, 255, 0, 255]).is_err());
        let missing = MaskAssets::load_ids(&photo, [[6; 32]]).expect_err("missing asset must fail");
        assert!(missing.to_string().contains("AI mask asset"));
        Ok(())
    }
    #[test]
    fn verify_references_matches_loading_for_duplicates_disabled_and_invalid_assets() -> Result<()>
    {
        let d = tempfile::tempdir()?;
        let photo = d.path().join("fixture.JPG");
        fs::write(&photo, b"original")?;
        let meta = meta(&photo)?;
        let id = store(&photo, &meta, &[0, 255, 127, 1])?;
        let mut edit = Edits::default();
        let layer = edit.masks.add_layer().unwrap();
        for operation in [MaskOp::Add, MaskOp::Subtract] {
            edit.masks
                .push_component(layer, operation, MaskShape::Raster { content_sha256: id })
                .unwrap();
        }
        edit.disabled_groups |= 32;
        verify_references(&photo, &edit)?;
        let loaded = MaskAssets::load(&photo, &edit)?;
        assert_eq!(loaded.map.len(), 1);
        assert_eq!(loaded.require(&id)?.metadata, meta);
        assert_eq!(loaded.require(&id)?.alpha([1., 0.]), 1.);
        let path = asset_path(&photo, id)?;
        let original_asset = fs::read(&path)?;
        fs::write(&photo, b"foreign")?;
        assert_eq!(
            verify_references(&photo, &edit).unwrap_err().to_string(),
            MaskAssets::load(&photo, &edit).unwrap_err().to_string()
        );
        fs::write(&photo, b"original")?;
        fs::write(&path, &original_asset[..original_asset.len() - 1])?;
        assert_eq!(
            verify_references(&photo, &edit).unwrap_err().to_string(),
            MaskAssets::load(&photo, &edit).unwrap_err().to_string()
        );
        fs::write(&path, &original_asset)?;
        verify_references(&photo, &edit)?;
        assert_eq!(fs::read(&photo)?, b"original");
        assert_eq!(fs::read(&path)?, original_asset);
        Ok(())
    }

    #[test]
    fn mask_asset_renders_actual_alpha_composition_and_shared_geometry() -> Result<()> {
        let d = tempfile::tempdir()?;
        let photo = d.path().join("fixture.JPG");
        fs::write(&photo, b"original")?;
        let id = store(&photo, &meta(&photo)?, &[0, 255, 0, 255])?;
        let mut edit = Edits::default();
        let layer = edit.masks.add_layer().unwrap();
        edit.masks.layers[layer].adjustments.ev = 1.;
        edit.masks
            .push_component(layer, MaskOp::Add, MaskShape::Raster { content_sha256: id })
            .unwrap();
        assert!(edit.masks.contains_raster());
        assert!(edit.masks.requires_assets());
        let input = Rgb16::from_pixel(5, 3, image::Rgb([10000, 20000, 30000]));
        let dynamic = |img: Rgb16| image::DynamicImage::ImageRgb16(img);
        assert!(render::adjust_rgb(dynamic(input.clone()), &edit).is_err());
        assert!(render::adjust_rgb_mask_preview(dynamic(input.clone()), &edit, layer).is_err());
        let assets = MaskAssets::load(&photo, &edit)?;
        let alpha = render::adjust_rgb_mask_preview_with_assets(
            dynamic(input.clone()),
            &edit,
            layer,
            &assets,
        )?;
        assert_eq!(alpha.get_pixel(0, 1).0, [0; 3]);
        assert_eq!(alpha.get_pixel(2, 1).0, [32768; 3]);
        assert_eq!(alpha.get_pixel(4, 1).0, [65535; 3]);
        let full =
            render::adjust_rgb_with_assets(dynamic(input.clone()), &edit, &assets)?.into_rgb16();
        assert_eq!(full.get_pixel(0, 1), input.get_pixel(0, 1));
        assert!(full.get_pixel(2, 1).0[1] > input.get_pixel(2, 1).0[1]);
        assert!(full.get_pixel(4, 1).0[1] > full.get_pixel(2, 1).0[1]);
        let mut rotated = edit;
        rotated.rotate(1);
        assert_eq!(
            render::adjust_rgb_mask_preview_with_assets(
                dynamic(input.clone()),
                &rotated,
                layer,
                &assets
            )?,
            image::imageops::rotate90(&alpha)
        );
        edit.masks
            .push_component(
                layer,
                MaskOp::Subtract,
                MaskShape::Raster { content_sha256: id },
            )
            .unwrap();
        let sub = render::adjust_rgb_mask_preview_with_assets(
            dynamic(input.clone()),
            &edit,
            layer,
            &assets,
        )?;
        assert_eq!(sub.get_pixel(4, 1).0, [0; 3]);
        assert_eq!(sub.get_pixel(2, 1).0, [16384; 3]);
        edit.masks.layers[layer].disabled = true;
        assert!(!edit.effective().masks.requires_assets());
        assert_eq!(
            render::adjust_rgb(dynamic(input.clone()), &edit)?.into_rgb16(),
            input
        );
        Ok(())
    }
    #[cfg(unix)]
    #[test]
    fn mask_asset_symlink_rejected() -> Result<()> {
        let d = tempfile::tempdir()?;
        let photo = d.path().join("fixture.JPG");
        fs::write(&photo, b"source")?;
        let m = meta(&photo)?;
        let id = store(&photo, &m, &[0, 0, 255, 255])?;
        let target = asset_path(&photo, id)?;
        let other = d.path().join("outside.nkmask");
        fs::rename(&target, &other)?;
        std::os::unix::fs::symlink(&other, &target)?;
        assert!(MaskAssets::load_ids(&photo, [id]).is_err());
        Ok(())
    }
}
