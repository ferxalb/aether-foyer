//! The GPUI side of a terminal session: paints the VT grid, turns keys, mouse and scroll into
//! bytes for the PTY, and handles selection and the clipboard. The grid itself belongs to
//! `alacritty_terminal`; nothing here parses escape sequences.

use std::{cell::Cell, rc::Rc, sync::Arc, time::Instant};

use alacritty_terminal::{
    grid::{Dimensions, Scroll},
    index::{Column, Line, Point as GridPoint, Side},
    selection::{Selection, SelectionType},
    term::{TermMode, cell::Flags},
    vte::ansi::{Color as AnsiColor, CursorShape, NamedColor, Rgb},
};
use gpui_kit::{
    App, AppContext as _, ClipboardItem, Context, Entity, EventEmitter, FocusHandle, Focusable,
    Hsla, InteractiveElement as _, IntoElement, KeyDownEvent, Keystroke, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement as _, Pixels, Point, Render,
    ScrollEvent, SharedString, StatefulInteractiveElement as _, StrikethroughStyle, Styled as _,
    Subscription, Task, TextAlign, TextRun, UnderlineStyle, Window, actions, canvas, div, fill,
    font, point, px, size,
};

use crate::icons::{HugeIcon, hugeicon};
use crate::terminal::{Core, Exit, Match, Msg};
use crate::ui::{
    input::{Input, InputEvent, InputState},
    theme::UiTheme,
};

actions!(terminal, [SendTab, SendBackTab, Find, FindNext, FindPrev]);

pub const FONT_SIZE: f32 = 13.;

/// The workspace listens for these to refresh its tabs.
pub enum TerminalEvent {
    /// Title or process state changed.
    Changed,
    /// The user asked (from the exit banner) to start the same command again.
    Restart,
    /// The user asked to close this session.
    Close,
    /// This terminal took the keyboard (a click, or focus moved here).
    Focused,
}

// ---- keys -----------------------------------------------------------------

/// Bytes a keystroke sends to the PTY, or `None` when it is not terminal input.
/// ⌘-chords are app shortcuts and never reach the process.
pub fn key_bytes(ks: &Keystroke, mode: TermMode) -> Option<Vec<u8>> {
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
        "enter" => return esc(b"\r".to_vec()),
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
    ks.key_char
        .as_ref()
        .filter(|s| !s.is_empty() && !s.chars().any(char::is_control))
        .map(|s| s.clone().into_bytes())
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

// ---- colors ----------------------------------------------------------------

#[derive(Clone)]
pub struct Palette {
    pub fg: Hsla,
    pub bg: Hsla,
    pub cursor: Hsla,
    pub selection: Hsla,
    /// Background of search matches, and of the match being looked at.
    pub find: Hsla,
    pub find_current: Hsla,
    pub ansi: [Rgb; 16],
}

const fn rgb(r: u8, g: u8, b: u8) -> Rgb {
    Rgb { r, g, b }
}

const ANSI_DARK: [Rgb; 16] = [
    rgb(0x1f, 0x1f, 0x23),
    rgb(0xf2, 0x5f, 0x5c),
    rgb(0x5f, 0xd3, 0x8d),
    rgb(0xe9, 0xc4, 0x6a),
    rgb(0x6c, 0xa4, 0xf8),
    rgb(0xc0, 0x8b, 0xf0),
    rgb(0x5f, 0xd1, 0xd1),
    rgb(0xd4, 0xd4, 0xd8),
    rgb(0x6b, 0x6b, 0x75),
    rgb(0xff, 0x7b, 0x78),
    rgb(0x7e, 0xe8, 0xa8),
    rgb(0xf5, 0xd8, 0x8a),
    rgb(0x8f, 0xbc, 0xff),
    rgb(0xd4, 0xa8, 0xff),
    rgb(0x84, 0xe6, 0xe6),
    rgb(0xfa, 0xfa, 0xfa),
];
const ANSI_LIGHT: [Rgb; 16] = [
    rgb(0x24, 0x24, 0x2a),
    rgb(0xc4, 0x2b, 0x2b),
    rgb(0x1f, 0x8a, 0x4c),
    rgb(0x9a, 0x6b, 0x00),
    rgb(0x1f, 0x5f, 0xd1),
    rgb(0x8a, 0x3f, 0xc7),
    rgb(0x0e, 0x7f, 0x8a),
    rgb(0x8a, 0x8a, 0x94),
    rgb(0x55, 0x55, 0x5f),
    rgb(0xd9, 0x3c, 0x3c),
    rgb(0x23, 0xa0, 0x5a),
    rgb(0xb0, 0x7d, 0x00),
    rgb(0x2f, 0x72, 0xe6),
    rgb(0xa0, 0x55, 0xdd),
    rgb(0x16, 0x95, 0xa1),
    rgb(0x3a, 0x3a, 0x42),
];

fn hsla(c: Rgb) -> Hsla {
    gpui_kit::rgb(((c.r as u32) << 16) | ((c.g as u32) << 8) | c.b as u32).into()
}

fn to_rgb(c: Hsla) -> Rgb {
    let c: gpui_kit::Rgba = c.into();
    let q = |v: f32| (v.clamp(0., 1.) * 255.).round() as u8;
    rgb(q(c.r), q(c.g), q(c.b))
}

impl Palette {
    pub fn from_theme(theme: &UiTheme) -> Self {
        let c = &theme.colors;
        let bg: Hsla = c.background.into();
        let light = bg.l > 0.5;
        Self {
            fg: c.foreground.into(),
            bg,
            cursor: c.foreground.into(),
            selection: Hsla::from(c.primary).opacity(0.35),
            find: Hsla::from(c.warning).opacity(0.38),
            find_current: Hsla::from(c.warning).opacity(0.95),
            ansi: if light { ANSI_LIGHT } else { ANSI_DARK },
        }
    }

    /// Resolves a VT color. `overrides` are colors the program changed at runtime (OSC 4/10/11).
    pub fn resolve(
        &self,
        color: AnsiColor,
        overrides: &alacritty_terminal::term::color::Colors,
        bold: bool,
    ) -> Hsla {
        match color {
            AnsiColor::Spec(rgb) => hsla(rgb),
            AnsiColor::Indexed(i) => self.indexed(i as usize, overrides, bold),
            AnsiColor::Named(n) => match n {
                NamedColor::Foreground | NamedColor::BrightForeground => {
                    overrides[256].map(hsla).unwrap_or(self.fg)
                }
                NamedColor::DimForeground => {
                    overrides[256].map(hsla).unwrap_or(self.fg).opacity(0.7)
                }
                NamedColor::Background => overrides[257].map(hsla).unwrap_or(self.bg),
                NamedColor::Cursor => overrides[258].map(hsla).unwrap_or(self.cursor),
                n => {
                    let i = n as usize;
                    // Dim variants (261+) map onto the normal 0-7 colors, faded.
                    if i >= NamedColor::DimBlack as usize {
                        let base = i - NamedColor::DimBlack as usize;
                        return self.indexed(base, overrides, false).opacity(0.7);
                    }
                    self.indexed(i, overrides, bold)
                }
            },
        }
    }

    fn indexed(
        &self,
        i: usize,
        overrides: &alacritty_terminal::term::color::Colors,
        bold: bool,
    ) -> Hsla {
        // Bold text in the eight base colors uses the bright variant, as classic terminals do.
        let i = if bold && i < 8 { i + 8 } else { i };
        if let Some(c) = overrides[i] {
            return hsla(c);
        }
        match i {
            0..=15 => hsla(self.ansi[i]),
            16..=231 => {
                let n = i - 16;
                let level = |v: usize| if v == 0 { 0 } else { (55 + v * 40) as u8 };
                hsla(rgb(level(n / 36), level(n / 6 % 6), level(n % 6)))
            }
            232..=255 => {
                let v = (8 + (i - 232) * 10) as u8;
                hsla(rgb(v, v, v))
            }
            _ => self.fg,
        }
    }

    /// Colors the engine may ask about (OSC 10/11/12 and indexed colors), for query replies.
    pub fn query(&self, index: usize) -> Rgb {
        match index {
            0..=15 => self.ansi[index],
            256 => to_rgb(self.fg),
            257 => to_rgb(self.bg),
            258 => to_rgb(self.cursor),
            _ => to_rgb(self.indexed(index, &Default::default(), false)),
        }
    }
}

// ---- the view -------------------------------------------------------------

/// Where the grid sits in the window; written while painting, read by mouse handlers.
#[derive(Clone, Copy, Default)]
struct Layout {
    origin: Point<Pixels>,
    cell_w: f32,
    cell_h: f32,
    cols: usize,
    rows: usize,
}

/// The find bar of one terminal: what was typed and what it matches in the scrollback.
struct FindState {
    input: Entity<InputState>,
    query: String,
    matches: Rc<Vec<Match>>,
    current: Option<usize>,
    _subs: Vec<Subscription>,
}

pub struct TerminalView {
    core: Arc<Core>,
    find: Option<FindState>,
    focus: FocusHandle,
    layout: Rc<Cell<Layout>>,
    palette: Rc<Cell<Option<Palette>>>,
    title: Option<String>,
    exited: Option<Exit>,
    scroll_remainder: f32,
    selecting: bool,
    clicks: (Instant, usize),
    drag_button: Option<MouseButton>,
    /// Shown in the exit banner so "Restart" says what it will run.
    pub command_label: SharedString,
    _task: Task<()>,
    _subs: Vec<Subscription>,
}

impl EventEmitter<TerminalEvent> for TerminalView {}

impl Focusable for TerminalView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl TerminalView {
    pub fn new(
        core: Arc<Core>,
        rx: async_channel::Receiver<Msg>,
        command_label: SharedString,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus = cx.focus_handle();
        let layout: Rc<Cell<Layout>> = Rc::default();
        let palette: Rc<Cell<Option<Palette>>> = Rc::default();
        let subs = vec![
            cx.on_focus(&focus, window, |this, _, cx| {
                this.focus_report(true);
                cx.emit(TerminalEvent::Focused);
                cx.notify();
            }),
            cx.on_blur(&focus, window, |this, _, cx| {
                this.focus_report(false);
                cx.notify();
            }),
        ];
        let reply_core = core.clone();
        let reply_layout = layout.clone();
        let reply_palette = palette.clone();
        let task = cx.spawn(async move |this, cx| {
            while let Ok(msg) = rx.recv().await {
                let core = reply_core.clone();
                let alive = this
                    .update(cx, |this, cx| {
                        match msg {
                            Msg::Wakeup => {
                                // New output can add matches or push old ones out of history.
                                this.refind(false, cx);
                                cx.notify();
                            }
                            Msg::Title(t) => {
                                this.title = t;
                                cx.emit(TerminalEvent::Changed);
                            }
                            Msg::Bell => {}
                            Msg::ClipboardStore(text) => {
                                cx.write_to_clipboard(ClipboardItem::new_string(text))
                            }
                            Msg::ColorRequest(i, format) => {
                                if let Some(p) = reply_palette.take() {
                                    core.write(format(p.query(i)).as_bytes());
                                    reply_palette.set(Some(p));
                                }
                            }
                            Msg::SizeRequest(format) => {
                                let l = reply_layout.get();
                                let (cols, rows, ..) = core.size();
                                core.write(
                                    format(alacritty_terminal::event::WindowSize {
                                        num_lines: rows,
                                        num_cols: cols,
                                        cell_width: l.cell_w as u16,
                                        cell_height: l.cell_h as u16,
                                    })
                                    .as_bytes(),
                                );
                            }
                            Msg::Exited(status) => {
                                this.exited = Some(status);
                                cx.emit(TerminalEvent::Changed);
                                cx.notify();
                            }
                        }
                    })
                    .is_ok();
                if !alive {
                    break;
                }
            }
        });
        Self {
            core,
            find: None,
            focus,
            layout,
            palette,
            title: None,
            exited: None,
            scroll_remainder: 0.,
            selecting: false,
            clicks: (Instant::now(), 0),
            drag_button: None,
            command_label,
            _task: task,
            _subs: subs,
        }
    }

    pub fn core(&self) -> &Arc<Core> {
        &self.core
    }
    pub fn title(&self) -> Option<&str> {
        self.title.as_deref().filter(|t| !t.trim().is_empty())
    }
    pub fn exited(&self) -> Option<Exit> {
        self.exited
    }

    /// Whether the program asked for mouse events (then a right click belongs to it).
    pub fn reports_mouse(&self) -> bool {
        self.mode().intersects(TermMode::MOUSE_MODE)
    }

    /// (position of the current match, number of matches) while the find bar is open.
    #[cfg(test)]
    pub fn find_status(&self) -> Option<(Option<usize>, usize)> {
        self.find.as_ref().map(|f| (f.current, f.matches.len()))
    }

    /// Opens the find bar (or refocuses it), seeded with a one-line selection.
    pub fn open_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.find.is_none() {
            let input = cx.new(|cx| InputState::new(window, cx).placeholder("Find in scrollback"));
            let subs = vec![
                cx.subscribe_in(&input, window, |this, _, event, _, cx| match event {
                    InputEvent::Change => this.refind(true, cx),
                    InputEvent::PressEnter { shift, .. } => {
                        this.find_step(if *shift { -1 } else { 1 }, cx)
                    }
                    _ => {}
                }),
            ];
            self.find = Some(FindState {
                input,
                query: String::new(),
                matches: Rc::default(),
                current: None,
                _subs: subs,
            });
            if let Some(text) = self
                .core
                .with_term(|t| t.selection_to_string())
                .filter(|t| !t.is_empty() && !t.contains('\n'))
            {
                self.find
                    .as_ref()
                    .unwrap()
                    .input
                    .update(cx, |i, cx| i.set_value(text, window, cx));
            }
            self.refind(true, cx);
        }
        let input = self.find.as_ref().unwrap().input.clone();
        window.defer(cx, move |window, cx| {
            input.update(cx, |i, cx| i.focus(window, cx))
        });
        cx.notify();
    }

    pub fn close_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.find.take().is_some() {
            window.focus(&self.focus, cx);
            cx.notify();
        }
    }

    /// Searches again. With `jump`, lands on the match nearest the top of the view.
    fn refind(&mut self, jump: bool, cx: &mut Context<Self>) {
        let Some(find) = self.find.as_mut() else {
            return;
        };
        let query = find.input.read(cx).value().to_string();
        // Only a different query moves the current match; the same one just refreshes the list.
        let jump = jump && query != find.query;
        let matches = self.core.search(&query);
        find.query = query;
        let top = -(self.core.with_term(|t| t.grid().display_offset()) as i32);
        find.current = if matches.is_empty() {
            None
        } else if jump || find.current.is_none() {
            Some(
                matches
                    .iter()
                    .position(|m| m.line >= top)
                    .unwrap_or(matches.len() - 1),
            )
        } else {
            find.current.map(|c| c.min(matches.len() - 1))
        };
        find.matches = Rc::new(matches);
        if let (true, Some(i)) = (jump, find.current) {
            self.core.reveal(find.matches[i].line);
        }
        cx.notify();
    }

    pub fn find_step(&mut self, delta: isize, cx: &mut Context<Self>) {
        let Some(find) = self.find.as_mut() else {
            return;
        };
        let n = find.matches.len() as isize;
        if n == 0 {
            return;
        }
        let next = (find.current.map_or(0, |c| c as isize) + delta).rem_euclid(n) as usize;
        find.current = Some(next);
        self.core.reveal(find.matches[next].line);
        cx.notify();
    }

    fn mode(&self) -> TermMode {
        self.core.with_term(|t| *t.mode())
    }

    fn focus_report(&self, focused: bool) {
        if self.mode().contains(TermMode::FOCUS_IN_OUT) {
            self.core.write(if focused { b"\x1b[I" } else { b"\x1b[O" });
        }
    }

    /// Sends typed input, jumping back to the live screen first like any terminal.
    fn send(&mut self, bytes: &[u8], cx: &mut Context<Self>) {
        if self.exited.is_some() {
            return;
        }
        self.core.with_term(|t| {
            if t.grid().display_offset() > 0 {
                t.scroll_display(Scroll::Bottom);
            }
            t.selection = None;
        });
        self.core.write(bytes);
        cx.notify();
    }

    pub fn paste(&mut self, cx: &mut Context<Self>) {
        if let Some(text) = cx.read_from_clipboard().and_then(|c| c.text()) {
            let bytes = paste_bytes(&text, self.mode());
            self.send(&bytes, cx);
        }
    }

    pub fn copy_selection(&mut self, cx: &mut Context<Self>) -> bool {
        match self
            .core
            .with_term(|t| t.selection_to_string())
            .filter(|s| !s.is_empty())
        {
            Some(text) => {
                cx.write_to_clipboard(ClipboardItem::new_string(text));
                true
            }
            None => false,
        }
    }

    pub fn has_selection(&self) -> bool {
        self.core
            .with_term(|t| t.selection_to_string().is_some_and(|s| !s.is_empty()))
    }

    fn on_key_down(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let ks = &ev.keystroke;
        let m = ks.modifiers;
        if !self.focus.is_focused(window) {
            // The key came from the find bar inside this view: it is not terminal input.
            if self.find.is_some() && ks.key == "escape" {
                self.close_find(window, cx);
                cx.stop_propagation();
            }
            return;
        }
        if self.find.is_some() && ks.key == "escape" && !m.platform {
            self.close_find(window, cx);
            cx.stop_propagation();
            return;
        }
        // ⌘C/⌘V on macOS; Ctrl-Shift-C/V elsewhere so Ctrl-C still interrupts.
        let chord = if cfg!(target_os = "macos") {
            m.platform && !m.shift
        } else {
            m.control && m.shift
        };
        if chord && (ks.key == "c" || ks.key == "v") {
            if ks.key == "c" {
                self.copy_selection(cx);
            } else {
                self.paste(cx);
            }
            cx.stop_propagation();
            return;
        }
        if let Some(bytes) = key_bytes(ks, self.mode()) {
            self.send(&bytes, cx);
            cx.stop_propagation();
        }
    }

    fn cell_at(&self, pos: Point<Pixels>) -> (usize, usize, Side) {
        let l = self.layout.get();
        let x = (f32::from(pos.x) - f32::from(l.origin.x)).max(0.);
        let y = (f32::from(pos.y) - f32::from(l.origin.y)).max(0.);
        let col = ((x / l.cell_w.max(1.)) as usize).min(l.cols.saturating_sub(1));
        let row = ((y / l.cell_h.max(1.)) as usize).min(l.rows.saturating_sub(1));
        let side = if x % l.cell_w.max(1.) < l.cell_w / 2. {
            Side::Left
        } else {
            Side::Right
        };
        (col, row, side)
    }

    fn reporting(&self, shift: bool) -> bool {
        !shift && self.mode().intersects(TermMode::MOUSE_MODE)
    }

    fn mouse_mods(m: gpui_kit::Modifiers) -> u8 {
        4 * m.shift as u8 + 8 * m.alt as u8 + 16 * m.control as u8
    }

    fn on_mouse_down(&mut self, ev: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        let (col, row, side) = self.cell_at(ev.position);
        if self.reporting(ev.modifiers.shift) {
            let b = match ev.button {
                MouseButton::Left => 0,
                MouseButton::Middle => 1,
                MouseButton::Right => 2,
                _ => return,
            };
            self.drag_button = Some(ev.button);
            if let Some(r) = mouse_report(
                b + Self::mouse_mods(ev.modifiers),
                col,
                row,
                false,
                self.mode(),
            ) {
                self.core.write(&r);
            }
            return;
        }
        if ev.button != MouseButton::Left {
            return;
        }
        self.clicks = if self.clicks.0.elapsed().as_millis() < 400 {
            (Instant::now(), self.clicks.1 % 3 + 1)
        } else {
            (Instant::now(), 1)
        };
        let ty = match self.clicks.1 {
            2 => SelectionType::Semantic,
            3 => SelectionType::Lines,
            _ => SelectionType::Simple,
        };
        self.core.with_term(|t| {
            let p = GridPoint::new(
                Line(row as i32 - t.grid().display_offset() as i32),
                Column(col),
            );
            t.selection = Some(Selection::new(ty, p, side));
        });
        self.selecting = true;
        cx.notify();
    }

    fn on_mouse_move(&mut self, ev: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        let (col, row, side) = self.cell_at(ev.position);
        if self.reporting(ev.modifiers.shift) {
            let mode = self.mode();
            let wants = mode.contains(TermMode::MOUSE_MOTION)
                || (mode.contains(TermMode::MOUSE_DRAG) && self.drag_button.is_some());
            if wants {
                let b = match self.drag_button {
                    Some(MouseButton::Left) => 0,
                    Some(MouseButton::Middle) => 1,
                    Some(MouseButton::Right) => 2,
                    _ => 3,
                };
                if let Some(r) = mouse_report(
                    32 + b + Self::mouse_mods(ev.modifiers),
                    col,
                    row,
                    false,
                    mode,
                ) {
                    self.core.write(&r);
                }
            }
            return;
        }
        if self.selecting && ev.pressed_button == Some(MouseButton::Left) {
            self.core.with_term(|t| {
                let off = t.grid().display_offset() as i32;
                if let Some(s) = t.selection.as_mut() {
                    s.update(GridPoint::new(Line(row as i32 - off), Column(col)), side);
                }
            });
            cx.notify();
        }
    }

    fn on_mouse_up(&mut self, ev: &MouseUpEvent, _: &mut Window, cx: &mut Context<Self>) {
        let (col, row, _) = self.cell_at(ev.position);
        if let Some(button) = self.drag_button.take() {
            if self.reporting(ev.modifiers.shift) {
                let b = match button {
                    MouseButton::Left => 0,
                    MouseButton::Middle => 1,
                    _ => 2,
                };
                if let Some(r) = mouse_report(
                    b + Self::mouse_mods(ev.modifiers),
                    col,
                    row,
                    true,
                    self.mode(),
                ) {
                    self.core.write(&r);
                }
                return;
            }
        }
        if self.selecting {
            self.selecting = false;
            // A click without a drag leaves no selection behind.
            if self.clicks.1 == 1 && !self.has_selection() {
                self.core.with_term(|t| t.selection = None);
            }
            cx.notify();
        }
    }

    fn on_scroll(&mut self, ev: &ScrollEvent, _: &mut Window, cx: &mut Context<Self>) {
        let l = self.layout.get();
        let dy = f32::from(ev.delta.pixel_delta(px(l.cell_h.max(1.))).y);
        self.scroll_remainder += dy / l.cell_h.max(1.);
        let lines = self.scroll_remainder.trunc() as i32;
        if lines == 0 {
            return;
        }
        self.scroll_remainder -= lines as f32;
        let mode = self.mode();
        let (col, row, _) = self.cell_at(ev.position);
        if self.reporting(ev.modifiers.shift) {
            // Wheel up is button 64, down 65; positive `lines` scrolls toward history (up).
            let b = if lines > 0 { 64 } else { 65 } + Self::mouse_mods(ev.modifiers);
            for _ in 0..lines.unsigned_abs() {
                if let Some(r) = mouse_report(b, col, row, false, mode) {
                    self.core.write(&r);
                }
            }
        } else if mode.contains(TermMode::ALT_SCREEN) && mode.contains(TermMode::ALTERNATE_SCROLL) {
            let key = match (lines > 0, mode.contains(TermMode::APP_CURSOR)) {
                (true, true) => "\x1bOA",
                (true, false) => "\x1b[A",
                (false, true) => "\x1bOB",
                (false, false) => "\x1b[B",
            };
            for _ in 0..lines.unsigned_abs() {
                self.core.write(key.as_bytes());
            }
        } else {
            self.core
                .with_term(|t| t.scroll_display(Scroll::Delta(lines)));
            cx.notify();
        }
    }
}

// ---- painting ---------------------------------------------------------------

struct PaintCell {
    col: usize,
    line: usize,
    ch: char,
    fg: Hsla,
    bg: Option<Hsla>,
    flags: Flags,
}

struct Snapshot {
    cells: Vec<PaintCell>,
    cursor: Option<(usize, usize, CursorShape, bool)>,
}

/// Search matches to paint, and which one is current.
#[derive(Clone, Default)]
struct Highlights {
    matches: Rc<Vec<Match>>,
    current: Option<usize>,
}

fn snapshot(core: &Core, pal: &Palette, focused: bool, hl: &Highlights) -> Snapshot {
    core.with_term(|term| {
        let content = term.renderable_content();
        let colors = content.colors;
        let offset = content.display_offset as i32;
        let selection = content.selection;
        let mut cells = Vec::with_capacity(term.columns() * term.screen_lines());
        for indexed in content.display_iter {
            let cell = indexed.cell;
            let line = indexed.point.line.0 + offset;
            if line < 0 {
                continue;
            }
            let bold = cell.flags.contains(Flags::BOLD);
            let mut fg = pal.resolve(cell.fg, colors, bold);
            let mut bg = match cell.bg {
                AnsiColor::Named(NamedColor::Background) => None,
                other => Some(pal.resolve(other, colors, false)),
            };
            if cell.flags.contains(Flags::INVERSE) {
                let old_bg = bg.unwrap_or(pal.bg);
                bg = Some(fg);
                fg = old_bg;
            }
            if cell.flags.contains(Flags::DIM) {
                fg = fg.opacity(0.7);
            }
            if cell.flags.contains(Flags::HIDDEN) {
                fg = bg.unwrap_or(pal.bg);
            }
            if selection.is_some_and(|s| s.contains(indexed.point)) {
                bg = Some(match bg {
                    Some(b) => b.blend(pal.selection),
                    None => pal.bg.blend(pal.selection),
                });
            }
            cells.push(PaintCell {
                col: indexed.point.column.0,
                line: line as usize,
                ch: cell.c,
                fg,
                bg,
                flags: cell.flags,
            });
        }
        let (columns, rows) = (term.columns(), term.screen_lines() as i32);
        for (i, m) in hl.matches.iter().enumerate() {
            let line = m.line + offset;
            if !(0..rows).contains(&line) {
                continue;
            }
            let current = hl.current == Some(i);
            for col in m.col..(m.col + m.cells).min(columns) {
                if let Some(c) = cells
                    .get_mut(line as usize * columns + col)
                    .filter(|c| c.line == line as usize && c.col == col)
                {
                    c.bg = Some(if current {
                        pal.find_current
                    } else {
                        c.bg.unwrap_or(pal.bg).blend(pal.find)
                    });
                    if current {
                        c.fg = pal.bg;
                    }
                }
            }
        }
        let mut cursor = None;
        if content.mode.contains(TermMode::SHOW_CURSOR) {
            let p = content.cursor.point;
            let line = p.line.0 + offset;
            if line >= 0
                && (line as usize) < term.screen_lines()
                && content.cursor.shape != CursorShape::Hidden
            {
                let wide = cells
                    .get(line as usize * columns + p.column.0)
                    .is_some_and(|c| {
                        c.line == line as usize
                            && c.col == p.column.0
                            && c.flags.contains(Flags::WIDE_CHAR)
                    });
                cursor = Some((p.column.0, line as usize, content.cursor.shape, wide));
            }
        }
        // A block cursor repaints its glyph in the background color for contrast.
        if let (Some((col, line, CursorShape::Block, _)), true) = (cursor, focused) {
            if let Some(c) = cells
                .get_mut(line * columns + col)
                .filter(|c| c.line == line && c.col == col)
            {
                c.fg = pal.bg;
            }
        }
        Snapshot { cells, cursor }
    })
}

fn paint_grid(
    core: &Core,
    pal: &Palette,
    focused: bool,
    hl: &Highlights,
    l: Layout,
    family: SharedString,
    window: &mut Window,
    cx: &mut App,
) {
    let snap = snapshot(core, pal, focused, hl);
    let (cw, ch) = (px(l.cell_w), px(l.cell_h));
    let at = |col: usize, line: usize| {
        point(l.origin.x + cw * col as f32, l.origin.y + ch * line as f32)
    };
    let font_size = px(FONT_SIZE);

    // Backgrounds, merged per row into spans of one color.
    let mut span: Option<(usize, usize, usize, Hsla)> = None; // line, start col, end col (exclusive), color
    let flush = |span: &mut Option<(usize, usize, usize, Hsla)>, window: &mut Window| {
        if let Some((line, a, b, color)) = span.take() {
            let o = at(a, line);
            window.paint_quad(fill(
                gpui_kit::Bounds {
                    origin: o,
                    size: size(cw * (b - a) as f32, ch),
                },
                color,
            ));
        }
    };
    for c in &snap.cells {
        match (c.bg, span) {
            (Some(color), Some((line, a, b, sc)))
                if line == c.line && b == c.col && sc == color =>
            {
                span = Some((line, a, c.col + 1, sc));
            }
            (Some(color), _) => {
                flush(&mut span, window);
                span = Some((c.line, c.col, c.col + 1, color));
            }
            (None, _) => flush(&mut span, window),
        }
    }
    flush(&mut span, window);

    // Cursor body goes under the text so a block cursor reads as an inverted cell.
    if let Some((col, line, shape, wide)) = snap.cursor {
        let w = if wide { cw * 2. } else { cw };
        let o = at(col, line);
        let color = pal.cursor;
        let bounds = |x: Pixels, y: Pixels, w: Pixels, h: Pixels| gpui_kit::Bounds {
            origin: point(x, y),
            size: size(w, h),
        };
        let t = px(1.5);
        match (shape, focused) {
            (CursorShape::Block, true) => window.paint_quad(fill(bounds(o.x, o.y, w, ch), color)),
            (CursorShape::Underline, _) => {
                window.paint_quad(fill(bounds(o.x, o.y + ch - t * 1.5, w, t * 1.5), color))
            }
            (CursorShape::Beam, _) => window.paint_quad(fill(bounds(o.x, o.y, t * 1.5, ch), color)),
            // Unfocused (or hollow) block: outline only, so it is clear where input will not go.
            _ => {
                window.paint_quad(fill(bounds(o.x, o.y, w, t), color));
                window.paint_quad(fill(bounds(o.x, o.y + ch - t, w, t), color));
                window.paint_quad(fill(bounds(o.x, o.y, t, ch), color));
                window.paint_quad(fill(bounds(o.x + w - t, o.y, t, ch), color));
            }
        }
    }

    // Text: contiguous cells with one style become one shaped run, pinned to the cell grid.
    struct Run {
        line: usize,
        col: usize,
        cells: usize,
        text: String,
        fg: Hsla,
        flags: Flags,
        width_cells: usize,
    }
    let style_mask = Flags::BOLD | Flags::ITALIC | Flags::ALL_UNDERLINES | Flags::STRIKEOUT;
    let mut runs: Vec<Run> = Vec::new();
    for c in &snap.cells {
        if c.flags
            .intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER)
        {
            continue;
        }
        let wide = c.flags.contains(Flags::WIDE_CHAR);
        let blank = c.ch == ' ' || c.ch == '\0';
        let ch = if blank { ' ' } else { c.ch };
        let flags = c.flags & style_mask;
        if let Some(r) = runs.last_mut() {
            if !wide
                && r.width_cells == 1
                && r.line == c.line
                && r.col + r.cells == c.col
                && r.fg == c.fg
                && r.flags == flags
            {
                r.text.push(ch);
                r.cells += 1;
                continue;
            }
        }
        runs.push(Run {
            line: c.line,
            col: c.col,
            cells: if wide { 2 } else { 1 },
            text: ch.to_string(),
            fg: c.fg,
            flags,
            width_cells: if wide { 2 } else { 1 },
        });
    }
    for r in runs {
        let decorated = r.flags.intersects(Flags::ALL_UNDERLINES | Flags::STRIKEOUT);
        if r.text.chars().all(|c| c == ' ') && !decorated {
            continue;
        }
        let mut f = font(family.clone());
        if r.flags.contains(Flags::BOLD) {
            f.weight = gpui_kit::FontWeight::BOLD;
        }
        if r.flags.contains(Flags::ITALIC) {
            f.style = gpui_kit::FontStyle::Italic;
        }
        let run = TextRun {
            len: r.text.len(),
            font: f,
            color: r.fg,
            background_color: None,
            underline: r
                .flags
                .intersects(Flags::ALL_UNDERLINES)
                .then(|| UnderlineStyle {
                    thickness: px(1.),
                    color: Some(r.fg),
                    wavy: r.flags.contains(Flags::UNDERCURL),
                }),
            strikethrough: r
                .flags
                .contains(Flags::STRIKEOUT)
                .then(|| StrikethroughStyle {
                    thickness: px(1.),
                    color: Some(r.fg),
                }),
        };
        let force = cw * r.width_cells as f32;
        let shaped = window
            .text_system()
            .shape_line(r.text.into(), font_size, &[run], Some(force));
        shaped
            .paint(at(r.col, r.line), ch, TextAlign::Left, None, window, cx)
            .ok();
    }
}

impl Render for TerminalView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = UiTheme::read(cx).clone();
        let pal = Palette::from_theme(&theme);
        self.palette.set(Some(pal.clone()));
        let focused = self.focus.is_focused(window);
        let family = theme.fonts.mono.clone();
        let (core, layout) = (self.core.clone(), self.layout.clone());
        let (core2, pal2, family2) = (self.core.clone(), pal.clone(), family.clone());
        let hl = self
            .find
            .as_ref()
            .map(|f| Highlights {
                matches: f.matches.clone(),
                current: f.current,
            })
            .unwrap_or_default();

        let grid = canvas(
            move |bounds, window, cx| {
                // Measure the cell from the real font, then fit the PTY to the pane.
                let ts = window.text_system();
                let font_id = ts.resolve_font(&font(family.clone()));
                let size = px(FONT_SIZE);
                let cell_w = ts
                    .advance(font_id, size, 'm')
                    .map(|s| f32::from(s.width))
                    .unwrap_or(8.)
                    .max(1.);
                let cell_h = (f32::from(ts.ascent(font_id, size))
                    + f32::from(ts.descent(font_id, size)).abs())
                .ceil()
                .max(1.)
                    + 2.;
                let cols = (f32::from(bounds.size.width) / cell_w).floor().max(2.) as usize;
                let rows = (f32::from(bounds.size.height) / cell_h).floor().max(1.) as usize;
                let l = Layout {
                    origin: bounds.origin,
                    cell_w,
                    cell_h,
                    cols,
                    rows,
                };
                layout.set(l);
                core.resize(cols as u16, rows as u16, cell_w as u16, cell_h as u16);
                let _ = cx;
                l
            },
            move |_, l, window, cx| {
                // Re-arm the wakeup before reading, so output that lands mid-paint schedules a frame.
                core2.take_dirty();
                paint_grid(&core2, &pal2, focused, &hl, l, family2, window, cx);
            },
        )
        .size_full();

        let exit_banner = self.exited.map(|e| {
            let c = &theme.colors;
            let msg: SharedString = if e.code == 0 {
                "Process exited".into()
            } else {
                format!("Process exited with code {}", e.code).into()
            };
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(12.))
                .px(px(12.))
                .py(px(6.))
                .border_t_1()
                .border_color(c.border)
                .bg(c.card)
                .text_size(theme.text(12.))
                .text_color(c.muted_foreground)
                .child(div().truncate().child(msg))
                .child(
                    div()
                        .flex()
                        .gap(px(8.))
                        .child(
                            crate::ui::button::Button::new("terminal-restart")
                                .variant(crate::ui::button::ButtonVariant::Outline)
                                .size(crate::ui::button::ButtonSize::Sm)
                                .label("Restart")
                                .on_click(
                                    cx.listener(|_, _, _, cx| cx.emit(TerminalEvent::Restart)),
                                ),
                        )
                        .child(
                            crate::ui::button::Button::new("terminal-close")
                                .variant(crate::ui::button::ButtonVariant::Ghost)
                                .size(crate::ui::button::ButtonSize::Sm)
                                .label("Close")
                                .on_click(cx.listener(|_, _, _, cx| cx.emit(TerminalEvent::Close))),
                        ),
                )
        });

        let find_bar = self.find.as_ref().map(|f| self.render_find(f, &theme, cx));

        div()
            .id("terminal")
            .key_context("Terminal")
            .track_focus(&self.focus)
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .bg(pal.bg)
            .on_action(cx.listener(|this, _: &Find, window, cx| this.open_find(window, cx)))
            .on_action(cx.listener(|this, _: &FindNext, _, cx| this.find_step(1, cx)))
            .on_action(cx.listener(|this, _: &FindPrev, _, cx| this.find_step(-1, cx)))
            .on_action(cx.listener(|this, _: &SendTab, _, cx| this.send(b"\t", cx)))
            .on_action(cx.listener(|this, _: &SendBackTab, _, cx| this.send(b"\x1b[Z", cx)))
            .on_key_down(cx.listener(Self::on_key_down))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
            .on_mouse_down(MouseButton::Middle, cx.listener(Self::on_mouse_down))
            .on_mouse_down(MouseButton::Right, cx.listener(Self::on_mouse_down))
            .on_mouse_move(cx.listener(Self::on_mouse_move))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_up(MouseButton::Middle, cx.listener(Self::on_mouse_up))
            .on_mouse_up(MouseButton::Right, cx.listener(Self::on_mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_scroll(cx.listener(Self::on_scroll))
            .child(div().flex_1().min_h_0().px(px(10.)).py(px(8.)).child(grid))
            .children(exit_banner)
            .children(find_bar)
    }
}

impl TerminalView {
    /// A small floating bar in the pane's corner: it takes no room from the terminal.
    fn render_find(
        &self,
        f: &FindState,
        theme: &UiTheme,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        let c = &theme.colors;
        let n = f.matches.len();
        let count: SharedString = match (f.current, n) {
            _ if f.input.read(cx).value().is_empty() => "".into(),
            (Some(i), n) if n >= crate::terminal::MAX_MATCHES => {
                format!("{} of {n}+", i + 1).into()
            }
            (Some(i), n) => format!("{} of {n}", i + 1).into(),
            _ => "No results".into(),
        };
        let step = |id: &'static str,
                    icon: HugeIcon,
                    label: &'static str,
                    delta: isize,
                    cx: &mut Context<Self>| {
            div()
                .id(id)
                .flex()
                .items_center()
                .justify_center()
                .size(px(24.))
                .flex_none()
                .rounded(px(6.))
                .cursor_pointer()
                .hover(|s| s.bg(c.accent))
                .aria_label(label)
                .on_click(cx.listener(move |this, _, _, cx| this.find_step(delta, cx)))
                .child(hugeicon(icon).size(px(14.)).text_color(c.muted_foreground))
        };
        div()
            .id("terminal-find")
            .absolute()
            .top(px(8.))
            .right(px(16.))
            .flex()
            .items_center()
            .gap(px(2.))
            .pl(px(2.))
            .pr(px(4.))
            .py(px(3.))
            .rounded(px(10.))
            .bg(c.popover)
            .border_1()
            .border_color(c.border)
            .shadow_md()
            .text_size(theme.text(12.))
            // Clicks here must not pull the keyboard back to the terminal.
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                Input::new(&f.input)
                    .aria_label("Find in scrollback")
                    .bordered(false)
                    .w(px(170.))
                    .h(px(26.)),
            )
            .child(
                div()
                    .min_w(px(58.))
                    .text_color(c.muted_foreground)
                    .child(count),
            )
            .child(step(
                "find-prev",
                HugeIcon::ChevronUp,
                "Previous match",
                -1,
                cx,
            ))
            .child(step(
                "find-next",
                HugeIcon::ChevronDown,
                "Next match",
                1,
                cx,
            ))
            .child(
                div()
                    .id("find-close")
                    .flex()
                    .items_center()
                    .justify_center()
                    .size(px(24.))
                    .flex_none()
                    .rounded(px(6.))
                    .cursor_pointer()
                    .hover(|s| s.bg(c.accent))
                    .aria_label("Close find")
                    .on_click(cx.listener(|this, _, window, cx| this.close_find(window, cx)))
                    .child(
                        hugeicon(HugeIcon::X)
                            .size(px(14.))
                            .text_color(c.muted_foreground),
                    ),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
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
}
