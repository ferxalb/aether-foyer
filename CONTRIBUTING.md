# Contributing to AETHER Foyer

Thanks for your interest. Bug reports, ideas and pull requests are welcome.

## Before you start

- Search existing issues first. For a bug, use the bug report form; for an idea, the feature request form.
- For anything larger than a small fix, open an issue to discuss it before writing code.
- Security problems go through the private process in [SECURITY.md](SECURITY.md), never a public issue.
- By contributing you agree that your work is licensed under the [Apache License 2.0](LICENSE).

## Building and testing

```sh
cargo build --release
cargo test
```

Run tests in debug mode. A few generated UI tests only work with debug assertions, as described in [KNOWN_ISSUES.md](KNOWN_ISSUES.md). Pull requests are also checked by CI on macOS, Windows and Linux.

## Guidelines

- **Keep modules small.** A file stays under about 400 lines (tests included), a function under about 60. Split before a file grows past that.
- **One responsibility per module.** State and rules without UI live apart from rendering, menus and dialogs.
- **Reuse the shared UI.** Compose the components in `src/ui` and take colors, spacing and type from the theme (`assets/theme.css`) instead of restyling each screen.
- **Test the real path.** UI tests should use the same input a person uses, such as clicks on real element bounds, not only direct method calls.
- **Stay in scope.** Foyer is a native Rust app on GPUI. A web runtime, a custom renderer or a custom VT parser are out of scope.
- **No secrets or personal data** in code, tests, docs or screenshots. Documentation must not contain machine details such as hardware models, usernames or home-directory paths.
- **Dependencies.** Avoid new crates unless they are clearly worth it, and say why in the pull request.

## Pull requests

1. Fork the repository and make your change on your fork.
2. Add or update tests, and add a line under `[Unreleased]` in [CHANGELOG.md](CHANGELOG.md) (Added, Changed or Fixed). Only describe what you actually ran.
3. Fill in the pull request template and keep the change focused.

Maintainers may ask for changes or decline a change that does not fit the project's direction.

## Conduct

Participation is governed by the [Code of Conduct](CODE_OF_CONDUCT.md).
