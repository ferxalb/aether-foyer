"""Fetch and authenticate a release before executing any of its build code."""
import base64
import json
import os
from pathlib import Path
import re
import subprocess
import urllib.request

REPOSITORY = "https://github.com/ferxalb/aether-foyer.git"
RELEASE_API = "https://api.github.com/repos/ferxalb/aether-foyer/releases/latest"
VERSION = re.compile(r"v(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\Z")


def version_tuple(tag):
    match = VERSION.fullmatch(tag)
    if not match:
        raise ValueError("Expected a stable version such as v0.0.1")
    return tuple(int(part) for part in match.groups())


def public_key(text):
    parts = text.strip().split()
    if len(parts) < 2 or parts[0] != "ssh-ed25519":
        raise ValueError("The release key must be an ssh-ed25519 public key")
    try:
        raw = base64.b64decode(parts[1], validate=True)
    except ValueError as error:
        raise ValueError("Invalid release public key") from error
    prefix = b"\x00\x00\x00\x0bssh-ed25519\x00\x00\x00\x20"
    if not raw.startswith(prefix) or len(raw) != len(prefix) + 32:
        raise ValueError("Invalid Ed25519 key encoding")
    return " ".join(parts[:2])


def latest():
    request = urllib.request.Request(RELEASE_API, headers={
        "Accept": "application/vnd.github+json", "User-Agent": "foyer-installer",
    })
    with urllib.request.urlopen(request, timeout=30) as response:
        release = json.loads(response.read(1024 * 1024))
    if release.get("draft") or release.get("prerelease"):
        raise ValueError("Latest release is not stable")
    tag = release["tag_name"]
    version_tuple(tag)
    return tag


def git(args, cwd):
    env = dict(os.environ, GIT_CONFIG_GLOBAL=os.devnull, GIT_CONFIG_NOSYSTEM="1",
               GIT_TERMINAL_PROMPT="0")
    return subprocess.run(
        ["git", "-c", "core.hooksPath=" + os.devnull, *args], cwd=cwd,
        env=env, text=True, capture_output=True, check=True, timeout=180,
    ).stdout.strip()


def fetch(destination, tag, key, repository=REPOSITORY):
    version_tuple(tag)
    destination.mkdir()
    git(["init", "--quiet"], destination)
    git(["fetch", "--depth=1", "--no-tags", repository,
         "refs/tags/" + tag + ":refs/tags/" + tag], destination)
    allowed = destination.parent / "allowed-signers"
    allowed.write_text('foyer-release namespaces="git" ' + public_key(key) + "\n")
    git(["-c", "gpg.format=ssh", "-c", "gpg.ssh.program=ssh-keygen",
         "-c", "gpg.ssh.allowedSignersFile=" + str(allowed.resolve()),
         "verify-tag", tag], destination)
    commit = git(["rev-parse", tag + "^{commit}"], destination)
    if not re.fullmatch(r"[0-9a-f]{40}", commit):
        raise ValueError("Unexpected release commit identifier")
    git(["checkout", "--quiet", "--detach", commit], destination)
    # Fail before Cargo can silently generate a fresh dependency lockfile.
    if not (destination / "Cargo.lock").is_file():
        raise ValueError("Release has no Cargo.lock")
    manifest = (destination / "Cargo.toml").read_text()
    package = re.search(r"(?ms)^\[package\]\s*\n(.*?)(?=^\[|\Z)", manifest)
    version = re.search(r'^version\s*=\s*"([^"]+)"\s*$', package[1], re.M) if package else None
    if not version or "v" + version[1] != tag:
        raise ValueError("Signed tag and Cargo package version disagree")
    return commit


def build(source, staging, tag):
    subprocess.run([
        "cargo", "install", "--path", str(source), "--locked", "--profile", "release",
        "--bin", "aether-foyer", "--root", str(staging),
    ], cwd=source, check=True)
    binary = staging / "bin" / "aether-foyer"
    result = subprocess.run([str(binary), "--version"], check=True,
                            capture_output=True, text=True, timeout=15)
    if result.stdout.strip() != "aether-foyer " + tag[1:]:
        raise ValueError("Built binary failed the version check")
    return binary
