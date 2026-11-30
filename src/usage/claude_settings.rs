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

fn defines_status_line(path: &Path) -> bool {
    let mut text = String::new();
    let read = fs::File::open(path).and_then(|f| f.take(256 * 1024).read_to_string(&mut text));
    read.is_ok()
        && serde_json::from_str::<Value>(&text)
            .ok()
            .is_some_and(|v| v.get("statusLine").is_some_and(|s| !s.is_null()))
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
pub fn existing_status_line(project: &Path, user: Option<&Path>, managed: &Path) -> Option<Origin> {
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
        .find(|(_, p)| defines_status_line(p))
        .map(|(origin, _)| origin)
}

/// Settings JSON for `claude --settings` with the status line, plus the hooks when tracking is
/// on. The status line has no `refreshInterval`: Claude Code reports on its own events.
pub fn settings_json(exe: &Path, hooks: bool) -> String {
    let command = format!(
        "{} --statusline",
        crate::agent::sh_quote(&exe.to_string_lossy())
    );
    let mut root = if hooks {
        serde_json::from_str(&crate::agent::hooks_settings(exe)).unwrap_or_else(|_| json!({}))
    } else {
        json!({})
    };
    root["statusLine"] = json!({"type": "command", "command": command});
    let mut out = serde_json::to_string(&root).unwrap_or_default();
    out.push('\n');
    out
}

/// Writes the settings file for this variant (atomically) and returns its path.
pub fn write_settings(base: &Path, exe: &Path, hooks: bool) -> std::io::Result<PathBuf> {
    fs::create_dir_all(base)?;
    let name = if hooks {
        "claude-hooks-statusline.json"
    } else {
        "claude-statusline.json"
    };
    let path = base.join(name);
    let tmp = path.with_extension("tmp");
    fs::write(&tmp, settings_json(exe, hooks))?;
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
        let only: Value = serde_json::from_str(&settings_json(exe, false)).unwrap();
        assert!(only.get("hooks").is_none());
        assert_eq!(only["statusLine"]["type"], "command");
        assert!(only["statusLine"].get("refreshInterval").is_none());
        let cmd = only["statusLine"]["command"].as_str().unwrap();
        assert!(
            cmd.ends_with(" --statusline") && cmd.contains("Foyer'\\''s"),
            "{cmd}"
        );
        let both: Value = serde_json::from_str(&settings_json(exe, true)).unwrap();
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
    fn written_file_is_valid_json() {
        let d = scratch("sw");
        let p = write_settings(&d, Path::new("/x/foyer"), true).unwrap();
        assert!(serde_json::from_str::<Value>(&fs::read_to_string(p).unwrap()).is_ok());
        fs::remove_dir_all(&d).ok();
    }
}
