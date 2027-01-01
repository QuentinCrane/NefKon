use nefkon_core::{
    catalog::Edits,
    mask_assets::{self, MaskAssets},
    recipe,
};
use std::path::{Path, PathBuf};

fn hash(text: &str) -> [u8; 32] {
    let value = text.trim();
    assert_eq!(value.len(), 64);
    let mut id = [0; 32];
    for (i, b) in id.iter_mut().enumerate() {
        *b = u8::from_str_radix(&value[i * 2..i * 2 + 2], 16).unwrap();
    }
    id
}
fn read_recipe(path: &Path) -> Edits {
    recipe::decode_toml(&std::fs::read(path).unwrap()).unwrap()
}
#[test]
#[ignore = "requires actual desktop fixture and Android JVM round-trip output"]
fn actual_desktop_android_mask_envelope_roundtrip() {
    let dir = PathBuf::from(
        std::env::var_os("NEFKON_SMART_INTEROP_DIR").expect("NEFKON_SMART_INTEROP_DIR"),
    );
    let digest = hash(&std::fs::read_to_string(dir.join("source.sha256")).unwrap());
    if let Some(source) = std::env::var_os("NEFKON_SMART_INTEROP_ORIGINAL") {
        assert_eq!(
            mask_assets::sha256_file(&PathBuf::from(source)).unwrap(),
            digest
        );
        eprintln!("Verified actual original SHA-256");
    } else {
        eprintln!("Original SHA-256 declared by fixture; no original file supplied");
    }
    let desktop = read_recipe(&dir.join("desktop-mask.toml"));
    let android = read_recipe(&dir.join("android-mask.toml"));
    assert_eq!(desktop.masks, android.masks);
    let ids = mask_assets::referenced_ids(&desktop);
    assert!(!ids.is_empty());
    let a = MaskAssets::load_private_directory(&dir, digest, ids.clone()).unwrap();
    let b = MaskAssets::load_private_directory(&dir.join("android-assets"), digest, ids.clone())
        .unwrap();
    for id in ids {
        let x = a.require(&id).unwrap();
        let y = b.require(&id).unwrap();
        assert_eq!(x.metadata, y.metadata);
        assert_eq!(x.metadata.source_sha256, digest);
        let name = format!(
            "{}.nkmask",
            id.iter().map(|v| format!("{v:02x}")).collect::<String>()
        );
        // Exact raw bytes, including header and every alpha value, survive
        // desktop -> Android private storage -> exported envelope.
        assert_eq!(
            std::fs::read(dir.join(&name)).unwrap(),
            std::fs::read(dir.join("android-assets").join(&name)).unwrap()
        );
    }
    let created = read_recipe(&dir.join("android-generated.toml"));
    let new_ids = mask_assets::referenced_ids(&created);
    assert_eq!(new_ids.len(), 1);
    let imported =
        MaskAssets::load_private_directory(&dir.join("android-generated"), digest, new_ids.clone())
            .unwrap();
    let asset = imported.require(&new_ids[0]).unwrap();
    assert_eq!(asset.metadata.source_sha256, digest);
    assert_eq!(asset.metadata.label, "android-interop-fixture");
    assert_eq!([asset.metadata.width, asset.metadata.height], [3, 2]);
    assert_eq!(created.masks.layers[0].adjustments.ev, 1.25);
    assert!(created.masks.layers[0].invert);
    let expected = [0u8, 1, 64, 127, 128, 255];
    for (i, value) in expected.into_iter().enumerate() {
        let uv = [(i % 3) as f32 / 2., (i / 3) as f32];
        assert!((asset.alpha(uv) - f32::from(value) / 255.).abs() < 1e-7);
    }
    // Content-addressed asset cannot bind to another original.
    let mut other = digest;
    other[0] ^= 1;
    assert!(
        MaskAssets::load_private_directory(&dir.join("android-generated"), other, new_ids).is_err()
    );
    eprintln!(
        "Exact desktop mask stack, restored envelopes, generated Android alpha and source binding verified."
    );
}
