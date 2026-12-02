//! The native work surface: a project's work sessions, their structured steps, the composer
//! and the contextual output inspector. One `WorkSurface` entity serves the window and owns all
//! of this state; the workspace only tells it which project is on screen
//! ([`WorkSurface::set_context`]) and reacts to its [`WorkEvent`]s.
//!
//! Model and process facts live in `crate::work`; this module is presentation and input.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use gpui_kit::{
    AppContext as _, Context, Entity, EventEmitter, FocusHandle, KeyBinding, ScrollHandle,
    SharedString, Subscription, Task, Window, actions,
};

use crate::ui::input::{InputEvent, InputState};
use crate::work::composer::{Intent, Mode, classify};
use crate::work::event::StepId;
use crate::work::runtime::Run;
use crate::work::session::SessionId;
use crate::work::{SessionStatus, WorkSession};

mod composer;
mod inspector;
mod runs;
mod steps;
mod view;

actions!(
    work,
    [
        ToggleComposerMode,
        CancelRun,
        CloseInspector,
        ToggleWorkTerminal,
        NewWorkSession
    ]
);

/// Display text for the work-surface shortcuts (bindings below use the same keys).
pub(super) mod keys {
    macro_rules! mac_or {
        ($mac:expr, $other:expr) => {
            if cfg!(target_os = "macos") {
                $mac
            } else {
                $other
            }
        };
    }
    pub const TOGGLE_VIEW: &str = mac_or!("⌘J", "Ctrl+Shift+J");
    pub const NEW_SESSION: &str = mac_or!("⌘⇧N", "Ctrl+Shift+N");
    pub const MODE: &str = mac_or!("⌘/", "Ctrl+/");
    pub const CANCEL: &str = mac_or!("⌘.", "Ctrl+.");
}

pub(super) fn bind_keys(cx: &mut gpui_kit::App) {
    let (toggle, new, mode, cancel) = if cfg!(target_os = "macos") {
        ("cmd-j", "cmd-shift-n", "cmd-/", "cmd-.")
    } else {
        ("ctrl-shift-j", "ctrl-shift-n", "ctrl-/", "ctrl-.")
    };
    cx.bind_keys([
        KeyBinding::new(toggle, ToggleWorkTerminal, Some("ProjectPage")),
        KeyBinding::new(new, NewWorkSession, Some("ProjectPage")),
        KeyBinding::new(mode, ToggleComposerMode, Some("WorkSurface")),
        KeyBinding::new(cancel, CancelRun, Some("WorkSurface")),
        KeyBinding::new("escape", CloseInspector, Some("WorkSurface")),
    ]);
}

/// The project on screen, as the workspace knows it.
#[derive(Clone, PartialEq)]
pub(super) struct ProjectContext {
    pub id: usize,
    pub name: SharedString,
    /// The project folder; `None` runs in the home folder.
    pub folder: Option<PathBuf>,
    pub shell: PathBuf,
}

impl ProjectContext {
    pub fn cwd(&self) -> PathBuf {
        self.folder
            .clone()
            .or_else(|| std::env::var_os("HOME").map(PathBuf::from))
            .unwrap_or_else(|| "/".into())
    }
}

/// What the contextual inspector shows. Future diffs, artifacts and previews are new variants.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Inspect {
    Output(SessionId, StepId),
}

pub(super) enum WorkEvent {
    /// A session's status (running / failed / done) or the session list changed.
    StatusChanged,
    /// Run this line in a real terminal session of the project.
    OpenInTerminal { project: usize, line: String },
    /// Show the project's terminals instead of the work surface.
    ShowTerminals(usize),
}

pub(super) struct WorkSurface {
    focus: FocusHandle,
    sessions: Vec<WorkSession>,
    next_session: u64,
    /// The session shown per project.
    selected: HashMap<usize, SessionId>,
    /// Projects whose page shows the terminals rather than the work surface.
    terminal_view: HashSet<usize>,
    context: Option<ProjectContext>,
    runs: HashMap<(SessionId, StepId), Run>,
    composer: Entity<InputState>,
    mode: Mode,
    inspecting: Option<Inspect>,
    expanded: HashSet<(SessionId, StepId)>,
    log_scroll: ScrollHandle,
    /// Repaints elapsed times once a second, only while a command runs.
    ticker: Option<Task<()>>,
    focus_composer: bool,
    _subs: Vec<Subscription>,
}

impl EventEmitter<WorkEvent> for WorkSurface {}

impl WorkSurface {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let composer = cx.new(|cx| InputState::new(window, cx));
        let sub = cx.subscribe_in(&composer, window, |this, _, event, window, cx| {
            if let InputEvent::PressEnter { .. } = event {
                this.submit(window, cx);
            }
        });
        let mut this = Self {
            focus: cx.focus_handle(),
            sessions: Vec::new(),
            next_session: 1,
            selected: HashMap::new(),
            terminal_view: HashSet::new(),
            context: None,
            runs: HashMap::new(),
            composer,
            mode: Mode::Shell,
            inspecting: None,
            expanded: HashSet::new(),
            log_scroll: ScrollHandle::new(),
            ticker: None,
            focus_composer: false,
            _subs: vec![sub],
        };
        this.update_placeholder(window, cx);
        this
    }

    /// Called by the workspace before rendering a project's work surface.
    pub fn set_context(&mut self, context: ProjectContext, cx: &mut Context<Self>) {
        if self.context.as_ref() != Some(&context) {
            if self.context.as_ref().map(|c| c.id) != Some(context.id) {
                self.inspecting = None;
            }
            self.context = Some(context);
            cx.notify();
        }
    }

    pub fn shows_terminals(&self, project: usize) -> bool {
        self.terminal_view.contains(&project)
    }

    pub fn show_terminals(&mut self, project: usize, show: bool) {
        if show {
            self.terminal_view.insert(project);
        } else {
            self.terminal_view.remove(&project);
            self.focus_composer = true;
        }
    }

    /// Asks for the composer to take focus on the next frame.
    pub fn request_focus(&mut self, cx: &mut Context<Self>) {
        self.focus_composer = true;
        cx.notify();
    }

    /// Whether the composer holds the keyboard (even if it is no longer on screen).
    pub fn composer_focused(&self, window: &Window, cx: &gpui_kit::App) -> bool {
        use gpui_kit::Focusable as _;
        self.composer.read(cx).focus_handle(cx).is_focused(window)
    }

    /// Sessions with at least one step, newest first, for navigation.
    pub fn listed(&self, project: usize) -> Vec<(SessionId, String, SessionStatus)> {
        self.sessions
            .iter()
            .rev()
            .filter(|s| s.project == project && !s.steps().is_empty())
            .map(|s| (s.id, s.title(), s.status()))
            .collect()
    }

    pub fn selected_session(&self, project: usize) -> Option<SessionId> {
        self.selected.get(&project).copied()
    }

    pub fn select(&mut self, project: usize, id: SessionId, cx: &mut Context<Self>) {
        self.selected.insert(project, id);
        self.show_terminals(project, false);
        self.inspecting = None;
        self.log_scroll.scroll_to_bottom();
        cx.notify();
    }

    /// Starts a fresh session for the project, unless the current one is still empty.
    pub fn new_session(&mut self, project: usize, cx: &mut Context<Self>) {
        let current_empty = self.current(project).is_some_and(|s| s.steps().is_empty());
        if !current_empty {
            let id = SessionId(self.next_session);
            self.next_session += 1;
            self.sessions
                .push(WorkSession::new(id, project, crate::work::now_ms()));
            self.selected.insert(project, id);
        }
        self.show_terminals(project, false);
        self.inspecting = None;
        self.focus_composer = true;
        cx.notify();
    }

    fn current(&self, project: usize) -> Option<&WorkSession> {
        let id = self.selected.get(&project)?;
        self.sessions.iter().find(|s| s.id == *id)
    }

    fn session_mut(&mut self, id: SessionId) -> Option<&mut WorkSession> {
        self.sessions.iter_mut().find(|s| s.id == id)
    }

    /// The selected session of the project, created on first use.
    fn ensure_session(&mut self, project: usize) -> SessionId {
        if let Some(session) = self.current(project) {
            return session.id;
        }
        let id = SessionId(self.next_session);
        self.next_session += 1;
        self.sessions
            .push(WorkSession::new(id, project, crate::work::now_ms()));
        self.selected.insert(project, id);
        id
    }

    /// Removes a session that has no running command.
    pub fn close_session(&mut self, id: SessionId, cx: &mut Context<Self>) {
        if self.runs.keys().any(|(s, _)| *s == id) {
            return;
        }
        self.sessions.retain(|s| s.id != id);
        self.selected.retain(|_, s| *s != id);
        self.expanded.retain(|(s, _)| *s != id);
        if matches!(self.inspecting, Some(Inspect::Output(s, _)) if s == id) {
            self.inspecting = None;
        }
        cx.emit(WorkEvent::StatusChanged);
        cx.notify();
    }

    pub fn has_running(&self, id: SessionId) -> bool {
        self.runs.keys().any(|(s, _)| *s == id)
    }

    pub fn export(&self, id: SessionId) -> Option<String> {
        self.sessions
            .iter()
            .find(|s| s.id == id)
            .map(WorkSession::export_jsonl)
    }

    fn toggle_mode(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.mode = self.mode.toggled();
        self.update_placeholder(window, cx);
        cx.notify();
    }

    fn update_placeholder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = match self.mode {
            Mode::Shell => "Run a command",
            Mode::Instruct => "Write an instruction  ·  $ command runs it",
        };
        self.composer
            .update(cx, |input, cx| input.set_placeholder(text, window, cx));
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(context) = self.context.clone() else {
            return;
        };
        let text = self.composer.read(cx).value().to_string();
        let Some(intent) = classify(self.mode, &text) else {
            return;
        };
        let session = self.ensure_session(context.id);
        match intent {
            Intent::Command(line) => self.run_command(session, &context, line, cx),
            Intent::Instruction(text) => self.record_instruction(session, text),
        }
        self.composer
            .update(cx, |input, cx| input.set_value("", window, cx));
        self.log_scroll.scroll_to_bottom();
        cx.emit(WorkEvent::StatusChanged);
        cx.notify();
    }

    fn record_instruction(&mut self, session: SessionId, text: String) {
        let Some(s) = self.session_mut(session) else {
            return;
        };
        let step = s.next_step_id();
        s.apply(
            crate::work::now_ms(),
            crate::work::Event::InstructionRecorded { step, text },
        );
    }

    /// Re-runs an instruction's text as a shell command, by explicit user action.
    fn run_as_command(&mut self, session: SessionId, text: String, cx: &mut Context<Self>) {
        let Some(context) = self.context.clone() else {
            return;
        };
        self.run_command(session, &context, text, cx);
        self.focus_composer = true;
        self.log_scroll.scroll_to_bottom();
        cx.emit(WorkEvent::StatusChanged);
        cx.notify();
    }
}

#[cfg(test)]
mod tests;
