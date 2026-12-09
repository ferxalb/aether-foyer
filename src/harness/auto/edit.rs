//! Auto mode for edits: project files run, files that steer tools, CI or credentials ask.

use super::Judgement;

/// Path prefixes (project-relative, `/`-separated) whose edits always ask.
const GUARDED_DIRS: [&str; 4] = [".git/", ".github/", ".gitlab/", ".circleci/"];
/// File names whose edits always ask, wherever they are.
const GUARDED_NAMES: [&str; 6] = [
    "CLAUDE.md",
    "AGENTS.md",
    ".gitlab-ci.yml",
    ".npmrc",
    ".netrc",
    ".git-credentials",
];

pub(super) fn judge(path: &str) -> Judgement {
    let path = path.trim_start_matches("./").replace('\\', "/");
    let name = path.rsplit('/').next().unwrap_or(&path);
    if GUARDED_DIRS
        .iter()
        .any(|d| path.starts_with(d) || path == d.trim_end_matches('/'))
    {
        return Judgement::Ask(format!("it changes {path}, which controls git or CI"));
    }
    if GUARDED_NAMES.contains(&name) {
        return Judgement::Ask(format!("{name} steers agents or holds credentials"));
    }
    if name == ".env" || name.starts_with(".env.") {
        return Judgement::Ask(format!("{name} usually holds secrets"));
    }
    Judgement::Run
}
