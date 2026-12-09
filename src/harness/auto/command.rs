//! Auto mode for shell commands. A line is cut into its simple commands (at `;`, `&&`, `||`,
//! `|`, `&`, newlines and command substitutions) and each part is judged on its own; one part
//! that asks makes the whole line ask. Cutting is deliberately crude: a separator inside quotes
//! only makes more parts, and an unknown part never runs unsandboxed, so mistakes ask.

use super::Judgement;

/// Programs that always ask, with the reason shown to the user.
const ALWAYS_ASK: [(&[&str], &str); 9] = [
    (&["sudo", "su", "doas", "pkexec"], "it runs as another user"),
    (
        &[
            "ssh", "scp", "sftp", "rsync", "ftp", "nc", "ncat", "telnet", "socat",
        ],
        "it reaches another machine",
    ),
    (&["kill", "pkill", "killall"], "it stops processes"),
    (
        &[
            "launchctl",
            "systemctl",
            "shutdown",
            "reboot",
            "halt",
            "osascript",
            "crontab",
            "security",
            "defaults",
            "diskutil",
            "mkfs",
            "dd",
            "shred",
            "open",
            "xdg-open",
        ],
        "it acts on the system outside the project",
    ),
    (
        &[
            "sh", "bash", "zsh", "fish", "dash", "ksh", "eval", "exec", "source", ".",
        ],
        "it runs code Foyer cannot inspect",
    ),
    (
        &[
            "vercel",
            "netlify",
            "fly",
            "flyctl",
            "heroku",
            "firebase",
            "wrangler",
            "aws",
            "gcloud",
            "az",
            "kubectl",
            "terraform",
            "pulumi",
            "helm",
        ],
        "it acts on a cloud account",
    ),
    (&["docker", "podman"], "containers run outside the sandbox"),
    (&["chown", "chgrp"], "it changes file ownership"),
    (&["git-filter-repo", "bfg"], "it rewrites git history"),
];

/// Interpreters that read a program from their input when given no script.
const INTERPRETERS: [&str; 6] = ["python", "python3", "node", "perl", "ruby", "php"];

/// Commands that only read; with the sandbox off these are all that run on their own.
const READ_ONLY: &[&str] = &[
    "cd", "true", "test", "ls", "cat", "head", "tail", "wc", "grep", "egrep", "fgrep", "rg", "fd",
    "find", "pwd", "echo", "printf", "which", "whereis", "type", "file", "stat", "du", "df",
    "tree", "sort", "uniq", "cut", "tr", "diff", "cmp", "date", "basename", "dirname",
];

pub(super) fn judge(line: &str, sandboxed: bool) -> Judgement {
    for part in parts(line) {
        let words = words(&part);
        let Some((program, args)) = program(&words) else {
            continue;
        };
        if let Some(reason) = risky(program, args) {
            return Judgement::Ask(format!("`{program}`: {reason}"));
        }
        if !sandboxed && !read_only(program, args) {
            return Judgement::Ask(format!(
                "`{program}` may change files and the sandbox is off"
            ));
        }
    }
    Judgement::Run
}

/// The simple commands of a line.
fn parts(line: &str) -> Vec<String> {
    // Descriptor duplication (`2>&1`) is not a separator, and `&>` is a plain redirection.
    let mut text = line
        .replace(">&1", ">/dev/null")
        .replace(">&2", ">/dev/null");
    text = text.replace("&>", ">");
    for sep in [
        "$(", "<(", ">(", "`", "&&", "||", "\n", ";", "|", "&", ")", "{", "}",
    ] {
        text = text.replace(sep, "\u{0}");
    }
    text.split('\u{0}')
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .map(str::to_owned)
        .collect()
}

/// Words with quotes removed, keeping redirections as words.
fn words(part: &str) -> Vec<String> {
    part.split_whitespace()
        .map(|w| w.trim_matches(|c| c == '"' || c == '\''))
        .filter(|w| !w.is_empty())
        .map(str::to_owned)
        .collect()
}

/// The program a part runs and its arguments, past `VAR=x` prefixes and plain wrappers.
fn program(words: &[String]) -> Option<(&str, &[String])> {
    const WRAPPERS: [&str; 6] = ["time", "nice", "nohup", "command", "env", "xargs"];
    let mut at = 0;
    while let Some(w) = words.get(at) {
        let assignment = w.contains('=') && !w.starts_with('-') && !w.starts_with('=');
        let wrapper_flag = at > 0 && w.starts_with('-') && is_wrapper(&words[at - 1..at]);
        if assignment || WRAPPERS.contains(&w.as_str()) || wrapper_flag {
            at += 1;
        } else {
            break;
        }
    }
    let first = words.get(at)?;
    let name = first.rsplit('/').next().unwrap_or(first);
    Some((name, &words[at + 1..]))
}

fn is_wrapper(prev: &[String]) -> bool {
    prev.first()
        .is_some_and(|w| ["nice", "env", "xargs"].contains(&w.as_str()))
}

fn has(args: &[String], flags: &[&str]) -> bool {
    args.iter().any(|a| flags.contains(&a.as_str()))
}

/// Short flags combined (`-rf`) contain `c`.
fn short(args: &[String], c: char) -> bool {
    args.iter()
        .any(|a| a.starts_with('-') && !a.starts_with("--") && a.contains(c))
}

/// Why a part has effects the sandbox does not contain, if it has.
fn risky(program: &str, args: &[String]) -> Option<String> {
    if let Some((_, why)) = ALWAYS_ASK
        .iter()
        .find(|(names, _)| names.contains(&program))
    {
        return Some((*why).into());
    }
    let reason = match program {
        p if INTERPRETERS.iter().any(|i| p.starts_with(i)) && interpreter_inline(args) => {
            "it runs code given inline or on its input"
        }
        "git" => return git(args),
        "gh" => return gh(args),
        "cargo" if has(args, &["publish", "login", "logout", "yank", "owner"]) => {
            "it publishes or changes a crates.io account"
        }
        "cargo" if has(args, &["install", "uninstall"]) => "it installs software",
        "npm" | "pnpm" | "yarn" | "bun" => return package_manager(args),
        "curl"
            if has_prefix(
                args,
                &[
                    "-X",
                    "-d",
                    "--data",
                    "-F",
                    "--form",
                    "-T",
                    "--upload",
                    "--json",
                    "--request",
                ],
            ) =>
        {
            "it sends data to a server"
        }
        "wget" if has_prefix(args, &["--post", "--method", "--body"]) => {
            "it sends data to a server"
        }
        "rm" if short(args, 'r') || short(args, 'R') || has(args, &["--recursive"]) => {
            "it deletes recursively"
        }
        "find" if has_prefix(args, &["-delete", "-exec", "-execdir", "-ok"]) => {
            "it deletes or runs a command for every match"
        }
        "chmod" if short(args, 'R') || has(args, &["--recursive"]) => {
            "it changes permissions recursively"
        }
        _ => return None,
    };
    Some(reason.into())
}

fn has_prefix(args: &[String], prefixes: &[&str]) -> bool {
    args.iter()
        .any(|a| prefixes.iter().any(|p| a.starts_with(p)))
}

/// `python` alone (reads stdin), `-c`, `-e`, or `-` runs code Foyer does not see.
fn interpreter_inline(args: &[String]) -> bool {
    args.is_empty() || has(args, &["-c", "-e", "-", "--eval", "-p"])
}

fn git(args: &[String]) -> Option<String> {
    let sub = args.iter().find(|a| !a.starts_with('-'))?.as_str();
    let rest: &[String] = args
        .iter()
        .position(|a| a == sub)
        .map_or(&[], |i| &args[i + 1..]);
    let named = rest.iter().any(|a| !a.starts_with('-'));
    let why = match sub {
        "push" => "it pushes to a remote",
        "reset" if has(rest, &["--hard", "--merge", "--keep"]) => "it discards work",
        "clean" | "restore" | "rebase" | "filter-branch" | "update-ref" | "replace" => {
            "it discards work or rewrites history"
        }
        "checkout"
            if short(rest, 'b') || short(rest, 'B') || has(rest, &["--", ".", "-f", "--force"]) =>
        {
            "it creates a branch or discards work"
        }
        "switch"
            if short(rest, 'c')
                || short(rest, 'C')
                || has(rest, &["--create", "--force-create"]) =>
        {
            "it creates a branch"
        }
        "branch" if named || short(rest, 'd') || short(rest, 'D') || short(rest, 'm') => {
            "it creates, renames or deletes a branch"
        }
        "tag" if named && !has(rest, &["-l", "--list"]) => "it creates or deletes a tag",
        "worktree" if has(rest, &["add", "remove", "prune", "move"]) => "it changes worktrees",
        "stash" if has(rest, &["drop", "clear"]) => "it drops stashed work",
        "commit" if has(rest, &["--amend"]) => "it rewrites the last commit",
        "remote" if has(rest, &["add", "remove", "rm", "set-url", "rename"]) => {
            "it changes remotes"
        }
        "config" if !has_prefix(rest, &["--get", "--list", "-l"]) => "it changes git configuration",
        "reflog" if has(rest, &["expire", "delete"]) => "it deletes history",
        "gc" if has_prefix(rest, &["--prune"]) => "it deletes unreachable history",
        _ => return None,
    };
    Some(why.into())
}

/// GitHub CLI: reading (list, view, status, diff, checks, watch) runs; acting on GitHub asks.
fn gh(args: &[String]) -> Option<String> {
    const READS: [&str; 6] = ["list", "view", "status", "diff", "checks", "watch"];
    let verbs: Vec<&str> = args
        .iter()
        .filter(|a| !a.starts_with('-'))
        .take(2)
        .map(String::as_str)
        .collect();
    match verbs.as_slice() {
        ["status"] | [_, "status"] => None,
        [_, verb] if READS.contains(verb) => None,
        _ => Some("it acts on GitHub".into()),
    }
}

fn package_manager(args: &[String]) -> Option<String> {
    const ACCOUNT: [&str; 10] = [
        "publish",
        "unpublish",
        "login",
        "logout",
        "adduser",
        "deprecate",
        "dist-tag",
        "owner",
        "access",
        "token",
    ];
    if has(args, &ACCOUNT) {
        return Some("it publishes or changes a registry account".into());
    }
    has(args, &["-g", "--global"]).then(|| "it installs software globally".into())
}

/// Whether a part only reads (or builds and tests the project), for the sandbox-off case.
fn read_only(program: &str, args: &[String]) -> bool {
    let first = args
        .iter()
        .find(|a| !a.starts_with('-'))
        .map(String::as_str);
    let redirects = args
        .iter()
        .any(|a| a.contains('>') && !a.ends_with("/dev/null"));
    if redirects {
        return false;
    }
    match program {
        "sed" => !short(args, 'i') && !has_prefix(args, &["--in-place"]),
        "git" => {
            matches!(
                first,
                Some(
                    "status"
                        | "log"
                        | "diff"
                        | "show"
                        | "blame"
                        | "rev-parse"
                        | "ls-files"
                        | "describe"
                        | "shortlog"
                        | "grep"
                        | "branch"
                        | "tag"
                        | "remote"
                        | "config"
                        | "reflog"
                        | "stash"
                        | "fetch"
                )
            ) && (first != Some("stash") || has(args, &["list", "show"]))
        }
        "gh" => true,
        "cargo" => matches!(
            first,
            Some("check" | "clippy" | "fmt" | "metadata" | "tree" | "test" | "build" | "doc")
        ),
        "npm" | "pnpm" | "yarn" | "bun" => {
            matches!(first, Some("test" | "ls" | "list" | "outdated"))
        }
        "go" => matches!(first, Some("test" | "vet" | "build" | "list" | "version")),
        p => READ_ONLY.contains(&p),
    }
}
