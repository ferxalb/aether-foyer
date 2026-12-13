# Security Policy

For everyday use, see [Trust, permissions and privacy](TRUST.md). For download verification, see the [installation guide](docs/installation.md#verify-a-download).

## Supported versions

Security fixes are made for the latest release. Please update before reporting, and confirm the problem still occurs.

## Reporting a vulnerability

Do not open a public issue for a security problem.

Use GitHub's private reporting: open the repository's **Security** tab and choose **Report a vulnerability**. Include:

- what the problem is and which part of Foyer it affects,
- the steps, files or input needed to reproduce it,
- the version and platform,
- the impact you expect (for example, a command running outside the sandbox, a secret reaching history, or an update accepted without a valid signature).

You can expect an acknowledgement within a few days. We will keep you informed while we investigate, and credit you in the release notes if you wish.

## Scope

Of particular interest:

- the command sandbox and approval flow for work sessions,
- masking of secrets in saved history and logs,
- the updater: signature verification, archive extraction and rollback,
- handling of credentials stored for agents and providers,
- terminal and PTY handling.

Out of scope: problems that need an already-compromised machine or account, issues in third-party agent CLIs or providers (report those to their owners), and the documented limits listed in [KNOWN_ISSUES.md](KNOWN_ISSUES.md).

Please do not test against other people's systems or data, and give us reasonable time to fix a problem before disclosing it.
