# Changelog

Notable changes to AETHER Foyer are recorded here, grouped by release.

## [Unreleased]

## [0.1.1] - 2026-12-22

### Security

- Fixed URL redaction stopping after the first passwordless URL on a line, fixed multi-flag separator spacing in redacted output, and rejected multiline private-key `BEGIN` headers in streaming redaction (`src/work/redact.rs`, `src/work/redact/carry.rs`).

### Changed

- Shared stored turns via `Arc<Turn>` (`StepKind::Turn(Arc<Turn>)` and `TurnSetup.earlier: Vec<Arc<Turn>>`) so starting a new agent turn avoids deep-cloning every earlier turn (copy-on-write on mutation).
- Reduced hot-path CPU and memory allocations across terminal rendering and search, PTY flushing, redaction, output buffering, Markdown parsing, syntax highlighting, process UTF-8 decoding, harness context sizing and file editing, agent log parsing, and the work timeline UI.

### Fixed

- Fixed TOML syntax highlighting corrupting token ranges when an unshifted value token ended at `key_end + 1` (e.g., `foo = "ba"`).
- Guarded `Metrics::painted` against calling `unwrap()` before `output()` records a start time.
- Scoped test-only redaction-scan helpers (`redact::changes`, `store::scan::holds_unmasked`) to `#[cfg(test)]` to remove compiler warnings.

## [0.1.0] - 2026-12-13

### Added

- Added a README banner and a short walkthrough of reviewing and approving an edit in Foyer’s scripted demo.

- Added a portable Linux x86_64 archive to the release workflow, including a Minisign signature, SHA-256 checksum and executable checks before and after publication.
- Project trust in the Work composer. Restricted projects require approval for agent edits and commands, skip automatic repository instructions and disable built-in Git tools across the agent tree. Trust can be revoked and expires with the window.

### Security

- Added verified Minisign signatures for macOS and Windows installers and a signed SHA-256 list covering both installers, both updater archives and the update manifest.
- Limited automatic repository instructions to regular files and bounded reads, skipping symbolic links.
- Excluded common credential paths from built-in file tools and Git diffs. Masked recognizable secrets in prompts, repository instructions and tool results sent to models. Improved masking for private key bundles, quoted assignments and authorization headers.

### Changed

- Reworked the preview README around a sample project and added a [trust and privacy guide](TRUST.md) covering agent permissions, network access and local history.

### Fixed

- Verify the exact `.minisig` file even when Minisign defaults to `.minisig2`.

- Linux CI now installs Bubblewrap, grants it user namespaces on the runner and checks it before command tests.
- Corrected the approval and sandbox documentation, settings descriptions and action inspector to explain Auto, network access and platform limits. Execution rules are unchanged.
