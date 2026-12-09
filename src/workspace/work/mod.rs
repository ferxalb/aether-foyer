//! The native work surface: a project's work sessions, their structured steps, the composer
//! and the contextual output inspector. One `WorkSurface` entity serves the window and owns all
//! of this state; the workspace only tells it which project is on screen
//! ([`WorkSurface::set_context`]) and reacts to its [`WorkEvent`]s.
//!
//! Model and process facts live in `crate::work`; this module is presentation and input.
//! Sessions refer to projects by their stable [`ProjectUid`]; the workspace's per-run `usize`
//! ids are mapped through [`KnownProject`] and never stored.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use gpui_kit::{
    AppContext as _, Context, Entity, EventEmitter, KeyBinding, SharedString, Subscription, Task,
    Window, actions,
};

use crate::ui::input::{InputEvent, InputState, TextareaState};
use crate::work::WorkSession;
use crate::work::composer::{Intent, Mode, classify};
use crate::work::event::StepId;
use crate::work::ids::ProjectUid;
use crate::work::runtime::Run;
use crate::work::session::SessionId;

mod agent;
mod agents_view;
mod ambient;
#[cfg(test)]
mod ambient_tests;
mod attach;
mod attach_view;
mod approval;
mod auto_switch;
mod call_inspector;
mod composer;
mod delegation;
mod drafts;
mod frame_stats;
mod header;
pub(in crate::workspace) use header::WorkHeader;
mod header_menu;
#[cfg(test)]
mod header_tests;
mod inspector;
mod kit;
mod model_menu;
mod output_view;
mod persist;
mod persist_carry;
mod provider;
mod provider_kind;
mod provider_openai_settings;
mod provider_picker;
mod provider_settings;
mod recall;
mod runs;
mod sessions;
mod steps;
mod suggest;
mod timeline;
mod turn_view;
mod universal;
mod view;

actions!(
    work,
    [
        ToggleComposerMode,
        CancelRun,
        CloseInspector,
        ToggleWorkTerminal,
        NewWorkSession,
        ApproveCall,
        DeclineCall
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
    pub const APPROVE: &str = mac_or!("⌘⇧Y", "Ctrl+Shift+Y");
    pub const DECLINE: &str = mac_or!("⌘⇧X", "Ctrl+Shift+X");
}

pub(super) fn bind_keys(cx: &mut gpui_kit::App) {
    let (toggle, new, mode, cancel, approve, decline) = if cfg!(target_os = "macos") {
        (
            "cmd-j",
            "cmd-shift-n",
            "cmd-/",
            "cmd-.",
            "cmd-shift-y",
            "cmd-shift-x",
        )
    } else {
        (
            "ctrl-shift-j",
            "ctrl-shift-n",
            "ctrl-/",
            "ctrl-.",
            "ctrl-shift-y",
            "ctrl-shift-x",
        )
    };
    cx.bind_keys([
        KeyBinding::new(toggle, ToggleWorkTerminal, Some("ProjectPage")),
        KeyBinding::new(new, NewWorkSession, Some("ProjectPage")),
        KeyBinding::new(mode, ToggleComposerMode, Some("WorkSurface")),
        KeyBinding::new(cancel, CancelRun, Some("WorkSurface")),
        KeyBinding::new(approve, ApproveCall, Some("WorkSurface")),
        KeyBinding::new(decline, DeclineCall, Some("WorkSurface")),
        KeyBinding::new("escape", CloseInspector, Some("WorkSurface")),
    ]);
}

/// A project the workspace currently has. Sessions bind to it by uid, or (when their uid is
/// unknown, as after an older build rewrote the configuration) by an unambiguous folder match.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct KnownProject {
    pub id: usize,
    pub uid: ProjectUid,
    pub name: SharedString,
    pub path: Option<PathBuf>,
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
            .or_else(|| crate::home::home_dir())
            .unwrap_or_else(|| "/".into())
    }
}

/// What the contextual inspector shows. Future diffs, artifacts and previews are new variants.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Inspect {
    Output(SessionId, StepId),
    /// A tool call of an agent turn: its input, what the user was shown, its result.
    Call(SessionId, StepId, u32),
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
    sessions: Vec<WorkSession>,
    projects: Vec<KnownProject>,
    /// The session shown per project.
    selected: HashMap<ProjectUid, SessionId>,
    archived: HashSet<SessionId>,
    /// Projects whose page shows the terminals rather than the work surface.
    terminal_view: HashSet<usize>,
    context: Option<ProjectContext>,
    runs: HashMap<(SessionId, StepId), Run>,
    composer: Entity<TextareaState>,
    /// Images waiting to go with the next instruction (Agent mode).
    tray: attach::Tray,
    /// The API key field of Settings › Agents (masked; cleared once saved).
    key_input: Entity<InputState>,
    /// The endpoint and model fields of the OpenAI family in Settings › Agents.
    provider_inputs: provider_kind::ProviderInputs,
    /// The model picker shown in Agent mode.
    model_menu: model_menu::ModelMenu,
    /// Running agent turns, per session.
    agents: agent::Agents,
    /// One follow-up instruction queued while a session's agent turn is running (never saved to disk).
    queued: HashMap<SessionId, (ProjectContext, String)>,
    /// The model provider and its preferences.
    provider: provider::ProviderPrefs,
    /// The composer's placeholder depends on state that changed outside a render.
    update_placeholder_later: bool,
    mode: Mode,
    inspecting: Option<Inspect>,
    expanded: HashSet<(SessionId, StepId)>,
    /// Derived, virtualized presentation of the sessions recently on screen.
    timelines: timeline::Timelines,
    /// Repaints elapsed times once a second, only while a command runs.
    ticker: Option<Task<()>>,
    focus_composer: bool,
    /// Saved history: the background writer, failures, and whether new sessions are saved.
    storage: persist::Storage,
    /// Browsing earlier commands with Up/Down in the composer.
    recall: Option<recall::Recall>,
    /// The header's overflow menu (Copy log, Delete or Close).
    session_menu: header_menu::SessionMenu,
    /// The session whose Delete is waiting for confirmation.
    confirm_delete: Option<SessionId>,
    /// Unsent composer text of the projects not on screen.
    drafts: drafts::Drafts,
    /// The ambient dither behind an empty session (Settings › Appearance).
    ambient: ambient::Ambient,
    _subs: Vec<Subscription>,
}

impl EventEmitter<WorkEvent> for WorkSurface {}

impl WorkSurface {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let composer = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(2, 8)
                .submit_on_enter(true)
        });
        let provider = provider::ProviderPrefs::default();
        let sub = cx.subscribe_in(
            &composer,
            window,
            |this, _, event, window, cx| match event {
                // Shift+Enter inserts a new line; Enter sends.
                InputEvent::PressEnter { shift: false, .. } => this.submit(window, cx),
                InputEvent::Change => this.composer_edited(cx),
                _ => {}
            },
        );
        let mut this = Self {
            sessions: Vec::new(),
            projects: Vec::new(),
            selected: HashMap::new(),
            archived: HashSet::new(),
            terminal_view: HashSet::new(),
            context: None,
            runs: HashMap::new(),
            composer,
            tray: attach::Tray::default(),
            mode: Mode::Shell,
            inspecting: None,
            expanded: HashSet::new(),
            timelines: timeline::Timelines::default(),
            ticker: None,
            focus_composer: false,
            storage: persist::Storage::default(),
            recall: None,
            confirm_delete: None,
            session_menu: header_menu::SessionMenu::new(cx),
            drafts: drafts::Drafts::default(),
            ambient: ambient::Ambient::default(),
            model_menu: model_menu::ModelMenu::new(cx),
            key_input: cx.new(|cx| InputState::new(window, cx).masked(true)),
            provider_inputs: provider_kind::ProviderInputs::new(window, cx),
            agents: agent::Agents::default(),
            queued: HashMap::new(),
            provider,
            update_placeholder_later: false,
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
                self.recall = None;
                // Images never carry over to another project.
                self.tray.clear();
                if self
                    .confirm_delete
                    .and_then(|id| self.session(id))
                    .and_then(|session| self.owner(session))
                    != Some(context.id)
                {
                    self.confirm_delete = None;
                }
            }
            self.context = Some(context);
            cx.notify();
        }
    }

    /// The workspace's projects, whenever they change (added, removed, renamed, reordered).
    pub fn projects(&self) -> &[KnownProject] {
        &self.projects
    }

    pub fn set_projects(&mut self, projects: Vec<KnownProject>, cx: &mut Context<Self>) {
        if self.projects != projects {
            self.projects = projects;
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

    pub fn running_count(&self) -> usize {
        self.runs.len() + self.agents.active.len()
    }

    pub fn has_running(&self, id: SessionId) -> bool {
        self.runs.keys().any(|(s, _)| *s == id) || self.turn_active(id)
    }

    pub fn export(&self, id: SessionId) -> Option<String> {
        self.session(id).map(WorkSession::export_jsonl)
    }

    fn toggle_mode(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.mode = self.mode.toggled();
        self.recall = None;
        self.update_placeholder(window, cx);
        cx.notify();
    }

    fn update_placeholder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = match self.mode {
            Mode::Shell => "Run a command  ·  ↑ for earlier ones",
            Mode::Instruct if self.provider.configured() => {
                "Ask the agent  ·  Shift+Enter for a new line  ·  $ command runs it"
            }
            Mode::Instruct => "Write an instruction  ·  $ command runs it",
        };
        self.composer
            .update(cx, |input, cx| input.set_placeholder(text, window, cx));
    }

    /// Puts `text` in the composer and sends it, as Enter would (demo mode).
    pub fn send_text(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.composer
            .update(cx, |input, cx| input.set_value(text, window, cx));
        self.submit(window, cx);
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(context) = self.context.clone() else {
            return;
        };
        let text = self.composer.read(cx).value().to_string();
        let Some(intent) = classify(self.mode, &text) else {
            return;
        };
        let Some(session) = self.ensure_session(context.id) else {
            return;
        };
        match intent {
            Intent::Command(line) => self.run_command(session, &context, line, cx),
            Intent::Instruction(text) if self.turn_active(session) => {
                // Never queue while waiting on an approval: the text stays in the composer.
                if self.pending_approval_in(session).is_some() || !self.provider.configured() {
                    return;
                }
                self.queued
                    .entry(session)
                    .and_modify(|(ctx, existing)| {
                        *ctx = context.clone();
                        existing.push_str("\n\n");
                        existing.push_str(&text);
                    })
                    .or_insert_with(|| (context.clone(), text));
                self.recall = None;
                self.composer
                    .update(cx, |input, cx| input.set_value("", window, cx));
                cx.notify();
                return;
            }
            Intent::Instruction(text) if self.provider.configured() => {
                let Some(images) = self.images_to_send(&context) else {
                    // Say why and keep the text and the images where they are.
                    cx.notify();
                    return;
                };
                let with_images = !images.is_empty();
                if self.start_turn(session, &context, text.clone(), images, cx) {
                    self.tray.clear();
                } else if with_images {
                    self.tray.say("The agent could not start; nothing was sent.");
                    cx.notify();
                    return;
                } else {
                    self.record_instruction(session, text);
                }
            }
            Intent::Instruction(_) if !self.tray.is_empty() => {
                // Recording would silently drop the images.
                self.tray
                    .say("Set up an agent in Settings › Agents to send images, or remove them.");
                cx.notify();
                return;
            }
            Intent::Instruction(text) => self.record_instruction(session, text),
        }
        self.recall = None;
        self.composer
            .update(cx, |input, cx| input.set_value("", window, cx));
        self.timelines.follow(session);
        self.save_selection();
        cx.emit(WorkEvent::StatusChanged);
        cx.notify();
    }

    fn record_instruction(&mut self, session: SessionId, text: String) {
        let Some(s) = self.session_mut(session) else {
            return;
        };
        let step = s.next_step_id();
        let event = crate::work::Event::InstructionRecorded { step, text };
        if s.apply(crate::work::now_ms(), event).is_ok() {
            self.persist(session, true);
        }
    }

    /// Configured built-in agent provider label, if one is ready to send turns.
    pub(in crate::workspace) fn provider_summary(&self) -> Option<String> {
        self.provider
            .configured()
            .then(|| self.provider.endpoint_label())
    }

    /// Re-runs an instruction's text as a shell command, by explicit user action.
    fn run_as_command(&mut self, session: SessionId, text: String, cx: &mut Context<Self>) {
        let Some(context) = self.context.clone() else {
            return;
        };
        self.run_command(session, &context, text, cx);
        self.focus_composer = true;
        self.timelines.follow(session);
        cx.emit(WorkEvent::StatusChanged);
        cx.notify();
    }
}

#[cfg(test)]
mod agent_tests;
#[cfg(test)]
mod agents_tests;
#[cfg(test)]
mod draft_tests;
#[cfg(test)]
mod incremental_tests;
#[cfg(test)]
mod perf_probe;
#[cfg(test)]
mod perf_tests;
#[cfg(test)]
mod persist_tests;
#[cfg(test)]
mod suggest_tests;
#[cfg(test)]
mod tests;
