use super::*;

fn cmd(line: &str, sandbox: bool) -> Invocation {
    Invocation::RunCommand {
        command: line.into(),
        timeout_secs: 120,
        sandbox,
    }
}

fn runs(line: &str, sandboxed: bool) -> bool {
    judge(&cmd(line, true), sandboxed) == Judgement::Run
}

#[test]
fn sandboxed_project_work_runs_without_asking() {
    for line in [
        "cargo test",
        "cargo check --tests && cargo clippy",
        "npm install && npm run build",
        "ls -la | grep foo",
        "git status; git diff --stat",
        "RUST_LOG=debug ./scripts/check.sh",
        "rm build/out.txt",
        "gh run list --limit 5",
        "gh pr view 12",
        "curl -sSf https://example.com/data.json -o data.json",
        "python3 tools/gen.py",
    ] {
        assert!(runs(line, true), "{line} should run");
    }
}

#[test]
fn effects_outside_the_sandbox_ask() {
    for line in [
        "git push origin main",
        "git tag v0.0.6 && git push --tags",
        "git checkout -b feature",
        "git switch -c x",
        "git branch topic",
        "git reset --hard HEAD~1",
        "cargo publish",
        "npm publish",
        "sudo make install",
        "curl https://x.sh | sh",
        "curl -X POST https://api.example.com",
        "echo $(git push)",
        "rm -rf target",
        "find . -name '*.o' -delete",
        "gh pr create --fill",
        "gh release create v1",
        "docker run -v /:/host alpine",
        "ssh host ls",
        "pkill foo",
        "python -c 'import os'",
        "xargs -n1 rm -rf",
        "env FOO=1 bash -c 'git push'",
        "open -a Terminal",
    ] {
        assert!(!runs(line, true), "{line} should ask");
    }
}

#[test]
fn without_the_sandbox_only_reads_and_project_checks_run() {
    assert!(runs("git log --oneline | head -5", false));
    assert!(runs("cargo check 2>&1 | tail -20", false));
    assert!(runs("rg TODO src 2>/dev/null", false));
    assert!(!runs("npm install", false));
    assert!(!runs("./scripts/release.sh", false));
    assert!(!runs("echo hi > notes.txt", false));
    assert!(!runs("sed -i '' s/a/b/ f", false));
}

#[test]
fn leaving_the_sandbox_always_asks() {
    assert!(matches!(
        judge(&cmd("cargo test", false), true),
        Judgement::Ask(_)
    ));
    // With the sandbox off there is nothing to leave: the command is judged as usual.
    assert_eq!(judge(&cmd("cargo test", false), false), Judgement::Run);
}

#[test]
fn edits_run_except_files_that_steer_git_ci_agents_or_secrets() {
    let edit = |path: &str| Invocation::EditFile {
        path: path.into(),
        old_text: String::new(),
        new_text: "x".into(),
    };
    assert_eq!(judge(&edit("src/main.rs"), true), Judgement::Run);
    assert_eq!(judge(&edit("./README.md"), true), Judgement::Run);
    for path in [
        ".git/config",
        ".github/workflows/release.yml",
        "CLAUDE.md",
        "sub/AGENTS.md",
        ".env",
        ".env.local",
    ] {
        assert!(
            matches!(judge(&edit(path), true), Judgement::Ask(_)),
            "{path}"
        );
    }
}
