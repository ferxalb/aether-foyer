use super::*;

fn png(w: u32, h: u32) -> Vec<u8> {
    let mut b = b"\x89PNG\r\n\x1a\n".to_vec();
    b.extend(13u32.to_be_bytes());
    b.extend(b"IHDR");
    b.extend(w.to_be_bytes());
    b.extend(h.to_be_bytes());
    b.extend([8, 6, 0, 0, 0]);
    b
}

fn gif(w: u16, h: u16) -> Vec<u8> {
    let mut b = b"GIF89a".to_vec();
    b.extend(w.to_le_bytes());
    b.extend(h.to_le_bytes());
    b
}

fn jpeg(w: u16, h: u16) -> Vec<u8> {
    // SOI, an APP0 segment to skip, then SOF0.
    let mut b = vec![0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x04, 0x00, 0x00];
    b.extend([0xFF, 0xC0, 0x00, 0x0B, 0x08]);
    b.extend(h.to_be_bytes());
    b.extend(w.to_be_bytes());
    b.extend([0x01, 0x01, 0x11, 0x00]);
    b
}

fn webp_lossy(w: u16, h: u16) -> Vec<u8> {
    let mut b = b"RIFF\0\0\0\0WEBPVP8 \0\0\0\0".to_vec();
    b.extend([0, 0, 0, 0x9D, 0x01, 0x2A]);
    b.extend(w.to_le_bytes());
    b.extend(h.to_le_bytes());
    b
}

fn webp_extended(w: u32, h: u32) -> Vec<u8> {
    let mut b = b"RIFF\0\0\0\0WEBPVP8X\0\0\0\0".to_vec();
    b.extend([0, 0, 0, 0]);
    b.extend((w - 1).to_le_bytes()[..3].to_vec());
    b.extend((h - 1).to_le_bytes()[..3].to_vec());
    b
}

#[test]
fn each_format_is_recognised_by_content_with_its_dimensions() {
    let cases = [
        (png(640, 480), Format::Png),
        (jpeg(300, 200), Format::Jpeg),
        (gif(32, 16), Format::Gif),
        (webp_lossy(100, 50), Format::Webp),
        (webp_extended(1024, 768), Format::Webp),
    ];
    let sizes = [(640, 480), (300, 200), (32, 16), (100, 50), (1024, 768)];
    for ((bytes, format), (w, h)) in cases.into_iter().zip(sizes) {
        let info = inspect(&bytes).unwrap();
        assert_eq!((info.format, info.width, info.height), (format, w, h));
        assert_eq!(info.bytes, bytes.len());
        assert!(is_sha256(&info.sha256));
    }
}

#[test]
fn identity_is_the_hash_of_the_bytes() {
    let a = inspect(&png(2, 2)).unwrap();
    assert_eq!(a.sha256, inspect(&png(2, 2)).unwrap().sha256);
    assert_ne!(a.sha256, inspect(&png(2, 3)).unwrap().sha256);
}

#[test]
fn anything_else_is_refused_whatever_it_claims_to_be() {
    assert_eq!(inspect(b""), Err(Refusal::Empty));
    assert_eq!(inspect(b"<svg xmlns='x'/>"), Err(Refusal::Unsupported));
    assert_eq!(inspect(b"%PDF-1.7"), Err(Refusal::Unsupported));
    assert_eq!(inspect(b"BM...."), Err(Refusal::Unsupported));
}

#[test]
fn truncated_headers_are_damaged_not_guessed() {
    let png = png(10, 10);
    assert!(matches!(inspect(&png[..20]), Err(Refusal::Malformed(_))));
    assert!(matches!(
        inspect(&[0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x04]),
        Err(Refusal::Malformed(_))
    ));
    assert!(matches!(inspect(b"GIF89a\x01"), Err(Refusal::Malformed(_))));
    assert!(matches!(
        inspect(b"RIFF\0\0\0\0WEBPJUNK"),
        Err(Refusal::Malformed(_))
    ));
}

#[test]
fn dimensions_are_bounded() {
    for (w, h) in [(0, 10), (10, 0), (MAX_SIDE + 1, 10), (10, MAX_SIDE + 1)] {
        assert_eq!(
            inspect(&png(w, h)),
            Err(Refusal::Dimensions {
                width: w,
                height: h
            })
        );
    }
    assert!(inspect(&png(MAX_SIDE, MAX_SIDE)).is_ok());
}

#[test]
fn size_is_bounded() {
    let mut big = png(10, 10);
    big.resize(MAX_BYTES + 1, 0);
    assert_eq!(inspect(&big), Err(Refusal::TooLarge(MAX_BYTES + 1)));
    big.truncate(MAX_BYTES);
    assert!(inspect(&big).is_ok());
}

#[test]
fn names_are_bare_printable_and_bounded() {
    assert_eq!(display_name("/Users/a/Desktop/shot.png"), "shot.png");
    assert_eq!(display_name("C:\\tmp\\a.png"), "a.png");
    assert_eq!(display_name("a\u{7}b\n.png"), "ab.png");
    assert_eq!(display_name(""), "image");
    assert_eq!(display_name("dir/"), "image");
    assert_eq!(display_name(&"é".repeat(500)).len(), MAX_NAME);
}

#[test]
fn media_types_round_trip_and_unknown_ones_do_not() {
    for f in [Format::Png, Format::Jpeg, Format::Gif, Format::Webp] {
        assert_eq!(Format::from_media_type(f.media_type()), Some(f));
    }
    assert_eq!(Format::from_media_type("image/svg+xml"), None);
}
