# Install and update Foyer

## macOS binary distribution

The new distribution format is one **universal macOS app** containing native ARM64 and Intel x86_64 executables. Installation and updates download compiled binaries. Users need no Python, Rust, Git, Xcode or signing-key setup. The deployment target is macOS 12.0; this is a build target, not a claim that the GUI has been tested on every macOS version.

Universal distribution starts at **v0.0.2**. The earlier v0.0.1 draft contains the old ARM64-only archive and does not support this installer. A usable release contains the universal archive, `SHA256SUMS` and `SHA256SUMS.sig`. The existing release signing key is configured and embedded; users do not provide a key.

Install the latest published universal release:

```sh
curl -fsSL https://raw.githubusercontent.com/ferxalb/aether-foyer/main/scripts/install.sh | sh
```

Open **Foyer** in your home Applications folder. Installation creates `~/Applications/Foyer.app`, pointing to a complete versioned app in the local Foyer distribution directory. Administrator access is unnecessary. An existing unmanaged app at that path is preserved and causes installation to stop.

Update with the same installer:

```sh
curl -fsSL https://raw.githubusercontent.com/ferxalb/aether-foyer/main/scripts/install.sh | sh -s -- update
```

Replace `update` with `status` to inspect the installed version or `rollback` to restore the previous retained version. An optional second argument selects a stable version, for example `install v0.0.2`. Updates refuse downgrades. Rollback follows the recorded installation history; it is not an undo/redo toggle.

The installer embeds the existing release public key. It authenticates the manifest using an SSH signature in the dedicated `foyer-artifact` namespace, checks the archive SHA-256 and bundle integrity, and stages the entire new app before switching the application symlink with a rename. Failed downloads, invalid signatures and failed checks leave the active app unchanged. Running sessions are not stopped: restart Foyer when convenient. Configuration and project folders are not modified.

Each version retains its signed manifest, signature and original archive. Status, updates and rollback verify the signature, archive hash and complete installed bundle against that archive. Retained versions are not deleted automatically. A directory lock prevents concurrent operations. An abrupt termination can leave a stale lock; remove only the named lock directory after confirming no installer is running. The activation rename protects against partial process interruption, but the shell installer does not claim power-loss durability or protection from a malicious process running as your user.

The initial shell script is trusted through GitHub HTTPS and repository control. Artifact signatures protect the subsequent archive download; they cannot protect an installer that has already been replaced. Key changes require a deliberate reviewed installer migration.

The bundle is ad-hoc signed for structural integrity. **SSH artifact signing is not Apple Developer ID signing or notarization**, so it does not establish Gatekeeper trust. Do not strip quarantine or disable Gatekeeper in the installer. Developer ID and notarization remain separate release work.

## Why universal

Apple documents universal Mach-O files containing ARM64 and x86_64 slices, with native architecture selection. Foyer has one app executable and shared embedded fonts/icon resources; the packager rejects non-system dynamic library dependencies. One universal download avoids a user architecture choice and a second update channel. The cost is downloading and storing both executable slices; exact archive size must be measured from successful builds, not estimated as a benchmark.

Universal does **not** mean one compilation: CI builds and runs tests natively on `macos-15` (ARM64) and `macos-15-intel` (Intel), checks each executable's version and architecture, then combines them using `lipo`. It verifies the resulting architecture set and system-library dependencies, checks its native version, signs the final bundle ad-hoc and produces one archive. Python is a maintainer/CI tool and is never shipped in that archive. No builds or compilation tests should run on the maintainer's workstation.

- [Apple: Building a universal macOS binary](https://developer.apple.com/documentation/apple-silicon/building-a-universal-macos-binary)
- [GitHub: hosted runner architectures and labels](https://docs.github.com/en/actions/reference/runners/github-hosted-runners)

Linux and Windows are outside this binary release pipeline. Their full application support remains unverified. Intel GUI behavior and older macOS versions require actual smoke testing beyond native unit tests and the `--version` check.

## Release operation

1. Commit the reviewed source with matching package version and lockfile. Create an annotated SSH-signed stable tag with the existing maintainer key. Never move or reuse a released tag. The Actions variable `FOYER_RELEASE_PUBLIC_KEY` and the installer's embedded public key must agree.
2. Push the signed tag. `Verified release` authenticates it before invoking the shared macOS CI workflow at the verified commit. Both native builds/tests and the installer integration tests must pass before the universal archive is attached to a new **draft** release. CI never receives a private release key.
3. Download the draft assets into a clean directory with `gh release download TAG --dir dist`. Review the artifact and test the GUI on both Mac architectures. Sign its exact checksum manifest using the existing key:

   ```sh
   python3 scripts/sign_artifacts.py TAG --key /path/to/existing-signing-key --directory dist
   ```

   This maintainer-only command verifies the signed source tag, the pinned public key, archive checksum, universal architecture set, bundle version and bundle integrity before creating and verifying `dist/SHA256SUMS.sig`. It does not upload or publish anything. The SSH signature authenticates the bytes the maintainer approves; it does not prove a reproducible build.
4. Upload only the new signature with `gh release upload TAG dist/SHA256SUMS.sig`, review all three assets, then publish the draft. Do not replace published assets. A published release missing the signature fails installation rather than falling back to an unsigned archive.

The existing v0.0.1 tag/draft is not rewritten by this change. Release this format under a new version. A failed run may be retried against its original signed tag, but creating a draft with an existing release name fails rather than replacing its assets.

## Source installation for contributors

The previous Cargo-based installer remains available as an explicit developer tool at `scripts/install.py`; its signature pinning, receipts, atomic activation and rollback are unchanged. It is not the end-user distribution path and is not shipped in the universal app. Its `--key` option requires the trusted public half of the existing signing key, not a new key. Do not replace a source-installer-managed executable with `cargo install --force`.

## Brand assets

`assets/brand/foyer.png` is the transparent master and `assets/brand/Foyer.icns` contains the macOS icon sizes. About uses the embedded PNG; app bundles use the ICNS. Generation details are retained in `assets/brand/provenance.json`.
