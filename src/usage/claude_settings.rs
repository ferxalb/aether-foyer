//! The per-launch settings file for Claude Code with the status line, and detection of a
//! status line the user (or their organisation) already configured. Foyer never replaces one.

use std::{
    fs,
    io::Read,
    path::{Path, PathBuf},
};

use serde_json::{Value, json};

/// Where an existing `statusLine` is defined.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    Managed,
    Local,
    Project,
    User,
}

impl Origin {
    pub fn label(self) -> &'static str {
        match self {
            Self::Managed => "managed settings",
            Self::Local => "local project settings",
            Self::Project => "project settings",
            Self::User => "user settings",
        }
    }
}

fn status_line_of(path: &Path) -> Option<Value> {
    let mut text = String::new();
    let read = fs::File::open(path).and_then(|f| f.take(256 * 1024).read_to_string(&mut text));
    read.ok()?;
    let mut root: Value = serde_json::from_str(&text).ok()?;
    match root.get_mut("statusLine").map(Value::take) {
        Some(v) if !v.is_null() => Some(v),
        _ => None,
    }
}

/// Folder of the managed settings file on this platform.
pub fn managed_dir() -> PathBuf {
    if cfg!(target_os = "macos") {
        "/Library/Application Support/ClaudeCode".into()
    } else {
        "/etc/claude-code".into()
    }
}

/// The user settings folder: `$CLAUDE_CONFIG_DIR`, else `~/.claude`.
pub fn user_dir() -> Option<PathBuf> {
    std::env::var_os("CLAUDE_CONFIG_DIR")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".claude")))
}

fn managed_files(dir: &Path) -> Vec<PathBuf> {
    let mut files = vec![dir.join("managed-settings.json")];
    if let Ok(rd) = fs::read_dir(dir.join("managed-settings.d")) {
        let mut extra: Vec<PathBuf> = rd
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| p.extension().is_some_and(|x| x == "json"))
            .collect();
        extra.sort();
        files.extend(extra);
    }
    files
}

/// The strongest existing `statusLine` for a session in `project`, if any. Organisation
/// policy delivered by MDM or the server cannot be read here; Claude Code gives it
/// precedence over our setting anyway, so it is never overridden.
#[cfg(test)]
pub fn existing_status_line(project: &Path, user: Option<&Path>, managed: &Path) -> Option<Origin> {
    find_status_line(project, user, managed).map(|(origin, _)| origin)
}

/// The effective existing `statusLine` (strongest source first) and where it comes from.
pub fn find_status_line(
    project: &Path,
    user: Option<&Path>,
    managed: &Path,
) -> Option<(Origin, Value)> {
    let candidates = managed_files(managed)
        .into_iter()
        .map(|p| (Origin::Managed, p))
        .chain([
            (Origin::Local, project.join(".claude/settings.local.json")),
            (Origin::Project, project.join(".claude/settings.json")),
        ])
        .chain(user.map(|u| (Origin::User, u.join("settings.json"))));
    candidates
        .into_iter()
        .find_map(|(origin, p)| status_line_of(&p).map(|v| (origin, v)))
}

/// A status line Foyer may forward to: a command from the user's or a project's settings.
/// Managed policy is never bridged, and other kinds of status line are left alone.
pub fn bridgeable(origin: Origin, status_line: &Value) -> bool {
    origin != Origin::Managed
        && status_line.get("type").and_then(Value::as_str) == Some("command")
        && status_line
            .get("command")
            .and_then(Value::as_str)
            .is_some_and(|c| !c.trim().is_empty())
}

/// Settings JSON for `claude --settings` with the status line, plus the hooks when tracking is
/// on. The status line has no `refreshInterval`: Claude Code reports on its own events.
pub fn settings_json(exe: &Path, hooks: bool, bridge: Option<&Value>) -> String {
    let mut command = format!(
        "{} --statusline",
        crate::agent::sh_quote(&exe.to_string_lossy())
    );
    let mut status_line = json!({"type": "command"});
    if let Some(original) = bridge {
        // The user's own entry, unchanged except that the bridge runs first and forwards to it.
        status_line = original.clone();
        let theirs = original
            .get("command")
            .and_then(Value::as_str)
            .unwrap_or_default();
        command = format!("{command} --forward {}", crate::agent::sh_quote(theirs));
    }
    let mut root = if hooks {
        serde_json::from_str(&crate::agent::hooks_settings(exe)).unwrap_or_else(|_| json!({}))
    } else {
        json!({})
    };
    status_line["command"] = json!(command);
    root["statusLine"] = status_line;
    let mut out = serde_json::to_string(&root).unwrap_or_default();
    out.push('\n');
    out
}

/// Writes the settings file for this variant (atomically) and returns its path. A bridge is
/// specific to its launch, so it lives beside that launch's session files.
pub fn write_settings(
    base: &Path,
    exe: &Path,
    hooks: bool,
    bridge: Option<(&str, &Value)>,
) -> std::io::Result<PathBuf> {
    let path = match bridge {
        Some((id, _)) => {
            let sessions = crate::agent::sessions_dir(base);
            fs::create_dir_all(&sessions)?;
            sessions.join(format!("{id}.settings.json"))
        }
        None => {
            fs::create_dir_all(base)?;
            base.join(if hooks {
                "claude-hooks-statusline.json"
            } else {
                "claude-statusline.json"
            })
        }
    };
    let tmp = path.with_extension("tmp");
    fs::write(&tmp, settings_json(exe, hooks, bridge.map(|(_, v)| v)))?;
    fs::rename(&tmp, &path)?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("foyer-{name}-{}", std::process::id()));
        fs::remove_dir_all(&d).ok();
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn settings_carry_the_status_line_and_optionally_the_hooks() {
        let exe = Path::new("/Apps/Foyer's/aether-foyer");
        let only: Value = serde_json::from_str(&settings_json(exe, false, None)).unwrap();
        assert!(only.get("hooks").is_none());
        assert_eq!(only["statusLine"]["type"], "command");
        assert!(only["statusLine"].get("refreshInterval").is_none());
        let cmd = only["statusLine"]["command"].as_str().unwrap();
        assert!(
            cmd.ends_with(" --statusline") && cmd.contains("Foyer'\\''s"),
            "{cmd}"
        );
        let both: Value = serde_json::from_str(&settings_json(exe, true, None)).unwrap();
        assert!(both["hooks"]["Stop"].is_array());
        assert_eq!(both["statusLine"], only["statusLine"]);
    }

    #[test]
    fn detects_the_strongest_existing_status_line() {
        let root = scratch("sl");
        let (project, user, managed) = (root.join("p"), root.join("u"), root.join("m"));
        for d in [
            project.join(".claude"),
            user.clone(),
            managed.join("managed-settings.d"),
        ] {
            fs::create_dir_all(d).unwrap();
        }
        let none = || existing_status_line(&project, Some(&user), &managed);
        assert_eq!(none(), None);
        fs::write(
            user.join("settings.json"),
            r#"{"statusLine":{"type":"command","command":"x"}}"#,
        )
        .unwrap();
        assert_eq!(none(), Some(Origin::User));
        fs::write(
            project.join(".claude/settings.json"),
            r#"{"statusLine":null,"model":"x"}"#,
        )
        .unwrap();
        assert_eq!(none(), Some(Origin::User), "null is not a status line");
        fs::write(
            project.join(".claude/settings.local.json"),
            r#"{"statusLine":{"type":"command","command":"y"}}"#,
        )
        .unwrap();
        assert_eq!(none(), Some(Origin::Local));
        fs::write(
            managed.join("managed-settings.d/10.json"),
            r#"{"statusLine":{"type":"command","command":"z"}}"#,
        )
        .unwrap();
        assert_eq!(none(), Some(Origin::Managed));
        fs::write(managed.join("managed-settings.d/10.json"), "garbage").unwrap();
        assert_eq!(none(), Some(Origin::Local), "unreadable files are ignored");
        fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn bridge_keeps_the_users_entry_and_only_prefixes_the_command() {
        let mine = json!({"type": "command", "command": "bash ~/it's.sh", "padding": 2});
        assert!(bridgeable(Origin::User, &mine) && bridgeable(Origin::Local, &mine));
        assert!(
            !bridgeable(Origin::Managed, &mine),
            "managed policy is never bridged"
        );
        assert!(!bridgeable(
            Origin::User,
            &json!({"type": "static", "command": "x"})
        ));
        assert!(!bridgeable(
            Origin::User,
            &json!({"type": "command", "command": " "})
        ));
        let out: Value =
            serde_json::from_str(&settings_json(Path::new("/x/foyer"), false, Some(&mine)))
                .unwrap();
        let sl = &out["statusLine"];
        assert_eq!(sl["padding"], 2);
        assert_eq!(
            sl["command"],
            "'/x/foyer' --statusline --forward 'bash ~/it'\\''s.sh'"
        );
        assert!(sl.get("refreshInterval").is_none(), "no refresh added");
    }

    #[test]
    fn written_file_is_valid_json() {
        let d = scratch("sw");
        let p = write_settings(&d, Path::new("/x/foyer"), true, None).unwrap();
        assert!(serde_json::from_str::<Value>(&fs::read_to_string(p).unwrap()).is_ok());
        fs::remove_dir_all(&d).ok();
    }
}
