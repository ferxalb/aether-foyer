# Install and update Foyer

## macOS binary distribution

The new distribution format is one **universal macOS app** containing native ARM64 and Intel x86_64 executables. Installation and updates download compiled binaries. Users need no Python, Rust, Git, Xcode or signing-key setup. The deployment target is macOS 12.0; this is a build target, not a claim that the GUI has been tested on every macOS version.

Universal distribution starts with **v0.0.1**. A usable release contains the universal archive, `SHA256SUMS` and `SHA256SUMS.sig`. The existing release signing key is configured and embedded; users do not provide a key.

Install the latest published universal release:

```sh
curl -fsSL https://raw.githubusercontent.com/ferxalb/aether-foyer/main/scripts/install.sh | sh
```

Open **Foyer** in your home Applications folder. Installation creates `~/Applications/Foyer.app`, pointing to a complete versioned app in the local Foyer distribution directory. Administrator access is unnecessary. An existing unmanaged app at that path is preserved and causes installation to stop.

The same command is also the updater: run it again and it moves to the latest published release, or stays put if you are already current. It never downgrades. `update` is accepted as an explicit alias that refuses to run when Foyer is not installed:

```sh
curl -fsSL https://raw.githubusercontent.com/ferxalb/aether-foyer/main/scripts/install.sh | sh -s -- update
```

Replace `update` with `status` to inspect the installed version or `rollback` to restore the previous retained version. An optional second argument selects a stable version, for example `install v0.0.1`. Updates refuse downgrades. Rollback follows the recorded installation history; it is not an undo/redo toggle.

The installer embeds the existing release public key. It authenticates the manifest using an SSH signature in the dedicated `foyer-artifact` namespace, checks the archive SHA-256 and bundle integrity, and stages the entire new app before switching the application symlink with a rename. Failed downloads, invalid signatures and failed checks leave the active app unchanged. Running sessions are not stopped: restart Foyer when convenient. Configuration and project folders are not modified.

Each version retains its signed manifest, signature and original archive. Status, updates and rollback verify the signature, archive hash and complete installed bundle against that archive. Retained versions are not deleted automatically. A directory lock prevents concurrent operations. An abrupt termination can leave a stale lock; remove only the named lock directory after confirming no installer is running. The activation rename protects against partial process interruption, but the shell installer does not claim power-loss durability or protection from a malicious process running as your user.

The initial shell script is trusted through GitHub HTTPS and repository control. Artifact signatures protect the subsequent archive download; they cannot protect an installer that has already been replaced. Key changes require a deliberate reviewed installer migration.

The bundle is ad-hoc signed for structural integrity. **SSH artifact signing is not Apple Developer ID signing or notarization**, so it does not establish Gatekeeper trust. Do not strip quarantine or disable Gatekeeper in the installer. Developer ID and notarization remain separate release work.

## Release candidates

The first preview for v0.0.2 is **v0.0.2-rc.1**. RCs are signed with the same
release key and verified like stable releases. They are marked as prereleases;
the usual installer command continues to select the latest stable version.

To update an existing managed installation to this RC:

```sh
curl -fsSL https://raw.githubusercontent.com/ferxalb/aether-foyer/main/scripts/install.sh | sh -s -- update v0.0.2-rc.1
```

For a first installation, replace `update` with `install`. The installer must be
the current script: the original v0.0.1 script accepts stable versions only.
No compilation is required on your computer.

You can run the update inside Foyer. It downloads and verifies the RC, retains
the existing installation for rollback and changes the app selected for the next
launch. It does not replace the running process or transfer its live sessions.
Finish or safely pause your agents, save anything needed from the current
conversation, then quit and reopen Foyer from your home Applications folder.
Quitting still stops the running child processes; restoring saved tabs starts
fresh processes rather than reconnecting them.

Status and rollback use the same installer commands documented above. Rollback
switches back to the retained build; restart when ready. Explicit RC updates
compare their numeric candidate number, and the stable release of the same base
version supersedes all of its RCs. While an RC newer than the latest stable is
installed, the default update command refuses to downgrade it; use rollback to
return to the previous stable version.

## Why universal

Apple documents universal Mach-O files containing ARM64 and x86_64 slices, with native architecture selection. Foyer has one app executable and shared embedded fonts/icon resources; the packager rejects non-system dynamic library dependencies. One universal download avoids a user architecture choice and a second update channel. The cost is downloading and storing both executable slices; exact archive size must be measured from successful builds, not estimated as a benchmark.

Universal does **not** mean one compilation: CI builds and runs tests natively on `macos-15` (ARM64) and `macos-15-intel` (Intel), checks each executable's version and architecture, then combines them using `lipo`. It verifies the resulting architecture set and system-library dependencies, checks its native version, signs the final bundle ad-hoc and produces one archive. The release tooling is plain `sh` with tools that ship with macOS and GitHub runners; none of it is shipped in that archive. No builds or compilation tests should run on the maintainer's workstation.

- [Apple: Building a universal macOS binary](https://developer.apple.com/documentation/apple-silicon/building-a-universal-macos-binary)
- [GitHub: hosted runner architectures and labels](https://docs.github.com/en/actions/reference/runners/github-hosted-runners)

Linux and Windows are outside this binary release pipeline. Their full application support remains unverified. Intel GUI behavior and older macOS versions require actual smoke testing beyond native unit tests and the `--version` check.

## Release operation

The current candidate is **v0.0.2-rc.1**. A release tag must match the package
version and lockfile and point to a validated commit on `main`. Update those
versions and the dated changelog before tagging each candidate or stable release.
Review [known issues](../KNOWN_ISSUES.md) and smoke-test actual agent sessions;
CI success alone does not verify desktop interaction or long-running behavior.

Once that preparation is complete, pushing the matching tag publishes the release automatically:

```sh
git tag v0.0.2-rc.1
git push origin v0.0.2-rc.1
```

RC tags use the form `vX.Y.Z-rc.N`, with a positive candidate number. The workflow publishes them as prereleases without marking them latest. Stable tags retain the stable publication behavior.

The tag must match the `Cargo.toml` version and point at a commit on `main`. The `Release` workflow then verifies this, builds and tests natively on ARM64 and Intel, packages the universal app, signs the checksum manifest, creates the release with the archive, `SHA256SUMS` and `SHA256SUMS.sig` in one operation and installs the published release on both architectures. Nobody needs to be present, and a release is never visible without its signature. If a step before publication fails, nothing is published. If only the final install test fails, the release exists and the run is marked failed; fix forward with a new version and never move a tag.

### One-time setup

The workflow signs with the existing release key stored as a secret of the `release` environment, which only runs for `v*` tags. Run once, with the private key whose public half is pinned in `scripts/install.sh`:

```sh
gh secret set FOYER_RELEASE_SIGNING_KEY --env release --repo ferxalb/aether-foyer < /path/to/existing-signing-key
```

If the key is protected by a passphrase, also store the passphrase; the workflow decrypts a temporary copy on the runner and deletes it:

```sh
gh secret set FOYER_RELEASE_SIGNING_KEY_PASSPHRASE --env release --repo ferxalb/aether-foyer
```

The signing step refuses any key that does not match the pinned one. Trade-off: the key is now held by GitHub Actions, so anyone who can push tags or change workflows on this repository can publish a release the installer will trust. Consider protecting `main` and restricting who can create `v*` tags in the repository settings. Rotating the key means changing the pin in `install.sh` and releasing a new installer.

Signed releases are authenticated by the SSH signature and archive SHA-256; the signature proves the bytes came from this repository's workflow, not that the build is reproducible. Releases are not Apple Developer ID signed or notarized.

## Building from source

Contributors build with Cargo as described in the README. There is no source installer; the supported end-user path is the signed binary installer above.

## Brand assets

`assets/brand/foyer.png` is the transparent master and `assets/brand/Foyer.icns` contains the macOS icon sizes. About uses the embedded PNG; app bundles use the ICNS. Generation details are retained in `assets/brand/provenance.json`.

## Repository settings

The `release` environment holds the signing secret and only runs for `v*` tags. No branch or tag rulesets are configured; add them in Settings › Rules if you want signed-commit or review requirements.
