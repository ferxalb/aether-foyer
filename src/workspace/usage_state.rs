//! Usage Observatory state owned by the workspace: the observation store, the opt-ins, and the
//! background Codex refresh. Everything provider-facing lives in `crate::usage`.

use super::*;
use crate::usage::{cache, codex_rpc, store::UsageStore};

/// Longest a Codex helper may take, start to shutdown.
const CODEX_TIMEOUT: Duration = Duration::from_secs(20);

pub(super) struct UsageUi {
    pub store: UsageStore,
    /// The Usage view replaces the project pane while set.
    pub open: bool,
    /// Opt-in: Claude Code status line collection for new sessions.
    pub claude: bool,
    /// Whether Codex may be asked for read-only account data.
    pub codex: bool,
    /// Consent to forward an existing status line through Foyer's collector.
    pub bridge: bool,
    /// Demo runs show fixtures and never start a helper.
    pub demo: bool,
    /// Where Claude Code's user and managed settings live (replaced in tests).
    pub user_dir: Option<PathBuf>,
    pub managed_dir: PathBuf,
    task: Option<Task<()>>,
}

impl UsageUi {
    pub fn new(config: &Config, config_path: Option<&std::path::Path>) -> Self {
        let mut store = UsageStore::default();
        if let Some(dir) = config_path.and_then(|p| p.parent()) {
            (store.claude_account, store.codex) = cache::load(dir);
        }
        Self {
            store,
            open: false,
            claude: config.usage_claude,
            codex: config.usage_codex,
            bridge: config.usage_bridge,
            demo: false,
            user_dir: crate::usage::claude_settings::user_dir(),
            managed_dir: crate::usage::claude_settings::managed_dir(),
            task: None,
        }
    }
}

impl Workspace {
    pub(in crate::workspace::root) fn open_usage(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.usage.open = true;
        window.focus(&self.focus, cx);
        self.settings = None;
        if self.usage.codex && self.usage.store.codex_stale(agent::now_ms()) {
            self.refresh_codex(cx);
        }
        cx.notify();
    }

    pub(in crate::workspace::root) fn close_usage(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.usage.open {
            return;
        }
        self.usage.open = false;
        self.focus_terminal = true;
        window.focus(&self.focus, cx);
        cx.notify();
    }

    /// Asks the installed Codex for account quotas, once at a time, off the UI thread. Failure
    /// only updates the Usage view; terminals are never touched.
    pub(in crate::workspace::root) fn refresh_codex(&mut self, cx: &mut Context<Self>) {
        if self.usage.demo || !self.usage.codex || self.usage.store.codex_busy {
            return;
        }
        let Some(path) = self.agents.codex.clone() else {
            self.usage
                .store
                .finish_codex(Err(codex_rpc::CodexError::NotFound), agent::now_ms());
            return cx.notify();
        };
        self.usage.store.codex_busy = true;
        cx.notify();
        self.usage.task = Some(cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { codex_rpc::fetch(&path, CODEX_TIMEOUT, agent::now_ms()) })
                .await;
            this.update(cx, |t, cx| {
                t.usage.store.finish_codex(result, agent::now_ms());
                t.save_usage_cache();
                t.usage.task = None;
                cx.notify();
            })
            .ok();
        }));
    }

    /// Reads status line files that changed (called with the hook-log refresh).
    pub(in crate::workspace::root) fn poll_usage(&mut self, cx: &mut Context<Self>) {
        let Some(base) = self.data_dir() else { return };
        let ids: Vec<&str> = self
            .terminals
            .iter()
            .filter_map(|t| t.launch_id.as_deref())
            .collect();
        let before = self.usage.store.claude_account.clone();
        if !self.usage.store.poll(&base, &ids) {
            return;
        }
        if self.usage.store.claude_account != before {
            self.save_usage_cache();
        }
        cx.notify();
    }

    pub(in crate::workspace::root) fn save_usage_cache(&self) {
        if let Some(dir) = self.data_dir() {
            cache::save(
                &dir,
                self.usage.store.claude_account.as_ref(),
                self.usage.store.codex.as_ref(),
            );
        }
    }
}
