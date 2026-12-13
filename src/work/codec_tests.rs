use super::*;

fn round_trip(event: Event) {
    let line = encode(&event, 42).to_string();
    assert_eq!(decode(&line), Decoded::Event { at: 42, event }, "{line}");
}

#[test]
fn every_event_round_trips() {
    let exit = |code, signal, forced| ExitFacts {
        code,
        signal,
        forced,
        lingering: false,
    };
    for event in [
        Event::InstructionRecorded {
            step: 1,
            text: "explain\nthis".into(),
        },
        Event::CommandStarted {
            step: 2,
            line: "ls".into(),
            cwd: "/tmp".into(),
            environment: "local".into(),
            origin: Origin::User,
            pid: 7,
        },
        Event::CommandSpawnFailed {
            step: 3,
            line: "ls".into(),
            cwd: "/gone".into(),
            environment: "local".into(),
            origin: Origin::User,
            error: "Folder not found".into(),
        },
        Event::Output {
            step: 2,
            stream: Stream::Stderr,
            text: "é\u{1b}[0m\n".into(),
        },
        Event::OutputElided {
            step: 2,
            bytes: 5_000_000,
        },
        Event::CancelRequested { step: 2 },
        Event::CommandExited {
            step: 2,
            exit: exit(Some(3), None, false),
        },
        Event::CommandExited {
            step: 2,
            exit: exit(None, Some(9), true),
        },
        Event::CommandInterrupted {
            step: 2,
            reason: Interruption::Quit,
        },
        Event::CommandInterrupted {
            step: 2,
            reason: Interruption::Unobserved,
        },
    ] {
        round_trip(event);
    }
}

#[test]
fn json_carries_version_type_and_fields() {
    let value = encode(
        &Event::CommandExited {
            step: 3,
            exit: ExitFacts {
                code: Some(2),
                ..Default::default()
            },
        },
        42,
    );
    assert_eq!(value["v"], 1);
    assert_eq!(value["at"], 42);
    assert_eq!(value["type"], "command.exited");
    assert_eq!(value["step"], 3);
    assert_eq!(value["code"], 2);
    assert!(value["signal"].is_null());
    assert!(
        value.get("forced").is_none(),
        "optional field omitted when false"
    );
}

#[test]
fn instruction_records_that_no_provider_received_it() {
    let value = encode(
        &Event::InstructionRecorded {
            step: 1,
            text: "explain".into(),
        },
        1,
    );
    assert_eq!(value["type"], "instruction.recorded");
    assert!(value["provider"].is_null());
}

#[test]
fn header_round_trips() {
    let header = SessionHeader {
        id: SessionId(0xabc),
        created_ms: 9,
        project: ProjectRef {
            uid: ProjectUid::parse("p1").unwrap(),
            name: "Foyer".into(),
            path: Some("/src/foyer".into()),
        },
    };
    let line = encode_header(&header, Some("cargo test")).to_string();
    assert_eq!(decode(&line), Decoded::Header(header));
}

#[test]
fn unreadable_lines_are_classified_not_guessed() {
    use Unsupported::*;
    let unsupported = |line: &str| match decode(line) {
        Decoded::Unsupported(reason) => reason,
        other => panic!("{line} decoded as {other:?}"),
    };
    assert_eq!(unsupported(""), Malformed);
    assert_eq!(
        unsupported(r#"{"v":1,"at":1,"type":"output","step":1,"stream":"std"#),
        Malformed
    );
    assert_eq!(unsupported(r#"{"type":"output"}"#), Malformed);
    assert_eq!(
        unsupported(r#"{"v":2,"at":1,"type":"output","step":1}"#),
        NewerVersion(2)
    );
    assert_eq!(
        unsupported(r#"{"v":1,"at":1,"type":"artifact.created","step":1}"#),
        UnknownType("artifact.created".into())
    );
    // Known since milestone 003: an incomplete record is invalid, not unknown.
    assert_eq!(
        unsupported(r#"{"v":1,"at":1,"type":"tool.proposed","step":1}"#),
        InvalidFields("call")
    );
    assert_eq!(
        unsupported(r#"{"v":1,"at":1,"type":"output","step":1,"stream":"tty","text":""}"#),
        InvalidFields("stream")
    );
    assert_eq!(
        unsupported(r#"{"v":1,"at":1,"type":"command.started","step":-1}"#),
        InvalidFields("step")
    );
}

#[test]
fn unknown_optional_fields_are_ignored() {
    let line = r#"{"v":1,"at":5,"type":"cancel.requested","step":4,"by":"someone"}"#;
    assert_eq!(
        decode(line),
        Decoded::Event {
            at: 5,
            event: Event::CancelRequested { step: 4 }
        }
    );
}

#[test]
fn lingering_is_optional_and_round_trips() {
    let exit = ExitFacts {
        code: None,
        signal: Some(9),
        forced: true,
        lingering: true,
    };
    let event = Event::CommandExited { step: 3, exit };
    let line = encode(&event, 9).to_string();
    assert!(line.contains("\"lingering\":true"), "{line}");
    assert_eq!(decode(&line), Decoded::Event { at: 9, event });
    let old = r#"{"v":1,"at":1,"type":"command.exited","step":1,"code":0,"signal":null}"#;
    match decode(old) {
        Decoded::Event {
            event: Event::CommandExited { exit, .. },
            ..
        } => assert!(!exit.lingering && !exit.forced),
        other => panic!("{other:?}"),
    }
}
