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
