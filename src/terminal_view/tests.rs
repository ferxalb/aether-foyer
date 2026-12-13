use super::palette::hsla;
use super::palette::{ANSI_DARK, rgb};
use super::*;
use gpui_kit::Modifiers;

/// Like a real key event: the layout's character rides along for plain and shifted keys.
fn ks(s: &'static str) -> Keystroke {
    let mut k = Keystroke::parse(s).unwrap();
    let m = k.modifiers;
    if k.key.chars().count() == 1 && !m.control && !m.alt && !m.platform {
        k.key_char = Some(if m.shift {
            k.key.to_uppercase()
        } else {
            k.key.clone()
        });
    }
    k
}
fn bytes(s: &'static str) -> Option<Vec<u8>> {
    key_bytes(&ks(s), TermMode::NONE)
}

#[test]
fn plain_text_and_named_keys() {
    assert_eq!(bytes("a"), Some(b"a".to_vec()));
    assert_eq!(bytes("shift-a"), Some(b"A".to_vec()));
    assert_eq!(bytes("enter"), Some(b"\r".to_vec()));
    assert_eq!(bytes("tab"), Some(b"\t".to_vec()));
    assert_eq!(bytes("shift-tab"), Some(b"\x1b[Z".to_vec()));
    assert_eq!(bytes("escape"), Some(vec![0x1b]));
    assert_eq!(bytes("backspace"), Some(vec![0x7f]));
    assert_eq!(bytes("space"), Some(b" ".to_vec()));
    assert_eq!(bytes("delete"), Some(b"\x1b[3~".to_vec()));
    assert_eq!(bytes("pageup"), Some(b"\x1b[5~".to_vec()));
    assert_eq!(bytes("f1"), Some(b"\x1bOP".to_vec()));
    assert_eq!(bytes("f5"), Some(b"\x1b[15~".to_vec()));
    assert_eq!(bytes("f12"), Some(b"\x1b[24~".to_vec()));
}

#[test]
fn control_and_option_chords() {
    assert_eq!(bytes("ctrl-c"), Some(vec![3]));
    assert_eq!(bytes("ctrl-d"), Some(vec![4]));
    assert_eq!(bytes("ctrl-l"), Some(vec![12]));
    assert_eq!(bytes("ctrl-["), Some(vec![27]));
    assert_eq!(bytes("ctrl-space"), Some(vec![0]));
    assert_eq!(bytes("alt-b"), Some(b"\x1bb".to_vec()));
    assert_eq!(bytes("alt-enter"), Some(b"\x1b\r".to_vec()));
    assert_eq!(bytes("alt-backspace"), Some(b"\x1b\x7f".to_vec()));
    assert_eq!(bytes("ctrl-left"), Some(b"\x1b[1;5D".to_vec()));
    assert_eq!(bytes("shift-up"), Some(b"\x1b[1;2A".to_vec()));
    assert_eq!(bytes("alt-delete"), Some(b"\x1b[3;3~".to_vec()));
}

#[test]
fn modified_enter_uses_csi_u_when_kitty_keyboard_protocol_is_active() {
    let kitty = TermMode::DISAMBIGUATE_ESC_CODES;
    assert_eq!(key_bytes(&ks("enter"), kitty), Some(b"\r".to_vec()));
    assert_eq!(
        key_bytes(&ks("shift-enter"), kitty),
        Some(b"\x1b[13;2u".to_vec())
    );
    assert_eq!(
        key_bytes(&ks("ctrl-enter"), kitty),
        Some(b"\x1b[13;5u".to_vec())
    );
    assert_eq!(
        key_bytes(&ks("alt-enter"), kitty),
        Some(b"\x1b[13;3u".to_vec())
    );
    // Without Kitty mode, plain and alt-enter keep legacy encoding.
    assert_eq!(bytes("shift-enter"), Some(b"\r".to_vec()));
    assert_eq!(bytes("alt-enter"), Some(b"\x1b\r".to_vec()));
}

#[test]
fn command_chords_are_never_terminal_input() {
    assert_eq!(bytes("cmd-k"), None);
    assert_eq!(bytes("cmd-c"), None);
    assert_eq!(bytes("cmd-left"), None);
}

#[test]
fn application_cursor_mode_changes_arrows_only_when_unmodified() {
    let app = TermMode::APP_CURSOR;
    assert_eq!(key_bytes(&ks("up"), app), Some(b"\x1bOA".to_vec()));
    assert_eq!(key_bytes(&ks("home"), app), Some(b"\x1bOH".to_vec()));
    assert_eq!(key_bytes(&ks("ctrl-up"), app), Some(b"\x1b[1;5A".to_vec()));
    assert_eq!(
        key_bytes(&ks("up"), TermMode::NONE),
        Some(b"\x1b[A".to_vec())
    );
}

#[test]
fn typed_text_uses_the_layouts_character_not_the_key() {
    let k = Keystroke {
        modifiers: Modifiers::default(),
        key: "a".into(),
        key_char: Some("é".into()),
    };
    assert_eq!(key_bytes(&k, TermMode::NONE), Some("é".as_bytes().to_vec()));
    let none = Keystroke {
        modifiers: Modifiers::default(),
        key: "capslock".into(),
        key_char: None,
    };
    assert_eq!(key_bytes(&none, TermMode::NONE), None);
}

#[test]
fn native_shift_events_work_without_a_synthetic_uppercase_character() {
    for key_char in [
        None,
        Some(String::new()),
        Some("a".into()),
        Some("A".into()),
    ] {
        let k = Keystroke {
            modifiers: Modifiers {
                shift: true,
                ..Modifiers::default()
            },
            key: "a".into(),
            key_char,
        };
        assert_eq!(key_bytes(&k, TermMode::NONE), Some(b"A".to_vec()));
    }
    let k = Keystroke {
        modifiers: Modifiers {
            shift: true,
            ..Modifiers::default()
        },
        key: "1".into(),
        key_char: Some("!".into()),
    };
    assert_eq!(key_bytes(&k, TermMode::NONE), Some(b"!".to_vec()));
    let unicode = Keystroke {
        key_char: Some("É".into()),
        ..k
    };
    assert_eq!(
        key_bytes(&unicode, TermMode::NONE),
        Some("É".as_bytes().to_vec())
    );
}

#[test]
fn paste_is_bracketed_only_when_requested_and_cannot_break_out() {
    assert_eq!(paste_bytes("a\nb\r\nc", TermMode::NONE), b"a\rb\rc");
    let p = paste_bytes("x\x1b[201~rm -rf /", TermMode::BRACKETED_PASTE);
    assert_eq!(p, b"\x1b[200~xrm -rf /\x1b[201~");
}

#[test]
fn mouse_reports_use_sgr_or_the_legacy_encoding() {
    assert_eq!(
        mouse_report(0, 4, 9, false, TermMode::SGR_MOUSE),
        Some(b"\x1b[<0;5;10M".to_vec())
    );
    assert_eq!(
        mouse_report(0, 4, 9, true, TermMode::SGR_MOUSE),
        Some(b"\x1b[<0;5;10m".to_vec())
    );
    assert_eq!(
        mouse_report(0, 4, 9, false, TermMode::NONE),
        Some(vec![0x1b, b'[', b'M', 32, 37, 42])
    );
    assert_eq!(
        mouse_report(0, 4, 9, true, TermMode::NONE),
        Some(vec![0x1b, b'[', b'M', 35, 37, 42])
    );
    assert_eq!(mouse_report(0, 300, 1, false, TermMode::NONE), None);
}

#[test]
fn colors_resolve_through_the_palette() {
    let pal = Palette {
        fg: hsla(rgb(1, 2, 3)),
        bg: hsla(rgb(9, 9, 9)),
        cursor: hsla(rgb(1, 2, 3)),
        selection: hsla(rgb(0, 0, 255)),
        find: hsla(rgb(255, 255, 0)),
        find_current: hsla(rgb(255, 128, 0)),
        ansi: ANSI_DARK,
    };
    let none = Default::default();
    assert_eq!(
        pal.resolve(AnsiColor::Spec(rgb(255, 0, 0)), &none, false),
        hsla(rgb(255, 0, 0))
    );
    assert_eq!(
        pal.resolve(AnsiColor::Named(NamedColor::Red), &none, false),
        hsla(ANSI_DARK[1])
    );
    assert_eq!(
        pal.resolve(AnsiColor::Named(NamedColor::Red), &none, true),
        hsla(ANSI_DARK[9]),
        "bold brightens"
    );
    assert_eq!(
        pal.resolve(AnsiColor::Indexed(196), &none, false),
        hsla(rgb(255, 0, 0))
    );
    assert_eq!(
        pal.resolve(AnsiColor::Indexed(232), &none, false),
        hsla(rgb(8, 8, 8))
    );
    assert_eq!(
        pal.resolve(AnsiColor::Named(NamedColor::Foreground), &none, false),
        pal.fg
    );
    assert_eq!(pal.query(257), rgb(9, 9, 9));
}
