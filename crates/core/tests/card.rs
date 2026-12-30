use nefkon_core::decode;
use std::io::{BufReader, Cursor};
#[test]
fn truncated_input_is_rejected() {
    for data in [&b""[..], b"II*\0\x08\x00\x00\x00"] {
        assert!(decode::embedded_preview(Cursor::new(data), false).is_err());
        assert!(decode::small_raw_thumbnail_from(Cursor::new(data)).is_err());
    }
}

#[test]
#[ignore = "requires private Z30 samples"]
fn card_previews() {
    use image::GenericImageView;
    let mut count = 0;
    for entry in std::fs::read_dir("../../samples").unwrap() {
        let path = entry.unwrap().path();
        if !decode::is_raw(&path) {
            continue;
        }
        let open = || BufReader::new(std::fs::File::open(&path).unwrap());
        let thumb = decode::small_raw_thumbnail_from(open()).unwrap();
        let medium = decode::embedded_preview(open(), false).unwrap();
        let full = decode::embedded_preview(open(), true).unwrap();
        println!(
            "{path:?} {:?} {:?} {:?}",
            thumb.dimensions(),
            medium.dimensions(),
            full.dimensions()
        );
        let portrait = path.ends_with("DSC_4345.NEF");
        assert_eq!(thumb.height() > thumb.width(), portrait);
        assert_eq!(
            medium.dimensions(),
            if portrait { (1080, 1620) } else { (1620, 1080) }
        );
        assert_eq!(
            full.dimensions(),
            if portrait { (3712, 5568) } else { (5568, 3712) }
        );
        count += 1;
    }
    // Additional Z30 samples may be added to the local fixture directory.
    // Every discovered RAW is checked above; retain the original minimum set.
    assert!(count >= 10);
}
