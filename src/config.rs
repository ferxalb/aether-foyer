//! Small plain-text configuration file, written atomically (temp file + rename).
//!
//! Lines are `key=value`; each project is `project=<name>\t<path>`, and its stable identity is
//! a separate `project_uid=<index>\t<uid>` line (older builds ignore it, so a downgrade keeps
//! the projects). Unknown or malformed lines are ignored so older and newer builds can share a
//! file.

use std::{
    fs,
    path::{Path, PathBuf},
};

#[derive(Clone, Debug, PartialEq)]
pub struct Config {
    /// Saved workspace per project; processes are restarted only on explicit restore.
    pub workspaces: Vec<serde_json::Value>,
    pub projects: Vec<(String, Option<PathBuf>)>,
    /// Stable identity per project, by index into `projects`; `None` where a file has none
    /// (written by an older build), and a new one is made.
    pub project_uids: Vec<Option<String>>,
    pub selected: Option<usize>,
    pub appearance: String,
    pub confirm_remove: bool,
    pub show_paths: bool,
    /// Opt-in: launch Claude Code with Foyer's lifecycle hooks.
    pub track_claude: bool,
    /// Opt-in: collect Claude Code's status line (quotas, context, estimated cost).
    pub usage_claude: bool,
    /// Allow read-only Codex account queries (on refresh or when opening Usage).
    pub usage_codex: bool,
    /// Consent: forward an existing Claude Code status line through Foyer's collector.
    pub usage_bridge: bool,
    /// Ask before closing a session whose process is still running.
    pub confirm_close: bool,
    /// Whether the session inspector is shown beside the terminal.
    pub inspector_open: bool,
    /// Custom session commands, most recently used first (at most [`MAX_COMMANDS`]).
    pub commands: Vec<String>,
    /// Whether custom commands are remembered for the New session menu.
    pub remember_commands: bool,
    /// Whether new work sessions are saved to disk (off: they are temporary).
    pub save_work_history: bool,
    /// Confine approved commands (see `work::sandbox`). On unless the user turns it off.
    pub work_sandbox: bool,
    /// Whether confined commands may use the network (only meaningful with the sandbox on).
    pub work_network: bool,
    /// Auto mode for agent turns (see `harness::auto`). Off unless the user turns it on.
    pub work_auto: bool,
    /// Check for a newer version once at startup (and on demand from Settings › About).
    pub update_check: bool,
    /// Also offer release candidates.
    pub update_rc: bool,
    /// First-run onboarding. A file without this key belongs to an existing user (see `load`).
    pub onboarding: crate::onboarding::Status,
    /// Ambient dither behind quiet work surfaces (Settings › Appearance), and its pattern key.
    pub dither: bool,
    pub dither_pattern: String,
    pub sidebar_open: bool,
    pub sidebar_width: f32,
    /// x, y, width, height in logical pixels.
    pub window: Option<[f32; 4]>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            workspaces: Vec::new(),
            projects: Vec::new(),
            project_uids: Vec::new(),
            selected: None,
            appearance: "dark".into(),
            confirm_remove: true,
            show_paths: true,
            track_claude: false,
            usage_claude: false,
            usage_codex: true,
            usage_bridge: false,
            confirm_close: true,
            inspector_open: false,
            commands: Vec::new(),
            remember_commands: true,
            save_work_history: true,
            work_sandbox: true,
            work_network: true,
            work_auto: false,
            update_check: true,
            update_rc: false,
            onboarding: crate::onboarding::Status::Pending,
            dither: false,
            dither_pattern: crate::dither::Pattern::Horizon.key().into(),
            sidebar_open: true,
            sidebar_width: 220.,
            window: None,
        }
    }
}

pub const MAX_COMMANDS: usize = 8;

fn escape(s: &str) -> String {
    s.replace('\\', "\\\\")
        .replace('\t', "\\t")
        .replace('\n', "\\n")
}

fn unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('t') => out.push('\t'),
            Some('n') => out.push('\n'),
            Some(other) => out.push(other),
            None => {}
        }
    }
    out
}

impl Config {
    /// `$AETHER_CONFIG_DIR`, else the platform's per-user configuration directory.
    pub fn default_path() -> Option<PathBuf> {
        if let Some(dir) = std::env::var_os("AETHER_CONFIG_DIR") {
            return Some(PathBuf::from(dir).join("config"));
        }
        let home = crate::home::home_dir();
        let base = if cfg!(target_os = "macos") {
            home?.join("Library/Application Support")
        } else if cfg!(windows) {
            PathBuf::from(std::env::var_os("APPDATA")?)
        } else if let Some(xdg) = std::env::var_os("XDG_CONFIG_HOME") {
            PathBuf::from(xdg)
        } else {
            home?.join(".config")
        };
        Some(base.join("AETHER Foyer").join("config"))
    }

    /// A missing file is a first launch. A file from before onboarding existed, or one that
    /// cannot be read, belongs to an existing user and is never sent through the welcome.
    pub fn load(path: &Path) -> Self {
        use crate::onboarding::Status;
        match fs::read_to_string(path) {
            Ok(text) => {
                let mut config = Self::parse(&text);
                if !text.lines().any(|l| l.starts_with("onboarding=")) {
                    config.onboarding = Status::Done;
                }
                config
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Self::default(),
            Err(_) => Self {
                onboarding: Status::Done,
                ..Self::default()
            },
        }
    }

    pub fn parse(text: &str) -> Self {
        let mut config = Self::default();
        let mut uids: Vec<(usize, String)> = Vec::new();
        for line in text.lines() {
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            let flag = || value == "1";
            match key {
                "appearance" if matches!(value, "dark" | "light" | "system") => {
                    config.appearance = value.into()
                }
                "confirm_remove" => config.confirm_remove = flag(),
                "show_paths" => config.show_paths = flag(),
                "track_claude" => config.track_claude = flag(),
                "usage_claude" => config.usage_claude = flag(),
                "usage_codex" => config.usage_codex = flag(),
                "usage_bridge" => config.usage_bridge = flag(),
                "confirm_close" => config.confirm_close = flag(),
                "inspector_open" => config.inspector_open = flag(),
                "remember_commands" => config.remember_commands = flag(),
                "save_work_history" => config.save_work_history = flag(),
                "work_sandbox" => config.work_sandbox = flag(),
                "work_network" => config.work_network = flag(),
                "work_auto" => config.work_auto = flag(),
                "update_check" => config.update_check = flag(),
                "update_rc" => config.update_rc = flag(),
                "dither" => config.dither = flag(),
                "dither_pattern" if crate::dither::Pattern::from_key(value).is_some() => {
                    config.dither_pattern = value.into()
                }
                "onboarding" => {
                    if let Some(status) = crate::onboarding::Status::from_key(value) {
                        config.onboarding = status;
                    }
                }
                "project_uid" => {
                    if let Some((Ok(index), uid)) =
                        value.split_once('\t').map(|(i, u)| (i.parse::<usize>(), u))
                    {
                        uids.push((index, uid.to_string()));
                    }
                }
                "command" => {
                    let line = unescape(value);
                    if !line.trim().is_empty()
                        && config.commands.len() < MAX_COMMANDS
                        && !config.commands.contains(&line)
                    {
                        config.commands.push(line);
                    }
                }
                "sidebar_open" => config.sidebar_open = flag(),
                "sidebar_width" => {
                    if let Ok(w) = value.parse::<f32>() {
                        if w.is_finite() {
                            config.sidebar_width = w.clamp(176., 360.);
                        }
                    }
                }
                "workspace" => {
                    if let Ok(value) = serde_json::from_str(value) {
                        config.workspaces.push(value);
                    }
                }
                "selected" => config.selected = value.parse().ok(),
                "window" => {
                    let parts: Vec<f32> = value.split(',').filter_map(|p| p.parse().ok()).collect();
                    if parts.len() == 4 && parts.iter().all(|p| p.is_finite()) {
                        config.window = Some([parts[0], parts[1], parts[2], parts[3]]);
                    }
                }
                "project" => {
                    let (name, path) = value.split_once('\t').unwrap_or((value, ""));
                    let name = unescape(name);
                    if !name.is_empty() {
                        let path = (!path.is_empty()).then(|| PathBuf::from(unescape(path)));
                        config.projects.push((name, path));
                    }
                }
                _ => {}
            }
        }
        config.project_uids = vec![None; config.projects.len()];
        for (index, uid) in uids {
            if let Some(slot) = config.project_uids.get_mut(index) {
                *slot = Some(uid);
            }
        }
        if !config.remember_commands {
            config.commands.clear();
            for workspace in &mut config.workspaces {
                if let Some(tabs) = workspace
                    .get_mut("tabs")
                    .and_then(serde_json::Value::as_array_mut)
                {
                    for tab in tabs {
                        if let Some(object) = tab.as_object_mut() {
                            object.remove("command");
                        }
                    }
                }
            }
        }
        if config.selected.is_some_and(|i| i >= config.projects.len()) {
            config.selected = None;
        }
        config
    }

    pub fn serialize(&self) -> String {
        let b = |v: bool| if v { 1 } else { 0 };
        let mut out = format!(
            "appearance={}\nconfirm_remove={}\nshow_paths={}\ntrack_claude={}\nusage_claude={}\nusage_codex={}\nusage_bridge={}\nconfirm_close={}\ninspector_open={}\nremember_commands={}\nsave_work_history={}\nwork_sandbox={}\nwork_network={}\nupdate_check={}\nupdate_rc={}\nonboarding={}\nsidebar_open={}\nsidebar_width={}\n",
            self.appearance,
            b(self.confirm_remove),
            b(self.show_paths),
            b(self.track_claude),
            b(self.usage_claude),
            b(self.usage_codex),
            b(self.usage_bridge),
            b(self.confirm_close),
            b(self.inspector_open),
            b(self.remember_commands),
            b(self.save_work_history),
            b(self.work_sandbox),
            b(self.work_network),
            b(self.update_check),
            b(self.update_rc),
            self.onboarding.key(),
            b(self.sidebar_open),
            self.sidebar_width,
        );
        out.push_str(&format!("dither={}\ndither_pattern={}\n", b(self.dither), self.dither_pattern));
        out.push_str(&format!("work_auto={}\n", b(self.work_auto)));
        if let Some(i) = self.selected {
            out.push_str(&format!("selected={i}\n"));
        }
        if let Some([x, y, w, h]) = self.window {
            out.push_str(&format!("window={x},{y},{w},{h}\n"));
        }
        for workspace in &self.workspaces {
            out.push_str(&format!("workspace={workspace}\n"));
        }
        for line in &self.commands {
            out.push_str(&format!("command={}\n", escape(line)));
        }
        for (name, path) in &self.projects {
            let path = path
                .as_ref()
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_default();
            out.push_str(&format!("project={}\t{}\n", escape(name), escape(&path)));
        }
        for (index, uid) in self.project_uids.iter().enumerate() {
            if let Some(uid) = uid.as_deref().filter(|u| !u.contains(['\t', '\n'])) {
                out.push_str(&format!("project_uid={index}\t{uid}\n"));
            }
        }
        out
    }

    /// Writes to a sibling temp file, then renames it over the target.
    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir)?;
        }
        let tmp = path.with_extension("tmp");
        fs::write(&tmp, self.serialize())?;
        fs::rename(&tmp, path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_and_survives_garbage() {
        let config = Config {
            workspaces: vec![serde_json::json!({"tabs": []})],
            projects: vec![
                ("a\tb\\c".into(), Some("/tmp/x y".into())),
                ("virtual".into(), None),
            ],
            project_uids: vec![Some("aa11".into()), None],
            selected: Some(1),
            appearance: "light".into(),
            confirm_remove: false,
            show_paths: false,
            track_claude: true,
            usage_claude: true,
            usage_codex: false,
            usage_bridge: true,
            confirm_close: false,
            inspector_open: true,
            commands: vec!["npm run dev".into(), "tail -f\tlog".into()],
            remember_commands: true,
            save_work_history: false,
            work_sandbox: false,
            work_network: false,
            work_auto: true,
            update_check: false,
            update_rc: true,
            onboarding: crate::onboarding::Status::Skipped,
            dither: true,
            dither_pattern: "aurora".into(),
            sidebar_open: false,
            sidebar_width: 301.5,
            window: Some([10., 20., 900., 600.]),
        };
        assert_eq!(Config::parse(&config.serialize()), config);
        let off = Config {
            remember_commands: false,
            ..config.clone()
        };
        assert!(
            Config::parse(&off.serialize()).commands.is_empty(),
            "history is not kept while disabled"
        );
        let junk = Config::parse("nonsense\nselected=9\nsidebar_width=NaN\nwindow=1,2\n\u{0}=");
        assert_eq!(junk, Config::default());
    }

    #[test]
    fn save_is_atomic_and_leaves_no_temp_file() {
        let dir = std::env::temp_dir().join(format!("foyer-cfg-{}", std::process::id()));
        let path = dir.join("nested").join("config");
        let config = Config {
            selected: None,
            ..Config::default()
        };
        config.save(&path).unwrap();
        assert_eq!(Config::load(&path), config);
        assert!(!path.with_extension("tmp").exists());
        fs::remove_dir_all(dir).ok();
    }
}

#[cfg(test)]
mod project_uid_tests {
    use super::*;

    #[test]
    fn files_without_uids_still_load_and_stray_uids_are_ignored() {
        let old = Config::parse("project=a\t/x\nproject=b\t\n");
        assert_eq!(old.projects.len(), 2);
        assert_eq!(old.project_uids, [None, None]);
        let new =
            Config::parse("project_uid=1\tbbb\nproject=a\t/x\nproject=b\t\nproject_uid=7\tzz\n");
        assert_eq!(new.project_uids, [None, Some("bbb".into())]);
    }

    #[test]
    fn an_older_reader_keeps_the_projects_intact() {
        // Older builds split `project=` at the first tab: the uid must not be on that line.
        let config = Config {
            projects: vec![("a".into(), Some("/x".into()))],
            project_uids: vec![Some("u1".into())],
            ..Config::default()
        };
        let text = config.serialize();
        assert!(text.contains("project=a\t/x\n"));
        assert!(text.contains("project_uid=0\tu1\n"));
    }
}

#[cfg(test)]
mod workspace_tests {
    use super::*;

    #[test]
    fn disabled_command_history_scrubs_saved_recipes_and_tolerates_malformed_values() {
        let config = Config::parse(
            "remember_commands=0\nworkspace={\"tabs\":[{\"kind\":\"custom\",\"command\":\"secret\"},false]}\nworkspace=false\nworkspace=null\nworkspace=bad-json\n",
        );
        assert_eq!(config.workspaces.len(), 3);
        assert!(config.workspaces[0]["tabs"][0].get("command").is_none());
        assert!(!config.serialize().contains("secret"));
    }
}
