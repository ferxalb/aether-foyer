# Install and update Foyer

The first public release is **v0.0.1**. The installer and release workflow are implemented; the trusted public signing key and first signed release still need to be provisioned. Build from source as described in the [README](../README.md) until they are available.

The source installer builds Foyer with Cargo from an authenticated stable release. It supports macOS and Linux, requires Python 3.9+, Git with SSH signature support, `ssh-keygen` and a working Rust toolchain. macOS also needs the Xcode command line tools. Linux needs the development libraries listed in the CI workflow; the full Linux application has not yet been validated.

## First installation

Obtain the maintainer's Ed25519 **public** release key and verify its fingerprint through an independent trusted channel. A key downloaded alongside an untrusted installer is not an independent trust anchor. Review or obtain the installer from a trusted checkout before running it; release signatures authenticate the app source, not an installer you already executed.

```sh
git clone https://github.com/ferxalb/aether-foyer.git
cd aether-foyer
ssh-keygen -lf release-key.pub
python3 scripts/install.py install --key release-key.pub
```

`release-key.pub` is a placeholder for the independently verified public key file. The release key has not been provisioned in this repository yet. Installation intentionally fails until a trusted key and a signed, published release are available. The installer never creates a production signing key or trusts an arbitrary key from the network.

By default the installer selects GitHub's latest published stable release. Use `--version v0.0.1` to select a specific signed stable version. The version must agree with the signed source's package version. Prereleases and unsigned or incorrectly signed tags are rejected before Cargo executes build code.

The executable is linked into Cargo's `bin` directory, which must be on `PATH`. No administrator access is required. This is a Cargo-built source installation managed by Foyer's installer, rather than an entry in Cargo's global installed-package registry. The app includes a vendored graphics fix, so keep the full verified checkout during the build.

## Updates and recovery

Use the same trusted installer checkout:

```sh
python3 scripts/install.py status
python3 scripts/install.py update
python3 scripts/install.py rollback
```

- Updates reuse the public key pinned at first installation. A different key is refused; key rotation needs a separate reviewed migration.
- Dependencies use the signed checkout's `Cargo.lock` with Cargo's `--locked` option. This fixes dependency resolution; it does not promise identical binaries across toolchains.
- The new binary is built in a temporary staging area and checked with `--version`. Build or signature failures leave the active installation unchanged.
- Each completed version has its own directory and receipt containing the version, commit, signing key, binary SHA-256 and previous version. Files are flushed before activation.
- An atomic symlink replacement activates the binary together with its receipt. A process interruption during activation leaves either the old or the complete new installation selected. A lock rejects simultaneous installer operations.
- `status`, updates and rollback verify the stored binary hash. A damaged active binary or backup causes an error rather than silent replacement. The receipt detects accidental corruption; it is not protection against someone who can rewrite both the binary and receipt as your user.
- Automatic downgrades are rejected. `rollback` explicitly selects the previous retained installation after checking its integrity and signing-key continuity. Repeated rollback walks the recorded history; it is not an undo/redo toggle.
- The installer never stops running sessions or changes project configuration. Restart Foyer after an update or rollback. Older builds remain on disk for recovery; there is no automatic pruning.

Use `--cargo-home DIRECTORY` consistently if you need an isolated installation. The default follows `CARGO_HOME`. Existing executables or symlinks belonging to another installation are preserved; move them aside deliberately before migrating. Do not use `cargo install --force` over an installer-managed executable.

## Release operation

1. Keep the production SSH signing private key outside the repository. Publish its public key and fingerprint through the project's trusted distribution channels. Configure the repository Actions variable `FOYER_RELEASE_PUBLIC_KEY` with the exact public key. No private signing key belongs in Actions for this workflow.
2. Update the package version and lockfile, run the application and installer checks, and commit the reviewed source. Create an annotated SSH-signed `vMAJOR.MINOR.PATCH` tag for that commit using the maintainer's release key. Never move or reuse a published tag.
3. Push that signed tag. The **Verified release** workflow authenticates it against the configured public key, checks the package version, tests the installer and app, and builds the macOS release. Missing key configuration, unsigned tags, mismatched versions and failed checks stop publication.
4. The workflow packages an architecture-specific `Foyer.app` with the app icon, the installer scripts and an archive checksum, then creates a **draft** GitHub release. Review the draft and publish it when ready. Published assets are never overwritten by the workflow; a repeated run fails at release creation.
5. Published stable releases become discoverable by `update`. Drafts remain unavailable to automatic latest-release discovery. Maintainers can rerun the workflow against the existing signed tag after a CI failure.

The macOS archive is not Apple Developer ID signed or notarized. Its checksum detects transfer corruption; it is not publisher authentication. The source installer authenticates the signed Git tag instead of trusting this archive. Windows installer support and an in-app updater are not implemented. This workflow does not publish to crates.io.

## Brand assets

The Foyer mark combines an open doorway with a terminal prompt. The ivory mark on a charcoal tile matches the app's restrained dark interface. `assets/brand/foyer.png` is the transparent master, and `assets/brand/Foyer.icns` contains the macOS icon sizes. About uses the embedded PNG; release app bundles use the ICNS. Generation details are retained in `assets/brand/provenance.json`.
