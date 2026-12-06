//! `image.attached`: codec round trip and the reducer's rules (only before the first request,
//! once per image, within the per-turn limits, with metadata a provider would accept).

use super::codec::{Decoded, decode, encode};
use super::event::Event;
use super::image::{MAX_BYTES, MAX_PER_TURN, MAX_SIDE};
use super::reduce::Rejected;
use super::turn_event::TurnEvent as T;
use super::turn_tests::{session, submitted};

fn sha(n: u32) -> String {
    format!("{n:064x}")
}

fn attached(n: u32) -> T {
    T::ImageAttached {
        step: 1,
        sha256: sha(n),
        media_type: "image/png".into(),
        bytes: 1000,
        width: 640,
        height: 480,
        name: format!("shot{n}.png"),
    }
}

fn open() -> super::session::WorkSession {
    let mut s = session();
    s.apply(1, submitted(1)).unwrap();
    s
}

fn with(f: impl FnOnce(&mut T)) -> T {
    let mut e = attached(1);
    f(&mut e);
    e
}

#[test]
fn an_attached_image_round_trips_and_replays_identically() {
    let mut live = open();
    live.apply(2, Event::Turn(attached(1))).unwrap();
    live.apply(3, Event::Turn(attached(2))).unwrap();
    let mut restored = session();
    for record in live.records() {
        let line = encode(&record.event, record.at_ms).to_string();
        match decode(&line) {
            Decoded::Event { at, event } => restored.replay(at, event).unwrap(),
            other => panic!("{line}: {other:?}"),
        }
    }
    let turn = restored.step(1).unwrap().turn().unwrap();
    assert_eq!(turn.images.len(), 2);
    assert_eq!(turn.images[1].name, "shot2.png");
    assert_eq!(live.export_jsonl(), restored.export_jsonl());
}

#[test]
fn the_log_holds_metadata_never_bytes() {
    let line = encode(&Event::Turn(attached(1)), 5).to_string();
    assert!(line.contains("\"type\":\"image.attached\""), "{line}");
    assert!(!line.contains("base64") && !line.contains("\"data\""), "{line}");
    assert!(line.len() < 400, "{line}");
}

#[test]
fn a_record_with_a_bad_hash_or_media_type_is_reported_not_applied() {
    for (field, value) in [
        ("sha256", "../../etc/passwd"),
        ("sha256", "ABCDEF"),
        ("media_type", "image/svg+xml"),
        ("media_type", "text/html"),
    ] {
        let mut v = serde_json::from_str::<serde_json::Value>(
            &encode(&Event::Turn(attached(1)), 5).to_string(),
        )
        .unwrap();
        v[field] = value.into();
        match decode(&v.to_string()) {
            Decoded::Event { .. } => panic!("{field}={value} was accepted"),
            _ => {}
        }
    }
}

#[test]
fn images_are_accepted_only_before_the_first_request() {
    let mut s = open();
    s.apply(2, Event::Turn(attached(1))).unwrap();
    s.apply(
        3,
        Event::Turn(T::ModelRequested {
            step: 1,
            request: 1,
            estimate: 1,
        }),
    )
    .unwrap();
    assert_eq!(
        s.apply(4, Event::Turn(attached(2))),
        Err(Rejected::OutOfOrder)
    );
}

#[test]
fn the_same_image_twice_is_rejected() {
    let mut s = open();
    s.apply(2, Event::Turn(attached(1))).unwrap();
    assert_eq!(
        s.apply(3, Event::Turn(attached(1))),
        Err(Rejected::OutOfOrder)
    );
}

#[test]
fn counts_sizes_and_dimensions_are_bounded() {
    let mut s = open();
    for n in 0..MAX_PER_TURN as u32 {
        s.apply(2 + u64::from(n), Event::Turn(attached(n))).unwrap();
    }
    assert_eq!(
        s.apply(99, Event::Turn(attached(500))),
        Err(Rejected::OutOfOrder)
    );
    for bad in [
        with(|e| set(e, |b, _, _| *b = 0)),
        with(|e| set(e, |b, _, _| *b = MAX_BYTES as u64 + 1)),
        with(|e| set(e, |_, w, _| *w = 0)),
        with(|e| set(e, |_, _, h| *h = MAX_SIDE + 1)),
        with(|e| {
            if let T::ImageAttached { media_type, .. } = e {
                *media_type = "image/bmp".into();
            }
        }),
    ] {
        assert_eq!(
            open().apply(2, Event::Turn(bad)),
            Err(Rejected::OutOfOrder)
        );
    }
}

fn set(e: &mut T, f: impl FnOnce(&mut u64, &mut u32, &mut u32)) {
    if let T::ImageAttached {
        bytes,
        width,
        height,
        ..
    } = e
    {
        f(bytes, width, height);
    }
}
