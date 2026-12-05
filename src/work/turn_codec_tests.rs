//! Every turn event round trips through the JSON Lines codec and replays to the same state.

use super::codec::{Decoded, decode, encode};
use super::turn_tests::{apply_all, full_turn, session};

#[test]
fn every_turn_event_round_trips_and_replays_identically() {
    let mut live = session();
    apply_all(&mut live, full_turn());
    let mut restored = session();
    for record in live.records() {
        let line = encode(&record.event, record.at_ms).to_string();
        match decode(&line) {
            Decoded::Event { at, event } => {
                assert_eq!(event, record.event, "{line}");
                restored.replay(at, event).unwrap();
            }
            other => panic!("{line}: {other:?}"),
        }
    }
    assert_eq!(live.export_jsonl(), restored.export_jsonl());
    assert_eq!(
        live.step(1).unwrap().turn(),
        restored.step(1).unwrap().turn()
    );
}

#[test]
fn reasoning_usage_is_written_only_when_reported_and_old_logs_still_decode() {
    use super::turn_event::{TurnEvent as T, Usage};
    let completed = |reasoning| {
        super::event::Event::Turn(T::ModelCompleted {
            step: 1,
            request: 1,
            stop: "end_turn".into(),
            usage: Usage {
                input: Some(1),
                output: Some(9),
                reasoning,
                ..Default::default()
            },
            message: serde_json::json!({"role": "assistant", "content": []}),
        })
    };
    let without = encode(&completed(None), 5).to_string();
    assert!(!without.contains("reasoning"), "{without}");
    let with = encode(&completed(Some(4)), 5).to_string();
    for (line, event) in [(without, completed(None)), (with, completed(Some(4)))] {
        match decode(&line) {
            Decoded::Event { event: e, .. } => assert_eq!(e, event, "{line}"),
            other => panic!("{line}: {other:?}"),
        }
    }
}
