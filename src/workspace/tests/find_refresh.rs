use super::super::test_support::*;
use super::super::*;
use gpui_kit::TestAppContext;

#[gpui_kit::test]
fn output_refreshes_find_once_after_a_burst_and_leaves_no_idle_timer(cx: &mut TestAppContext) {
    let (view, cx, _, dir) = split_setup(cx, "find-refresh");
    let core = core_of(&view, cx, 0);
    let term = view.read_with(cx, |t, _| t.terminals[0].view.clone());
    cx.simulate_keystrokes(concat!(m!(), "f"));
    draw(cx);
    draw(cx);
    cx.simulate_input("refreshhit");
    draw(cx);
    // Drain the shell's initial prompt, which can arrive after Find opens.
    cx.executor().advance_clock(Duration::from_millis(150));
    cx.run_until_parked();
    assert_eq!(term.read_with(cx, |v, _| v.find_status()), Some((None, 0)));
    assert!(!term.read_with(cx, |v, _| v.find_refresh_pending()));

    core.write(b"printf 'refresh%s\\n' hit\r");
    wait_for(cx, "new output", |_| !core.search("refreshhit").is_empty());
    cx.run_until_parked();
    assert!(term.read_with(cx, |v, _| v.find_refresh_pending()));
    assert_eq!(term.read_with(cx, |v, _| v.find_status()), Some((None, 0)));
    // Another output wakeup shares the pending refresh instead of scanning immediately.
    draw(cx);
    core.write(b"printf 'refresh%s\\n' hit\r");
    wait_for(cx, "second output", |_| {
        core.search("refreshhit").len() == 2
    });
    cx.run_until_parked();
    assert_eq!(term.read_with(cx, |v, _| v.find_status()), Some((None, 0)));
    cx.executor().advance_clock(Duration::from_millis(150));
    cx.run_until_parked();
    assert_eq!(term.read_with(cx, |v, _| v.find_status()).unwrap().1, 2);
    assert!(!term.read_with(cx, |v, _| v.find_refresh_pending()));

    draw(cx);
    core.write(b"printf 'refresh%s\\n' hit\r");
    wait_for(cx, "third output", |_| core.search("refreshhit").len() == 3);
    cx.run_until_parked();
    assert!(term.read_with(cx, |v, _| v.find_refresh_pending()));
    cx.simulate_keystrokes("escape");
    assert!(!term.read_with(cx, |v, _| v.find_refresh_pending()));
    cx.executor().advance_clock(Duration::from_secs(1));
    draw(cx);
    assert!(term.read_with(cx, |v, _| v.find_status()).is_none());
    std::fs::remove_dir_all(dir).ok();
}
