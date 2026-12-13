use super::*;

// ---- keys -----------------------------------------------------------------

/// Bytes a keystroke sends to the PTY, or `None` when it is not terminal input.
/// ⌘-chords are app shortcuts and never reach the process.
pub fn key_bytes(ks: &Keystroke, mode: TermMode) -> Option<Vec<u8>> {
    encode_key(ks, mode, false)
}

pub(super) fn key_bytes_with_caps(
    ks: &Keystroke,
    mode: TermMode,
    caps_lock: bool,
) -> Option<Vec<u8>> {
    if caps_lock {
        encode_key(ks, mode, true)
    } else {
        key_bytes(ks, mode)
    }
}

fn encode_key(ks: &Keystroke, mode: TermMode, caps_lock: bool) -> Option<Vec<u8>> {
    let m = ks.modifiers;
    if m.platform {
        return None;
    }
    let md = 1 + m.shift as u8 + 2 * m.alt as u8 + 4 * m.control as u8;
    let esc = |mut v: Vec<u8>| {
        if m.alt {
            v.insert(0, 0x1b);
        }
        Some(v)
    };
    let csi = |final_byte: char| -> Vec<u8> {
        if md > 1 {
            format!("\x1b[1;{md}{final_byte}").into_bytes()
        } else if mode.contains(TermMode::APP_CURSOR) {
            format!("\x1bO{final_byte}").into_bytes()
        } else {
            format!("\x1b[{final_byte}").into_bytes()
        }
    };
    let tilde = |n: u8| -> Vec<u8> {
        if md > 1 {
            format!("\x1b[{n};{md}~")
        } else {
            format!("\x1b[{n}~")
        }
        .into_bytes()
    };
    let key = ks.key.as_str();
    match key {
        "enter" => {
            if md > 1 && mode.intersects(TermMode::KITTY_KEYBOARD_PROTOCOL) {
                return Some(format!("\x1b[13;{md}u").into_bytes());
            }
            return esc(b"\r".to_vec());
        }
        "tab" => {
            return if m.shift {
                Some(b"\x1b[Z".to_vec())
            } else {
                esc(b"\t".to_vec())
            };
        }
        "escape" => return esc(vec![0x1b]),
        "backspace" => return esc(vec![if m.control { 0x08 } else { 0x7f }]),
        "space" if m.control => return esc(vec![0]),
        "space" => return esc(b" ".to_vec()),
        "up" => return Some(csi('A')),
        "down" => return Some(csi('B')),
        "right" => return Some(csi('C')),
        "left" => return Some(csi('D')),
        "home" => return Some(csi('H')),
        "end" => return Some(csi('F')),
        "insert" => return Some(tilde(2)),
        "delete" => return Some(tilde(3)),
        "pageup" => return Some(tilde(5)),
        "pagedown" => return Some(tilde(6)),
        "f1" | "f2" | "f3" | "f4" => {
            let c = ['P', 'Q', 'R', 'S'][(key.as_bytes()[1] - b'1') as usize];
            return Some(if md > 1 {
                format!("\x1b[1;{md}{c}").into_bytes()
            } else {
                format!("\x1bO{c}").into_bytes()
            });
        }
        "f5" => return Some(tilde(15)),
        "f6" => return Some(tilde(17)),
        "f7" => return Some(tilde(18)),
        "f8" => return Some(tilde(19)),
        "f9" => return Some(tilde(20)),
        "f10" => return Some(tilde(21)),
        "f11" => return Some(tilde(23)),
        "f12" => return Some(tilde(24)),
        _ => {}
    }
    let mut chars = key.chars();
    let (Some(c), None) = (chars.next(), chars.next()) else {
        return None;
    };
    if m.control {
        let byte = match c {
            'a'..='z' => c as u8 - b'a' + 1,
            'A'..='Z' => c as u8 - b'A' + 1,
            '@' | '2' | ' ' => 0,
            '[' | '3' => 27,
            '\\' | '4' => 28,
            ']' | '5' => 29,
            '^' | '6' => 30,
            '_' | '/' | '7' => 31,
            '?' | '8' => 127,
            _ => return None,
        };
        return esc(vec![byte]);
    }
    if m.alt {
        // Option acts as Meta (ESC prefix), which is what readline and TUIs expect.
        let base = if m.shift {
            c.to_uppercase().next().unwrap_or(c)
        } else {
            c
        };
        return esc(base.to_string().into_bytes());
    }
    // Some native/forwarded Shift events omit key_char or carry an unshifted ASCII
    // letter. Keep layout-resolved Unicode/symbols, and fall back to the logical key.
    let text = ks
        .key_char
        .as_deref()
        .filter(|s| !s.is_empty())
        .unwrap_or(key);
    if text.is_empty() || text.chars().any(char::is_control) {
        return None;
    }
    if (m.shift || caps_lock) && text.len() == 1 && text.as_bytes()[0].is_ascii_alphabetic() {
        Some(if m.shift ^ caps_lock {
            text.to_ascii_uppercase().into_bytes()
        } else {
            text.to_ascii_lowercase().into_bytes()
        })
    } else {
        Some(text.as_bytes().to_vec())
    }
}

/// Wraps pasted text the way the running program asked for.
pub fn paste_bytes(text: &str, mode: TermMode) -> Vec<u8> {
    if mode.contains(TermMode::BRACKETED_PASTE) {
        // The end marker inside the payload would let pasted text escape the paste.
        let safe = text.replace("\x1b[201~", "").replace('\x1b', "");
        let mut out = b"\x1b[200~".to_vec();
        out.extend(safe.into_bytes());
        out.extend(b"\x1b[201~");
        out
    } else {
        text.replace("\r\n", "\r").replace('\n', "\r").into_bytes()
    }
}

/// An xterm mouse report (SGR when the program enabled it, else the legacy encoding).
pub fn mouse_report(
    button: u8,
    col: usize,
    row: usize,
    release: bool,
    mode: TermMode,
) -> Option<Vec<u8>> {
    if mode.contains(TermMode::SGR_MOUSE) {
        let end = if release { 'm' } else { 'M' };
        Some(format!("\x1b[<{button};{};{}{end}", col + 1, row + 1).into_bytes())
    } else {
        let b = if release { 3 } else { button };
        let (x, y) = (col + 1 + 32, row + 1 + 32);
        // The legacy encoding cannot address cells past column/row 223.
        if x > 255 || y > 255 {
            return None;
        }
        Some(vec![0x1b, b'[', b'M', 32 + b, x as u8, y as u8])
    }
}
