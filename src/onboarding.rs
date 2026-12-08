//! First-run rules that need no GPUI: where onboarding stands, whether a folder can be opened,
//! the contextual first actions and the sample project.
//!
//! Nothing here talks to a provider or runs a command. The sample project is ordinary files
//! on disk, so whatever a user runs in it is real; Foyer never invents results.

use std::{
    fs, io,
    path::{Path, PathBuf},
};

/// Where first-run onboarding stands. Saved as `onboarding=pending|skipped|done`.
///
/// A configuration written before this key existed means an existing user: it loads as
/// [`Status::Done`] (see `Config::load`), so an update never interrupts anyone.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Status {
    /// Not finished: the welcome screen shows while no project is open.
    #[default]
    Pending,
    /// Dismissed. Settings can bring it back.
    Skipped,
    /// A project was opened.
    Done,
}

impl Status {
    pub fn key(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Skipped => "skipped",
            Self::Done => "done",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        [Self::Pending, Self::Skipped, Self::Done]
            .into_iter()
            .find(|s| s.key() == key)
    }
}

/// What the welcome says about one agent CLI. "Not found" is only claimed once a search has
/// actually finished; before that it is `Detecting`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Presence {
    Detecting,
    Installed,
    Unavailable,
}

impl Presence {
    pub fn of(found: bool, scanning: bool) -> Self {
        match (found, scanning) {
            (true, _) => Self::Installed,
            (false, true) => Self::Detecting,
            (false, false) => Self::Unavailable,
        }
    }
}

/// What a launcher says about an agent it cannot start: while the first search is still
/// running the agent may simply not have been found yet, so it is not called missing.
pub fn not_found(scanning: bool) -> &'static str {
    if scanning {
        "Detecting installed agents…"
    } else {
        "Not found on this Mac"
    }
}

/// Orders background searches so an older answer can never replace a newer one: every search
/// takes a ticket from [`Scan::begin`], and only the newest ticket is accepted by
/// [`Scan::finish`].
#[derive(Debug, Default)]
pub struct Scan {
    latest: u64,
    running: bool,
}

impl Scan {
    pub fn begin(&mut self) -> u64 {
        self.latest += 1;
        self.running = true;
        self.latest
    }

    /// `true` if `ticket` is still the newest search, in which case its result may be applied.
    pub fn finish(&mut self, ticket: u64) -> bool {
        let current = ticket == self.latest;
        if current {
            self.running = false;
        }
        current
    }

    pub fn running(&self) -> bool {
        self.running
    }
}

/// Checks a folder before it becomes a project, with a message a person can act on.
pub fn validate_folder(path: &Path) -> Result<(), String> {
    let meta = fs::metadata(path).map_err(|e| match e.kind() {
        io::ErrorKind::NotFound => "That folder no longer exists.".to_string(),
        io::ErrorKind::PermissionDenied => {
            "Foyer is not allowed to open that folder. Check its permissions.".to_string()
        }
        _ => format!("Foyer cannot open that folder: {e}"),
    })?;
    if !meta.is_dir() {
        return Err("That is a file, not a folder.".into());
    }
    match fs::read_dir(path) {
        Ok(_) => Ok(()),
        Err(e) if e.kind() == io::ErrorKind::PermissionDenied => {
            Err("Foyer cannot read that folder. Check its permissions and try again.".into())
        }
        Err(e) => Err(format!("Foyer cannot read that folder: {e}")),
    }
}

/// A suggested first action. It only fills the composer; the user decides whether to send it,
/// and everything that runs still goes through the usual approval path.
pub struct Suggestion {
    pub label: &'static str,
    pub text: &'static str,
    /// Needs a configured agent (an instruction rather than a `$ command`).
    pub needs_agent: bool,
}

const SUGGESTIONS: [Suggestion; 4] = [
    Suggestion {
        label: "Explore the architecture",
        text: "Give me an overview of this project's architecture: the main modules, how they fit together and where to start reading.",
        needs_agent: true,
    },
    Suggestion {
        label: "Inspect the repository",
        text: "Summarize what this repository contains and point out anything that looks unfinished.",
        needs_agent: true,
    },
    Suggestion {
        label: "Check repository status",
        text: "$ git status --short --branch",
        needs_agent: false,
    },
    Suggestion {
        label: "Show recent history",
        text: "$ git log --oneline -n 10",
        needs_agent: false,
    },
];

/// The suggestions that can work right now: commands always, instructions only with an agent.
pub fn suggestions(agent_ready: bool) -> impl Iterator<Item = &'static Suggestion> {
    SUGGESTIONS
        .iter()
        .filter(move |s| agent_ready || !s.needs_agent)
}

const SAMPLE_NAME: &str = "foyer-sample";

const SAMPLE_FILES: [(&str, &str); 3] = [
    (
        "README.md",
        "# Foyer sample\n\nThis folder was created by Foyer so you can try it without opening your own code.\nIt is not connected to any repository. Anything you run here really runs, on this computer.\n\nTry the suggestions in the work surface, or open `docs/architecture.md`.\n",
    ),
    (
        "docs/architecture.md",
        "# How the sample is organized\n\n- `hello.sh` prints a greeting.\n- `docs/` holds notes like this one.\n\nAsk an agent to explain this layout, or read it yourself.\n",
    ),
    (
        "hello.sh",
        "#!/bin/sh\necho \"Hello from the Foyer sample\"\n",
    ),
];

/// Writes the sample project under `parent` and returns its folder. Files that already exist
/// are left alone, so a second call never overwrites a user's edits.
pub fn create_sample(parent: &Path) -> io::Result<PathBuf> {
    let root = parent.join(SAMPLE_NAME);
    for (relative, text) in SAMPLE_FILES {
        let file = root.join(relative);
        if let Some(dir) = file.parent() {
            fs::create_dir_all(dir)?;
        }
        match fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&file)
        {
            Ok(mut f) => io::Write::write_all(&mut f, text.as_bytes())?,
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
    }
    Ok(root)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("foyer-onboarding-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn status_round_trips_and_rejects_unknown_keys() {
        for s in [Status::Pending, Status::Skipped, Status::Done] {
            assert_eq!(Status::from_key(s.key()), Some(s));
        }
        assert_eq!(Status::from_key("later"), None);
        assert_eq!(Status::default(), Status::Pending);
    }

    #[test]
    fn a_stale_search_is_never_applied() {
        let mut scan = Scan::default();
        assert!(!scan.running());
        let first = scan.begin();
        let second = scan.begin();
        assert!(!scan.finish(first), "the older answer is dropped");
        assert!(scan.running(), "and the newer search is still pending");
        assert!(scan.finish(second));
        assert!(!scan.running());
    }

    #[test]
    fn not_found_is_claimed_only_after_a_search_finished() {
        assert_eq!(Presence::of(false, true), Presence::Detecting);
        assert_eq!(Presence::of(false, false), Presence::Unavailable);
        assert_eq!(Presence::of(true, true), Presence::Installed);
        assert_eq!(Presence::of(true, false), Presence::Installed);
    }

    #[test]
    fn a_missing_agent_is_not_called_missing_while_the_search_runs() {
        assert_eq!(not_found(true), "Detecting installed agents…");
        assert_eq!(not_found(false), "Not found on this Mac");
    }

    #[test]
    fn folders_are_validated_with_actionable_messages() {
        let dir = temp("validate");
        assert!(validate_folder(&dir).is_ok());
        assert!(
            validate_folder(&dir.join("missing"))
                .unwrap_err()
                .contains("no longer exists")
        );
        let file = dir.join("a.txt");
        fs::write(&file, "x").unwrap();
        assert!(validate_folder(&file).unwrap_err().contains("not a folder"));
        let _ = fs::remove_dir_all(dir);
    }

    #[cfg(unix)]
    #[test]
    fn an_unreadable_folder_is_reported() {
        use std::os::unix::fs::PermissionsExt;
        let dir = temp("denied");
        let locked = dir.join("locked");
        fs::create_dir(&locked).unwrap();
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).unwrap();
        // Root ignores permission bits; only assert where they are enforced.
        if fs::read_dir(&locked).is_err() {
            assert!(
                validate_folder(&locked)
                    .unwrap_err()
                    .contains("permissions")
            );
        }
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o755)).unwrap();
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn instructions_need_an_agent_and_commands_do_not() {
        assert!(suggestions(false).all(|s| !s.needs_agent));
        assert!(suggestions(false).count() >= 1);
        assert!(suggestions(true).any(|s| s.needs_agent));
        assert!(suggestions(true).all(|s| !s.text.is_empty() && !s.label.is_empty()));
        for s in SUGGESTIONS.iter().filter(|s| !s.needs_agent) {
            assert!(
                s.text.starts_with("$ "),
                "commands use the composer's `$` prefix"
            );
        }
    }

    #[test]
    fn the_sample_is_created_once_and_never_overwritten() {
        let dir = temp("sample");
        let root = create_sample(&dir).unwrap();
        assert!(root.join("README.md").is_file());
        assert!(root.join("docs/architecture.md").is_file());
        fs::write(root.join("README.md"), "mine").unwrap();
        assert_eq!(create_sample(&dir).unwrap(), root);
        assert_eq!(fs::read_to_string(root.join("README.md")).unwrap(), "mine");
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn only_a_missing_configuration_is_a_first_launch() {
        use crate::config::Config;
        let dir = temp("config");
        let path = dir.join("config");
        assert_eq!(
            Config::load(&path).onboarding,
            Status::Pending,
            "no file: first launch"
        );
        // Written by a build that predates onboarding: an existing user.
        fs::write(&path, "appearance=light\nproject=a\t/x\n").unwrap();
        assert_eq!(Config::load(&path).onboarding, Status::Done);
        fs::write(&path, "onboarding=skipped\n").unwrap();
        assert_eq!(Config::load(&path).onboarding, Status::Skipped);
        fs::write(&path, "onboarding=pending\n").unwrap();
        assert_eq!(Config::load(&path).onboarding, Status::Pending);
        // Unreadable (here: a directory in its place) is never treated as a first launch.
        let unreadable = dir.join("dir");
        fs::create_dir(&unreadable).unwrap();
        assert_eq!(Config::load(&unreadable).onboarding, Status::Done);
        let text = Config {
            onboarding: Status::Skipped,
            ..Config::default()
        }
        .serialize();
        assert_eq!(Config::parse(&text).onboarding, Status::Skipped);
        let _ = fs::remove_dir_all(dir);
    }
}
