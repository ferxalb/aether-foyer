use super::*;

#[test]
fn metadata_flood_is_bounded_and_exit_is_never_lost() {
    let (tx, rx) = channel();
    for i in 0..100_000 {
        tx.send(Msg::Title(Some(format!("title-{i}")))).unwrap();
        tx.send(Msg::ClipboardStore(format!("copy-{i}"))).unwrap();
        tx.send(Msg::ColorRequest(1, Arc::new(|_| String::new())))
            .unwrap();
        tx.send(Msg::Wakeup).unwrap();
        tx.send(Msg::Bell).unwrap();
    }
    tx.send(Msg::Exited(Exit { code: 7 })).unwrap();
    assert_eq!(tx.signal.len(), 1);
    assert_eq!(lock(&tx.pending).queries.len(), MAX_QUERIES);
    assert!(matches!(rx.try_recv(), Ok(Msg::Exited(Exit { code: 7 }))));
    let mut count = 1;
    let mut title = None;
    let mut clipboard = None;
    while let Ok(msg) = rx.try_recv() {
        count += 1;
        match msg {
            Msg::Title(t) => title = t,
            Msg::ClipboardStore(t) => clipboard = Some(t),
            _ => {}
        }
    }
    assert_eq!(count, MAX_QUERIES + 5);
    assert_eq!(title.as_deref(), Some("title-99999"));
    assert_eq!(clipboard.as_deref(), Some("copy-99999"));
}

#[test]
fn payload_limits_preserve_utf8_and_do_not_retain_large_title_allocations() {
    let (tx, rx) = channel();
    tx.send(Msg::Title(Some("界".repeat(MAX_TITLE_BYTES))))
        .unwrap();
    match rx.try_recv().unwrap() {
        Msg::Title(Some(t)) => {
            assert!(t.len() <= MAX_TITLE_BYTES);
            assert!(t.capacity() <= MAX_TITLE_BYTES);
            assert!(t.chars().all(|c| c == '界'));
        }
        _ => panic!("missing title"),
    }
    tx.send(Msg::ClipboardStore("x".repeat(MAX_CLIPBOARD_BYTES + 1)))
        .unwrap();
    assert!(rx.try_recv().is_err());
    tx.send(Msg::ClipboardStore("x".repeat(MAX_CLIPBOARD_BYTES)))
        .unwrap();
    assert!(matches!(rx.try_recv(), Ok(Msg::ClipboardStore(t)) if t.len() == MAX_CLIPBOARD_BYTES));
}

#[test]
fn a_busy_slot_cannot_starve_other_metadata() {
    let (tx, rx) = channel();
    tx.send(Msg::ClipboardStore("copy".into())).unwrap();
    let mut saw_clipboard = false;
    for _ in 0..5 {
        tx.send(Msg::Wakeup).unwrap();
        tx.send(Msg::Title(Some("busy".into()))).unwrap();
        saw_clipboard |= matches!(rx.try_recv(), Ok(Msg::ClipboardStore(_)));
    }
    assert!(saw_clipboard);
}

#[test]
fn receiver_drains_after_producers_close_and_rejects_after_receiver_drop() {
    let (tx, rx) = channel();
    tx.send(Msg::Title(None)).unwrap();
    drop(tx);
    assert!(matches!(rx.recv_blocking(), Ok(Msg::Title(None))));
    assert!(rx.recv_blocking().is_err());
    let (tx, rx) = channel();
    drop(rx);
    assert!(tx.send(Msg::Bell).is_err());
}

#[test]
fn concurrent_producer_wakes_a_blocking_receiver_repeatedly() {
    let (tx, rx) = channel();
    let (ack_tx, ack_rx) = std::sync::mpsc::channel();
    let worker = std::thread::spawn(move || {
        for i in 0..1000 {
            tx.send(Msg::Title(Some(i.to_string()))).unwrap();
            ack_rx
                .recv_timeout(std::time::Duration::from_secs(5))
                .unwrap();
        }
    });
    for i in 0..1000 {
        assert!(matches!(rx.recv_blocking(), Ok(Msg::Title(Some(t))) if t == i.to_string()));
        ack_tx.send(()).unwrap();
    }
    worker.join().unwrap();
}

#[test]
fn a_hidden_session_keeps_parsing_output_during_metadata_floods() {
    let (core, rx) = Core::spawn(&SpawnSpec {
        program: crate::terminal::posix_sh().into(),
        args: vec!["-c".into(), "i=0; while [ $i -lt 10000 ]; do printf '\\033]2;title-%s\\007\\033]4;1;?\\007' $i; i=$((i+1)); done; printf 'complete-marker'".into()],
        cwd: std::env::temp_dir(), env: vec![], cols: 80, rows: 24,
    }).unwrap();
    let start = std::time::Instant::now();
    while core.exit().is_none() || !core.text().contains("complete-marker") {
        assert!(start.elapsed() < std::time::Duration::from_secs(10));
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    // No consumer ran while output was parsed. Exit, latest title and paint wakeup survive.
    let mut count = 0;
    let mut exited = false;
    let mut latest = false;
    loop {
        match rx.try_recv() {
            Ok(msg) => {
                count += 1;
                exited |= matches!(msg, Msg::Exited(_));
                latest |= matches!(msg, Msg::Title(Some(t)) if t == "title-9999");
            }
            Err(_) if exited => break,
            Err(_) => {
                assert!(start.elapsed() < std::time::Duration::from_secs(10));
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
        }
    }
    assert!(exited && latest);
    assert!(count <= MAX_QUERIES + 3);
}

#[test]
fn repeated_titles_do_not_wake_the_ui_and_palette_discovery_fits() {
    let (tx, rx) = channel();
    tx.send(Msg::Title(Some("agent".into()))).unwrap();
    assert!(matches!(rx.try_recv(), Ok(Msg::Title(_))));
    assert!(rx.try_recv().is_err()); // consume the stale notification too
    for _ in 0..1000 {
        tx.send(Msg::Title(Some("agent".into()))).unwrap();
    }
    assert!(rx.try_recv().is_err());
    assert_eq!(tx.signal.len(), 0);
    for i in 0..259 {
        tx.send(Msg::ColorRequest(i, Arc::new(|_| String::new())))
            .unwrap();
    }
    for i in 0..259 {
        assert!(matches!(rx.try_recv(), Ok(Msg::ColorRequest(index, _)) if index == i));
    }
    assert!(rx.try_recv().is_err());
}
