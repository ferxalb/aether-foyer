use std::path::PathBuf;

use gpui_kit::{ClipboardItem, Image};

use super::*;

fn png(seed: u8) -> Vec<u8> {
    let mut b = b"\x89PNG\r\n\x1a\n".to_vec();
    b.extend(13u32.to_be_bytes());
    b.extend(b"IHDR");
    b.extend(8u32.to_be_bytes());
    b.extend(8u32.to_be_bytes());
    b.extend([8, 6, 0, 0, seed]);
    b
}

fn temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("foyer-tray-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir.join(name)
}

#[test]
fn an_image_is_added_and_a_second_copy_is_refused() {
    let mut tray = Tray::default();
    assert!(tray.add("/a/b/one.png", png(1)));
    assert_eq!(tray.items()[0].name, "one.png");
    assert!(!tray.add("copy.png", png(1)));
    assert_eq!(tray.notice(), Some("copy.png is already attached."));
    assert_eq!(tray.items().len(), 1);
}

#[test]
fn what_is_not_an_image_is_refused_with_its_reason_and_nothing_is_kept() {
    let mut tray = Tray::default();
    assert!(!tray.add("notes.png", b"just text".to_vec()));
    assert_eq!(
        tray.notice(),
        Some("notes.png: only PNG, JPEG, GIF and WebP images can be attached")
    );
    assert!(tray.is_empty());
}

#[test]
fn a_message_takes_at_most_eight_images() {
    let mut tray = Tray::default();
    for n in 0..MAX_PER_TURN as u8 {
        assert!(tray.add("x.png", png(n)));
    }
    assert!(!tray.add("one-more.png", png(200)));
    assert_eq!(tray.items().len(), MAX_PER_TURN);
    assert!(tray.notice().unwrap().contains("At most 8"));
}

#[test]
fn the_total_size_of_a_message_is_bounded() {
    let mut tray = Tray::default();
    let big = |seed: u8| {
        let mut b = png(seed);
        b.resize(MAX_BYTES, seed);
        b
    };
    for n in 0..4 {
        assert!(tray.add("big.png", big(n)), "{n}");
    }
    assert!(!tray.add("big.png", big(9)));
    assert!(tray.notice().unwrap().contains("total 20 MB"));
}

#[test]
fn removing_and_clearing_forget_the_images_and_the_notice() {
    let mut tray = Tray::default();
    tray.add("a.png", png(1));
    tray.add("b.png", png(2));
    tray.remove(0);
    assert_eq!(tray.items()[0].name, "b.png");
    tray.remove(5);
    assert_eq!(tray.items().len(), 1);
    tray.say("hello");
    tray.clear();
    assert!(tray.is_empty() && tray.notice().is_none());
}

#[test]
fn files_are_read_only_if_they_are_regular_and_small() {
    let mut tray = Tray::default();
    let path = temp("ok.png");
    std::fs::write(&path, png(3)).unwrap();
    assert!(tray.add_file(&path));
    assert!(!tray.add_file(&temp("missing.png")));
    assert!(tray.notice().unwrap().starts_with("missing.png: cannot read"));
    assert!(!tray.add_file(path.parent().unwrap()));
    assert!(tray.notice().unwrap().contains("not a regular file"));
    let huge = temp("huge.png");
    let mut bytes = png(4);
    bytes.resize(MAX_BYTES + 1, 0);
    std::fs::write(&huge, bytes).unwrap();
    assert!(!tray.add_file(&huge));
    assert!(tray.notice().unwrap().contains("limit"));
    assert_eq!(tray.items().len(), 1);
}

#[test]
fn a_pasted_image_is_ours_and_pasted_text_is_not() {
    let mut tray = Tray::default();
    let picture = Image::from_bytes(ImageFormat::Png, png(5));
    assert!(tray.paste(&ClipboardItem::new_image(&picture)));
    assert_eq!(tray.items()[0].name, "pasted-image.png");
    assert!(!tray.paste(&ClipboardItem::new_string("hello".into())));
    assert_eq!(tray.items().len(), 1);
}

#[test]
fn only_image_extensions_make_a_path_a_candidate() {
    for yes in ["a.png", "a.PNG", "x/y.jpeg", "a.webp", "a.gif", "a.JPG"] {
        assert!(looks_like_image(Path::new(yes)), "{yes}");
    }
    for no in ["a.txt", "png", "a.svg", "a.pdf", "dir/"] {
        assert!(!looks_like_image(Path::new(no)), "{no}");
    }
}
