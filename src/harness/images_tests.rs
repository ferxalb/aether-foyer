use super::*;

fn png(seed: u32) -> Vec<u8> {
    let mut b = b"\x89PNG\r\n\x1a\n".to_vec();
    b.extend(13u32.to_be_bytes());
    b.extend(b"IHDR");
    b.extend(10u32.to_be_bytes());
    b.extend(20u32.to_be_bytes());
    b.extend(seed.to_be_bytes());
    b
}

fn staged(seed: u32) -> Staged {
    Staged::new(&format!("/tmp/shot{seed}.png"), png(seed)).unwrap()
}

fn turn_with(images: &[&Staged]) -> Turn {
    let mut turn = Turn::new("look".into(), "p".into(), "m".into());
    turn.images = images
        .iter()
        .map(|s| ImageAttachment {
            sha256: s.info.sha256.clone(),
            media_type: s.info.format.media_type().into(),
            bytes: s.info.bytes as u64,
            width: s.info.width,
            height: s.info.height,
            name: s.name.clone(),
        })
        .collect();
    turn
}

fn temp_blobs(name: &str) -> Blobs {
    let root = std::env::temp_dir().join(format!("foyer-ctx-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    Blobs::in_root(&root)
}

fn texts(blocks: &[Value]) -> Vec<String> {
    blocks
        .iter()
        .filter(|b| b["type"] == "text")
        .map(|b| b["text"].as_str().unwrap().to_string())
        .collect()
}

#[test]
fn a_staged_image_is_sent_as_a_labelled_base64_block() {
    let s = staged(1);
    let turn = turn_with(&[&s]);
    let images = Images::select::<Turn>(None, &[], std::slice::from_ref(&s));
    let blocks = images.blocks(&turn);
    assert_eq!(blocks.len(), 2);
    assert_eq!(
        texts(&blocks)[0],
        "[Foyer: attached image 1 of 1: \"shot1.png\", 10×20 px]"
    );
    let (media_type, data) = image_parts(&blocks[1]).unwrap();
    assert_eq!(media_type, "image/png");
    let decoded = base64::engine::general_purpose::STANDARD.decode(data).unwrap();
    assert_eq!(decoded, png(1));
}

#[test]
fn an_earlier_image_is_read_back_from_the_store_and_verified() {
    let blobs = temp_blobs("earlier");
    let s = staged(2);
    blobs.put(&s.data).unwrap();
    let earlier = vec![turn_with(&[&s])];
    let images = Images::select(Some(&blobs), &earlier, &[]);
    assert!(image_parts(&images.blocks(&earlier[0])[1]).is_some());
}

#[test]
fn a_missing_or_damaged_image_is_said_to_be_unavailable_never_sent() {
    let blobs = temp_blobs("gone");
    let s = staged(3);
    let earlier = vec![turn_with(&[&s])];
    let missing = Images::select(Some(&blobs), &earlier, &[]).blocks(&earlier[0]);
    assert_eq!(missing.len(), 1);
    assert!(texts(&missing)[0].contains("unavailable (the stored image is missing)"));
    let none = Images::select(None, &earlier, &[]).blocks(&earlier[0]);
    assert!(texts(&none)[0].contains("no image store"));
    blobs.put(&s.data).unwrap();
    std::fs::write(blobs.path(&s.info.sha256).unwrap(), png(99)).unwrap();
    let damaged = Images::select(Some(&blobs), &earlier, &[]).blocks(&earlier[0]);
    assert!(texts(&damaged)[0].contains("does not match"));
}

#[test]
fn only_the_newest_images_are_sent_and_the_rest_are_noted() {
    let all: Vec<Staged> = (0..MAX_IN_CONTEXT as u32 + 2).map(|n| staged(100 + n)).collect();
    let turns: Vec<Turn> = all.iter().map(|s| turn_with(&[s])).collect();
    let (earlier, last) = turns.split_at(turns.len() - 1);
    let blobs = temp_blobs("window");
    for s in &all {
        blobs.put(&s.data).unwrap();
    }
    let images = Images::select(Some(&blobs), earlier, std::slice::from_ref(all.last().unwrap()));
    let sent = |t: &Turn| images.blocks(t).iter().filter(|b| image_parts(b).is_some()).count();
    let total: usize = earlier.iter().chain(last).map(sent).sum();
    assert_eq!(total, MAX_IN_CONTEXT);
    assert_eq!(sent(&earlier[0]), 0, "the oldest is out");
    assert!(texts(&images.blocks(&earlier[0]))[0].contains("most recent"));
    assert_eq!(sent(&last[0]), 1, "the newest is in");
}

#[test]
fn the_same_image_attached_twice_counts_once() {
    let s = staged(7);
    let earlier = vec![turn_with(&[&s]), turn_with(&[&s])];
    let blobs = temp_blobs("twice");
    blobs.put(&s.data).unwrap();
    let images = Images::select(Some(&blobs), &earlier, &[]);
    assert_eq!(images.slots.len(), 1);
}

#[test]
fn images_are_charged_a_fixed_cost_not_their_bytes() {
    let big = "A".repeat(1_000_000);
    let message = json!({"role": "user", "content": [
        {"type": "text", "text": "hi"},
        {"type": "image", "source": {"type": "base64", "media_type": "image/png", "data": big}},
    ]});
    let plain = wire_len(&json!({"role": "user", "content": [{"type": "text", "text": "hi"}]}));
    let charged = wire_len(&message);
    assert!(charged < plain + 400 + REQUEST_TOKENS as usize * 3);
    assert!(charged > plain + REQUEST_TOKENS as usize * 3);
}

#[test]
fn wire_len_blocks_matches_wire_len_of_user_message() {
    let blocks = vec![
        json!({"type": "text", "text": "hello \"world\"\n"}),
        json!({"type": "image", "source": {"type": "base64", "media_type": "image/png", "data": "AAAA"}}),
        json!({"type": "tool_result", "tool_use_id": "t1", "content": "ok", "is_error": false}),
    ];
    let message = json!({"role": "user", "content": blocks.clone()});
    assert_eq!(wire_len_blocks(&blocks), wire_len(&message));
    assert_eq!(wire_len_blocks(&[]), wire_len(&json!({"role": "user", "content": []})));
}

#[test]
fn only_well_formed_image_blocks_are_recognised() {
    let ok = json!({"type": "image", "source": {"type": "base64", "media_type": "image/gif", "data": "AA"}});
    assert!(image_parts(&ok).is_some());
    for bad in [
        json!({"type": "image", "source": {"type": "url", "url": "https://x"}}),
        json!({"type": "image", "source": {"type": "base64", "media_type": "image/svg+xml", "data": "AA"}}),
        json!({"type": "text", "text": "x"}),
    ] {
        assert!(image_parts(&bad).is_none());
    }
}
