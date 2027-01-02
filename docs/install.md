# Install

Snarl 0.2.0-beta ships **unsigned**. That is intentional (D-370). Check
`SHA256SUMS` against the file you downloaded before you run it.

## Windows

1. Download `snarl-windows-x86_64.zip` and `SHA256SUMS`.
2. Verify: `CertUtil -hashfile snarl-windows-x86_64.zip SHA256`.
3. Extract the zip.
4. Run `snarl.exe`.
5. If **Windows protected your PC** appears, click **More info**, then
   **Run anyway**. The binary is unsigned in this beta.

## macOS (Apple Silicon only)

1. Download `snarl-macos-aarch64.tar.gz` (Apple Silicon) and `SHA256SUMS`.
2. `shasum -a 256 -c SHA256SUMS`.
3. Extract.
4. Right-click `snarl`, choose **Open**, then confirm. A double-click on an
   unsigned app is blocked by Gatekeeper.
5. If macOS still refuses, System Settings > Privacy & Security > Open Anyway.

A universal Darwin archive is not produced in this workflow (UNVERIFIED on
Intel Macs). Build from source with Rust 1.95 if you need `x86_64-apple-darwin`.

## Linux

1. Download `snarl-linux-x86_64.tar.gz` and `SHA256SUMS`.
2. `sha256sum -c SHA256SUMS`.
3. Extract.
4. `chmod +x snarl` and run `./snarl`.
5. If you received an AppImage instead: `chmod +x Snarl-x86_64.AppImage` and
   run it. This beta's GitHub workflow ships a tarball, not an AppImage.

File dialogs need an XDG desktop portal or `zenity`. Without either, type
paths into the node or drop a file onto the graph.

## From source

```bash
git clone https://github.com/tech-specs/snarl
cd snarl
cargo run --locked
```

Needs Rust 1.95, matching `rust-toolchain.toml`.

## Security reports and rollback

Vulnerabilities: GitHub private reporting, [SECURITY.md](../SECURITY.md).
Do not open a public issue.

This is the first public release. To withdraw `v0.2.0-beta`, delete the
GitHub release and then the `v0.2.0-beta` tag. That does not rewrite `main`.
