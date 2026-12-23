//! The GPUI side of a terminal session: paints the VT grid, turns keys, mouse and scroll into
//! bytes for the PTY, and handles selection and the clipboard. The grid itself belongs to
//! `alacritty_terminal`; nothing here parses escape sequences.

#[path = "terminal_view/keys.rs"]
mod keys;
#[cfg(test)]
pub use keys::key_bytes;

#[path = "terminal_view/palette.rs"]
mod palette;
use keys::{mouse_report, paste_bytes};
pub use palette::Palette;

/// Monospace text must show every character it was given: contextual alternates and
/// ligatures would join `--`, `=>` or `!=` (Geist Mono does) and break cell alignment.
pub fn literal_mono_features() -> gpui_kit::FontFeatures {
    static FEATURES: std::sync::OnceLock<gpui_kit::FontFeatures> = std::sync::OnceLock::new();
    FEATURES
        .get_or_init(|| {
            gpui_kit::FontFeatures(std::sync::Arc::new(vec![
                ("calt".into(), 0),
                ("liga".into(), 0),
            ]))
        })
        .clone()
}

#[path = "terminal_view/paint.rs"]
mod paint;
use paint::*;

#[path = "terminal_view/render.rs"]
mod render;

#[path = "terminal_view/input.rs"]
mod input;
#[path = "terminal_view/notices.rs"]
mod notices;
use notices::Notices;

use std::{cell::Cell, rc::Rc, sync::Arc, time::Instant};

use alacritty_terminal::{
    grid::{Dimensions, Scroll},
    index::{Column, Line, Point as GridPoint, Side},
    selection::{Selection, SelectionType},
    term::{TermMode, cell::Flags},
    vte::ansi::{Color as AnsiColor, CursorShape, NamedColor, Rgb},
};
use gpui_kit::{
    App, AppContext as _, ClipboardEntry, ClipboardItem, Context, Entity, EventEmitter, ExternalPaths, FocusHandle, Focusable,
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

#[path = "terminal_view/find.rs"]
mod find;
use find::FindState;

actions!(terminal, [SendTab, SendBackTab, ClearTerminal, Find, FindNext, FindPrev]);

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

pub struct TerminalView {
    core: Arc<Core>,
    notices: Notices,
    find: Option<FindState>,
    focus: FocusHandle,
    layout: Rc<Cell<Layout>>,
    palette: Rc<Cell<Option<Palette>>>,
    paint_scratch: Rc<std::cell::RefCell<PaintScratch>>,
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
        rx: crate::terminal::EventReceiver,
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
            while let Ok(first) = rx.recv().await {
                let mut msg = first;
                let mut batch = 0usize;
                loop {
                    let core = reply_core.clone();
                    let alive = this
                        .update(cx, |this, cx| {
                            match msg {
                                Msg::Wakeup => {
                                    // New output can add matches or push old ones out of history.
                                    this.schedule_find(cx);
                                    cx.notify();
                                }
                                Msg::Title(t) => {
                                    this.title = t;
                                    cx.emit(TerminalEvent::Changed);
                                }
                                Msg::Bell => {}
                                Msg::ClipboardStore(text) => {
                                    this.receive_clipboard(text, cx);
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
                        return;
                    }
                    batch += 1;
                    if batch == 32 {
                        // Yield only during sustained event bursts; interactive single-event
                        // wakeups drain via `try_recv` and reset `batch` without sleeping.
                        cx.background_executor()
                            .timer(std::time::Duration::from_millis(8))
                            .await;
                        break;
                    }
                    match rx.try_recv() {
                        Ok(next) => msg = next,
                        Err(_) => break,
                    }
                }
            }
        });
        Self {
            core,
            notices: Notices::default(),
            find: None,
            focus,
            layout,
            palette,
            paint_scratch: Rc::default(),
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
}

#[cfg(test)]
#[path = "terminal_view/tests.rs"]
mod tests;

#[cfg(test)]
#[path = "terminal_view/keyboard_tests.rs"]
mod keyboard_tests;
