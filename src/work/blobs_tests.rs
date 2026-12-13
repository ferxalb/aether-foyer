use super::*;

fn png(extra: u8) -> Vec<u8> {
    let mut b = b"\x89PNG\r\n\x1a\n".to_vec();
    b.extend(13u32.to_be_bytes());
    b.extend(b"IHDR");
    b.extend(4u32.to_be_bytes());
    b.extend(4u32.to_be_bytes());
    b.extend([8, 6, 0, 0, extra]);
    b
}

fn store(name: &str) -> Blobs {
    let root = std::env::temp_dir().join(format!("foyer-blobs-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    Blobs::in_root(&root)
}

#[test]
fn a_stored_image_comes_back_identical() {
    let blobs = store("roundtrip");
    let bytes = png(0);
    let info = blobs.put(&bytes).unwrap();
    assert_eq!(blobs.get(&info.sha256, info.bytes).unwrap(), bytes);
}

#[test]
fn the_same_image_is_one_file() {
    let blobs = store("dedupe");
    let a = blobs.put(&png(1)).unwrap();
    let b = blobs.put(&png(1)).unwrap();
    assert_eq!(a, b);
    let files = fs::read_dir(&blobs.dir).unwrap().count();
    assert_eq!(files, 1, "no temporary file is left behind");
}

#[test]
fn something_that_is_not_an_image_is_never_written() {
    let blobs = store("refused");
    assert!(matches!(
        blobs.put(b"#!/bin/sh\nrm -rf /\n"),
        Err(BlobError::Refused(_))
    ));
    assert!(!blobs.dir.exists());
}

#[test]
fn an_edited_or_truncated_file_is_damaged_and_a_missing_one_is_missing() {
    let blobs = store("damage");
    let info = blobs.put(&png(2)).unwrap();
    let path = blobs.dir.join(&info.sha256);
    fs::write(&path, png(3)).unwrap();
    assert!(matches!(
        blobs.get(&info.sha256, info.bytes),
        Err(BlobError::Damaged)
    ));
    fs::write(&path, &png(2)[..10]).unwrap();
    assert!(matches!(
        blobs.get(&info.sha256, info.bytes),
        Err(BlobError::Damaged)
    ));
    fs::remove_file(&path).unwrap();
    assert!(matches!(
        blobs.get(&info.sha256, info.bytes),
        Err(BlobError::Missing)
    ));
}

#[test]
fn damaged_content_is_replaced_by_the_next_put() {
    let blobs = store("heal");
    let info = blobs.put(&png(4)).unwrap();
    fs::write(blobs.dir.join(&info.sha256), b"junk").unwrap();
    blobs.put(&png(4)).unwrap();
    assert!(blobs.get(&info.sha256, info.bytes).is_ok());
}

#[test]
fn a_name_that_is_not_a_hash_never_reaches_the_file_system() {
    let blobs = store("names");
    for bad in ["", "../x", "ABC", &"g".repeat(64), &"a".repeat(63)] {
        assert!(matches!(blobs.get(bad, 1), Err(BlobError::Damaged)));
    }
}

#[cfg(unix)]
#[test]
fn blobs_are_owner_only() {
    use std::os::unix::fs::PermissionsExt as _;
    let blobs = store("perms");
    let info = blobs.put(&png(5)).unwrap();
    let mode = |p: &Path| fs::metadata(p).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(&blobs.dir), 0o700);
    assert_eq!(mode(&blobs.dir.join(&info.sha256)), 0o600);
}
