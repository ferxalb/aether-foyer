//! First-run welcome: state and actions. Rendering is in `welcome_view.rs`.
//!
//! Rules live in `crate::onboarding` (no GPUI). Nothing here talks to a provider, sends
//! repository contents anywhere or runs a command: connecting an agent happens in
//! Settings › Agents, and the sample is plain files in Foyer's own folder.

use super::*;
use crate::onboarding::{self, Scan, Status};

pub(super) struct Welcome {
    pub status: Status,
    /// Shown on request (Settings or the palette) even though onboarding is over.
    pub forced: bool,
    /// Orders agent searches; the welcome says "Detecting" while one runs.
    pub scan: Scan,
    /// A folder check or the sample is being prepared; further clicks are ignored.
    pub busy: bool,
    /// The welcome currently owns the keyboard (see `sync_welcome_focus`).
    focused: bool,
    pub notice: Option<SharedString>,
}

impl Welcome {
    pub fn new(status: Status) -> Self {
        Self {
            status,
            forced: false,
            scan: Scan::default(),
            busy: false,
            focused: false,
            notice: None,
        }
    }
}

impl Workspace {
    /// First launch only: nothing is open yet and the configuration lives on disk (demo mode
    /// and tests have no config folder). An existing user never sees this unasked.
    pub(super) fn welcome_active(&self) -> bool {
        self.settings.is_none()
            && (self.welcome.forced
                || (self.welcome.status == Status::Pending
                    && self.projects.is_empty()
                    && self.config_path.is_some()))
    }

    /// Keeps the app's shortcuts alive while the welcome shows. A hidden project composer or
    /// terminal must not keep the keyboard, and when the welcome goes away the project view
    /// takes focus back. Runs once per frame; it only acts on a change.
    pub(super) fn sync_welcome_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let active = self.welcome_active();
        if active {
            // No hidden terminal or composer may take the keyboard (e.g. after a selection).
            self.focus_terminal = false;
        }
        if active == self.welcome.focused {
            return;
        }
        self.welcome.focused = active;
        if active {
            window.focus(&self.focus, cx);
        } else {
            self.focus_terminal = true;
        }
    }

    /// Looks for agent CLIs off the UI thread. Only empty slots are filled, so a path that is
    /// already known (or set by a test) is never replaced by a slower, older answer.
    pub(super) fn detect_agents_in_background(&mut self, cx: &mut Context<Self>) {
        self.search_agents(false, cx);
    }

    /// `replace`: the answer is authoritative (an explicit re-scan), so it also removes agents
    /// that are gone. Only the newest search is applied; an older one that finishes late is
    /// dropped.
    pub(super) fn search_agents(&mut self, replace: bool, cx: &mut Context<Self>) {
        let ticket = self.welcome.scan.begin();
        cx.notify();
        cx.spawn(async move |this, cx| {
            let found = cx
                .background_executor()
                .spawn(async { Detected::detect() })
                .await;
            this.update(cx, |this, cx| {
                if !this.welcome.scan.finish(ticket) {
                    return;
                }
                if replace {
                    this.agents = found;
                } else {
                    this.agents.claude = this.agents.claude.take().or(found.claude);
                    this.agents.codex = this.agents.codex.take().or(found.codex);
                    this.agents.antigravity = this.agents.antigravity.take().or(found.antigravity);
                }
                this.rebuild_menus(cx);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// A project was opened: onboarding is over for good.
    pub(super) fn complete_onboarding(&mut self) {
        self.welcome.status = Status::Done;
        self.welcome.forced = false;
        self.welcome.notice = None;
        self.welcome.busy = false;
    }

    pub(super) fn skip_welcome(&mut self, cx: &mut Context<Self>) {
        if self.welcome.status == Status::Pending {
            self.welcome.status = Status::Skipped;
        }
        self.welcome.forced = false;
        self.welcome.notice = None;
        cx.notify();
    }

    pub(super) fn show_welcome(&mut self, cx: &mut Context<Self>) {
        self.settings = None;
        self.usage.open = false;
        self.welcome.forced = true;
        self.welcome.notice = None;
        self.detect_agents_in_background(cx);
        cx.notify();
    }

    /// Opens `path` as a project, or selects it if it is already one.
    fn open_welcome_project(&mut self, name: SharedString, path: PathBuf, cx: &mut Context<Self>) {
        let existing = self
            .projects
            .iter()
            .find(|p| p.path.as_deref() == Some(path.as_path()))
            .map(|p| p.id);
        match existing {
            Some(id) => {
                self.selected = Some(id);
                self.complete_onboarding();
                cx.notify();
            }
            None => self.add_project(name, Some(path), cx),
        }
    }

    pub(super) fn welcome_open_project(&mut self, cx: &mut Context<Self>) {
        if self.welcome.busy {
            return;
        }
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: None,
        });
        self.welcome.busy = true;
        cx.spawn(async move |this, cx| {
            let chosen = match rx.await {
                Ok(Ok(Some(paths))) => paths.into_iter().next(),
                _ => None,
            };
            let Some(path) = chosen else {
                // A cancelled dialog changes nothing.
                this.update(cx, |this, cx| {
                    this.welcome.busy = false;
                    cx.notify();
                })
                .ok();
                return;
            };
            let checked = cx
                .background_executor()
                .spawn({
                    let path = path.clone();
                    async move { onboarding::validate_folder(&path) }
                })
                .await;
            this.update(cx, |this, cx| match checked {
                Ok(()) => {
                    let name = path
                        .file_name()
                        .map(|n| n.to_string_lossy().to_string())
                        .unwrap_or_else(|| "Project".into());
                    this.open_welcome_project(name.into(), path, cx);
                }
                Err(message) => {
                    this.welcome.busy = false;
                    this.welcome.notice = Some(message.into());
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    /// Creates the sample project in Foyer's own folder and opens it. It is ordinary files:
    /// whatever runs there is real, and nothing is simulated.
    pub(super) fn welcome_explore(&mut self, cx: &mut Context<Self>) {
        if self.welcome.busy {
            return;
        }
        let Some(base) = self.data_dir() else {
            self.welcome.notice =
                Some("The sample needs a place to save files; none is available.".into());
            cx.notify();
            return;
        };
        self.welcome.busy = true;
        cx.spawn(async move |this, cx| {
            let made = cx
                .background_executor()
                .spawn(async move { onboarding::create_sample(&base.join("sample")) })
                .await;
            this.update(cx, |this, cx| match made {
                Ok(path) => this.open_welcome_project("Foyer sample".into(), path, cx),
                Err(e) => {
                    this.welcome.busy = false;
                    this.welcome.notice = Some(format!("Could not create the sample: {e}").into());
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }
}
