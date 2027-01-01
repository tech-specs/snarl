# Changelog

## 0.2.0-beta

Public beta. Files only: Snarl never transmits on a bus.

### Added

- Workspace crates `snarl-core`, `snarl-gui` and `snarl-cli`.
- CLI: `snarl run`, `inspect`, `validate`, `decode`, `licenses`, `--version`.
  Exit codes 0 ok, 1 usage, 2 invalid input, 3 evaluation error, 4 limit exceeded.
- Classic CAN frame reading from waveforms (ADR-0003 step 2): Repair Frames
  with repair off, Checked Frames, Repair Report.
- J1939 PGN table from 29-bit CAN identifiers (PDU1 and PDU2).
- UART 8N1 decode with auto-baud on a waveform.
- Vector BLF import (LOGG/LOBJ), written as format interop.
- sigrok `.sr` import via the MIT `zip` crate, with ZIP bomb and path limits.
- Frame export: CSV (schema 1), candump, Vector ASC, JSON.
- Start screen, example graphs, drag-and-drop, diagnostics, About.
- Relative paths in saved graphs, resolved against the graph folder.
- Size caps on untrusted files (2 GiB data, 16 MiB graphs).
- Fuzz entry point and a malformed corpus test.
- CI on Ubuntu, Windows and macOS, MSRV 1.95, cargo-deny, tag-triggered
  release workflow (no tag is created by this change).
- Bundled examples: text, CAN, waveform, BLF, sigrok, damaged, UART, and
  vendor-shaped CSV fixtures (Rigol, Siglent, Keysight, Saleae).
- `THIRD-PARTY-LICENSES`: crate license texts for the `snarl` binary.
  Regenerate with `scripts/gen-third-party-licenses.sh`.
- `SECURITY.md`: GitHub private vulnerability reporting, macOS Apple Silicon
  install notes, and how to withdraw this first beta (delete the release
  and the tag).
- Graph format fixtures for RON versions 1 through 5, plus a CLI test that
  every bundled `examples/**/*.ron` opens.

### Changed

- Version is `0.2.0-beta`. Save format current version is 5.
- Unsigned beta builds. Install notes cover Windows SmartScreen, macOS
  right-click Open, and Linux `chmod +x`.
- sigrok `.sr` ZIP reader uses `zip` 9.10.1 (`deflate-flate2`) instead of
  2.6.1, with local/central header consistency checks on untrusted archives.
  Entry/size/ratio limits stay 256 entries, 64 MiB uncompressed, ratio 100,
  32 MiB per entry; tests pin those caps and the bundled sigrok demo.

### Known limits

- Sample captures are synthetic. Real oscilloscope files are UNVERIFIED.
- Waveform repair (ADR-0003 steps 4+) is not in this beta.
- Live capture, bus transmit, WASI plugins, web build, LDF and MDF4 are not
  in this beta.
- Background evaluation with cancel is not in this beta; evaluation stays
  incremental on the UI thread.
- Release archives are produced by the tag workflow only. This change does
  not create a tag or a GitHub release.
