# Snarl

A typed node-graph editor for logs, oscilloscope captures and transforms.
Snarl is free software: MIT OR Apache-2.0.

**Files only.** Snarl never transmits on a bus and does not phone home.

## Status

Public beta **0.2.0-beta**. Builds are unsigned. Sample captures are synthetic.

- Typed ports, incremental evaluation, undo/redo, versioned RON graphs (1 to 5)
- Text nodes, CAN workbench (candump, Vector ASC, BLF, DBC, J1939 PGN)
- Waveforms (CSV, sigrok `.sr`), classic CAN reading with a damage report
- UART 8N1 with auto-baud
- GUI and CLI from one `snarl` binary

All graph changes go through one document layer: [ADR-0001](docs/adr/0001-graph-document.md).

## Install in five minutes

Archives from a tagged release include the binary, examples, licenses
(`THIRD-PARTY-LICENSES` among them) and `SHA256SUMS`.
This repository does not publish a tag by itself.

**Windows (unsigned):** extract the zip, check the SHA-256, run `snarl.exe`.
If SmartScreen appears, choose **More info**, then **Run anyway**.

**macOS (unsigned, Apple Silicon only):** extract the archive, right-click
`snarl`, choose **Open**, confirm. Gatekeeper otherwise blocks an unsigned app.
Intel Macs are UNVERIFIED; build from source.

**Linux:** `chmod +x snarl` (or `chmod +x Snarl-x86_64.AppImage` if you received
an AppImage), then `./snarl`. File dialogs need an XDG desktop portal or `zenity`.

Details: [docs/install.md](docs/install.md). Quick start: [docs/quickstart.md](docs/quickstart.md).

## Build from source

Rust 1.95+ (see `rust-toolchain.toml`).

```bash
cargo run --locked
```

No arguments open the GUI. CLI:

```bash
snarl --version
snarl inspect examples/can-demo/demo.log
snarl validate examples/can-demo/demo.ron
snarl run examples/can-demo/demo.ron --out /tmp/snarl-out --format csv
snarl decode examples/uart-demo/uart.csv --protocol uart
snarl licenses
```

Exit codes: 0 ok, 1 usage, 2 invalid input, 3 evaluation error, 4 size limit.

## Examples

Open **Examples** on the start screen, or load a `demo.ron` from `examples/`.
Paths inside those graphs are relative to the graph folder.

| Folder | What it shows |
|--------|----------------|
| text-demo | Encode, hash, preview |
| can-demo | CAN log, DBC, plot, bus load, J1939 PGN |
| waveform-demo | Scope CSV and classic CAN reading |
| blf-demo | Vector BLF |
| sigrok-demo | sigrok `.sr` analog |
| damaged-demo | Repair report (nothing is rewritten) |
| uart-demo | UART 8N1 auto-baud |
| vendor-csv | Rigol, Siglent, Keysight, Saleae shaped CSVs |

## Docs

- [User guide](docs/user-guide.md)
- [File formats](docs/formats.md)
- [CLI](docs/cli.md)
- [Troubleshooting](docs/troubleshooting.md)
- [Changelog](CHANGELOG.md)
- [Attribution](ATTRIBUTION.md)
- [Security](SECURITY.md)

## License

MIT OR Apache-2.0. See `LICENSE`, `LICENSE-MIT`, `LICENSE-APACHE`, `NOTICE`.
Crate license texts for the `snarl` binary are in `THIRD-PARTY-LICENSES`.
In-house sample data is CC0-1.0.

Report vulnerabilities with GitHub private reporting, not a public issue:
[SECURITY.md](SECURITY.md).

Decision D-370: the dual license stays; beta builds ship unsigned with the
install steps above.
