# Install and update Foyer

## What a release contains

Each release publishes, together and never half-published:

| File | For |
| --- | --- |
| `foyer-<tag>-macos-universal.dmg` | Installing on macOS (drag to Applications) |
| `foyer-<tag>-windows-x86_64-setup.exe` | Installing on Windows (per user, no administrator) |
| `foyer-<tag>-macos-universal.tar.gz`, `foyer-<tag>-windows-x86_64.zip` | The in-app updater, and manual or portable use |
| `foyer-<tag>-linux-x86_64.tar.gz` | Portable Linux executable, license notices and headless helper |
| `*.minisig`, `latest.json` | Detached Minisign signatures and the update manifest |
| `SHA256SUMS`, `SHA256SUMS.minisig` | Signed checksums for all five packages and the manifest |

Choose the package for your platform and download its matching signature.

## Verify a download

Starting with `v0.1.0`, download your package and its matching `.minisig` file to the same directory. Use Minisign with a trusted copy of [foyer.pub](../foyer.pub). Confirm the public key through a channel you already trust. A key downloaded alongside a compromised package cannot establish trust by itself.

For example, run the command for your platform in the download directory, substituting the exact version you selected.

```sh
minisign -V -H -p foyer.pub -m foyer-v0.1.0-macos-universal.dmg -x foyer-v0.1.0-macos-universal.dmg.minisig
```

```powershell
minisign -V -H -p foyer.pub -m foyer-v0.1.0-windows-x86_64-setup.exe -x foyer-v0.1.0-windows-x86_64-setup.exe.minisig
```

Check the signed comment against the expected tag and file name. Stop if verification fails or the release differs. When verifying a complete release, download all five packages, `latest.json`, `SHA256SUMS` and `SHA256SUMS.minisig`. On macOS run both checks.

```sh
minisign -V -H -p foyer.pub -m SHA256SUMS -x SHA256SUMS.minisig && shasum -a 256 -c SHA256SUMS
```

The signature authenticates the checksum list. Checksums alone only detect differences. Minisign does not remove Gatekeeper or SmartScreen warnings.

## macOS

One **universal macOS app** contains native ARM64 and Intel x86_64 executables, so there is no architecture choice. The deployment target is macOS 12.0; this is a build target, not a claim that the GUI has been tested on every macOS version.

Open the `.dmg`, drag **Foyer** onto **Applications** and open it. Administrator access is unnecessary for the app itself; copying into `/Applications` uses your account's normal rights.

The app is ad-hoc signed for structural integrity. It is **not Apple Developer ID signed or notarized**, so Gatekeeper asks for confirmation on first launch: Control-click Foyer and choose **Open**, or allow it in **System Settings › Privacy & Security**. Developer ID signing and notarization remain separate release work.

## Windows

Run the `-setup.exe`. It installs for your user only, under `%LOCALAPPDATA%\Programs\Foyer`, adds a Start menu entry and an entry in **Installed apps**, and needs no administrator rights. That folder is deliberately user-writable: the in-app updater replaces the executable in place. Uninstalling removes only what the installer put there; your settings and projects are not touched.

The installer and the executable are **not Authenticode signed** (this needs a code-signing certificate), so Windows SmartScreen may warn on first run. Verify the download before opening it. The portable `.zip` holds the same executable; the updater works on it too, as long as the folder is writable and on the same drive as Foyer's data folder.

Windows support as a whole remains unverified; see [known issues](../KNOWN_ISSUES.md).

## Linux x86_64

The portable package targets Ubuntu 24.04 x86_64. It dynamically links system libraries. Older distributions may require a [source build](#with-cargo). A graphical session and Vulkan driver are needed for desktop use. On Ubuntu, install missing dependencies as needed. The command sandbox also needs `bubblewrap` and permission to create user namespaces.

```sh
sudo apt install minisign libxkbcommon-x11-0 libx11-xcb1 libwayland-client0 libfontconfig1 libvulkan1 bubblewrap
```

Place a trusted copy of [foyer.pub](../foyer.pub) alongside the archive and signature. Substitute your release tag. Check that the signed comment names the expected version and package before extracting.

```sh
tag=v0.1.0
name="foyer-$tag-linux-x86_64"
minisign -V -H -p foyer.pub -m "$name.tar.gz" -x "$name.tar.gz.minisig"
```

After successful verification, extract into a fresh directory and launch as your normal user.

```sh
tar -xzf "$name.tar.gz"
"./$name/bin/aether-foyer"
```

To update, verify and unpack the next version in its own directory. Linux archives are distributed separately from the in-app updater. For headless use, see the [remote guide](remote.md).

## With cargo

```sh
cargo install --git https://github.com/ferxalb/aether-foyer --locked aether-foyer
```

This builds the release profile from the repository and installs `aether-foyer` into cargo's `bin` folder. It needs Rust 1.85 or newer, and on Linux the system libraries the build lists. `--locked` is mandatory: the repository pins dependency versions and carries patched copies of two crates (a Metal rendering fix and a bounded terminal parser) that only apply when the repository itself is the build root. For the same reason Foyer cannot be published on crates.io, where those patches would be ignored.

A cargo install is a bare executable: on macOS there is no app bundle or Dock icon, and the in-app updater refuses to touch it, because cargo keeps its own record of what it installed. Update with the same command plus `--force`. The macOS disk image and the Windows installer are the supported ways to get updates inside the app.

## In-app updates

In **Settings › About**, choose **Check for updates**, then **Download and install** when a release is available. Foyer downloads the archive for your platform, verifies its Minisign signature against the key built into the app *before* anything is unpacked, unpacks it beside the installed copy, checks it, and then switches the two with renames. If any step fails, the installed copy is left as it was. The previous version is kept (one only), and **Restore** in About switches back. Running sessions are never stopped: the new version starts the next time you open Foyer. Enable **Include release candidates** in About to check for previews; updates never downgrade.

Unpacking accepts only regular files and folders: links, absolute or parent-directory paths and oversized archives are refused. On macOS the bundle's code signature is checked too; on Windows the new executable must report the announced version.

If Foyer cannot write to its own folder (for example it sits in a read-only location), it says so and changes nothing. Install or move it somewhere you can write, or install the newer release by hand.

## Releases

A release tag must match the package version and lockfile and point to a validated commit on `main`. Update those versions and the dated changelog before tagging each candidate or stable release. Review [known issues](../KNOWN_ISSUES.md) and smoke-test actual agent sessions; CI success alone does not verify desktop interaction or long-running behavior.

Pushing the matching tag publishes the release automatically:

```sh
git tag v0.1.0
git push origin v0.1.0
```

The release notes are built by `scripts/release/notes.sh`: an optional hand-written intro from `docs/releases/<tag>.md` (write it before tagging), then the commits since the previous release and a comparison link.

RC tags use the form `vX.Y.Z-rc.N`, with a positive candidate number. They are published as prereleases without being marked latest.

The `Release` workflow verifies the tag, builds and tests natively on ARM64 and Intel, packages the universal app and the disk image, builds and tests the Windows installer and Linux archive, signs and verifies the five packages and checksum list with Minisign, publishes everything together with `latest.json`, and then mounts the published disk image and runs the published Windows installer and verifies the signed Linux archive before checking its executable version. Nobody needs to be present, and a release is never visible without its signatures. If a step before publication fails, nothing is published. If only the final checks fail, the release exists and the run is marked failed; fix forward with a new version and never move a tag.

### One-time setup

The update signing key is a Minisign key stored as the secret `FOYER_UPDATE_SIGNING_KEY` of the `release` environment, which only runs for `v*` tags. The base64 of its public key file is pinned in `src/update/mod.rs`, and the workflow refuses to publish an archive that does not verify against that pin. Rotating the key is a reviewed change shipped in a release signed by the old key.

Anyone who can push tags or change workflows on this repository can publish a release the app will trust. Consider protecting `main` and restricting who can create `v*` tags in the repository settings. The secrets `FOYER_RELEASE_SIGNING_KEY` and `FOYER_RELEASE_SIGNING_KEY_PASSPHRASE` belonged to the removed shell installer and can be deleted from the environment.

The publish job is limited to `ferxalb/aether-foyer`. Before the first tag in a fresh repository, configure the protected `release` environment, its tag policy and signing secret there. Keep the private key outside Git. Retain `foyer.pub` and its matching updater pin for existing installations. Run `sh scripts/tests/sign_update_test.sh` with disposable keys before release.

A valid signature ties the bytes to the signing key. It does not establish which workflow ran or whether the build is reproducible.

## Why universal

Apple documents universal Mach-O files containing ARM64 and x86_64 slices, with native architecture selection. Foyer has one app executable and shared embedded fonts and icon resources; the packager rejects non-system dynamic library dependencies. One download avoids an architecture choice and a second update channel. The cost is downloading and storing both executable slices.

Universal does **not** mean one compilation: CI builds and tests natively on `macos-15` (ARM64) and `macos-15-intel` (Intel), checks each executable's version and architecture, then combines them with `lipo`, checks the result, signs the final bundle ad-hoc and produces the archive and the disk image. The release tooling is plain `sh` plus tools that ship with macOS and GitHub runners (the Windows installer script is built by NSIS); none of it is shipped in the app.

- [Apple: Building a universal macOS binary](https://developer.apple.com/documentation/apple-silicon/building-a-universal-macos-binary)
- [GitHub: hosted runner architectures and labels](https://docs.github.com/en/actions/reference/runners/github-hosted-runners)

## Building from source

Contributors build with Cargo as described in the README. For a plain install from source see [With cargo](#with-cargo).

## Brand assets

`assets/brand/foyer.png` is the transparent master and `assets/brand/Foyer.icns` contains the macOS icon sizes. About uses the embedded PNG; app bundles use the ICNS. Generation details are retained in `assets/brand/provenance.json`.
