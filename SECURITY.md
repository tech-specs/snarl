# Security policy

## Reporting a vulnerability

Report security issues with **GitHub private vulnerability reporting**.
The repository owner turns that on in GitHub (Settings → Code security).
There is no personal email or phone number for reports.

https://github.com/tech-specs/snarl/security/advisories/new

Do not open a public issue, pull request, or discussion for a vulnerability.

Please include:

- The Snarl version or commit (`snarl --version`, or `git rev-parse HEAD`)
- OS and archive name if this is a binary (`snarl-linux-x86_64`,
  `snarl-windows-x86_64`, or `snarl-macos-aarch64`)
- What you did, what you expected, and what happened
- A small file that shows the problem, if you have one that is safe to share

Keep the report on the GitHub advisory. This policy does not promise a
response time.

## Supported versions

Only **0.2.0-beta** is in play. There is no earlier public tag.

## Install notes (unsigned beta)

Archives from a tagged release are **unsigned**. Check `SHA256SUMS` before you
run the binary.

| Platform | Archive | Notes |
|----------|---------|--------|
| Linux | `snarl-linux-x86_64.tar.gz` | `chmod +x snarl`, then `./snarl`. File dialogs need an XDG desktop portal or `zenity`. |
| Windows | `snarl-windows-x86_64.zip` | If SmartScreen appears: **More info**, then **Run anyway**. |
| macOS | `snarl-macos-aarch64.tar.gz` | **Apple Silicon only.** Right-click `snarl`, choose **Open**. Intel Macs are UNVERIFIED; build from source for `x86_64-apple-darwin`. |

Details: [docs/install.md](docs/install.md).

## Rolling back the first beta

This is the first public release. If `v0.2.0-beta` needs to be withdrawn,
delete the GitHub release **and** the tag. Nothing is published to crates.io
(`publish = false`).

On GitHub: open the `v0.2.0-beta` release, delete it, then delete the
`v0.2.0-beta` tag (or `git push origin :refs/tags/v0.2.0-beta` after deleting
the release). Locally: `git tag -d v0.2.0-beta`.

That removes the pre-release and the tag. It does not rewrite `main`. A later
tag can reuse the same version string only if that tag no longer exists.

## Scope

Snarl is files only. It does not transmit on a bus and does not phone home.
Untrusted inputs (logs, CSV, BLF, sigrok `.sr`, graphs) are parsed with size
caps; parsers must return errors rather than panic.
