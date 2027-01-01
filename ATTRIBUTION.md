# Attribution

Snarl is an open-source project released for everyone to use, study, modify, and share.

This file thanks every borrowed idea, format and crate. Draft PR #5 expanded the names below; this beta keeps those credits and adds rows for new work.

## Direct Dependencies

| Project | Author / Maintainer | License | Use | Thank you |
|---------|---------------------|---------|-----|-----------|
| [egui](https://github.com/emilk/egui) | Emil Ernerfeldt | MIT OR Apache-2.0 | dependency | Immediate-mode GUI |
| [eframe](https://github.com/emilk/egui) | Emil Ernerfeldt | MIT OR Apache-2.0 | dependency | Native application framework |
| [egui-snarl](https://github.com/zakarumych/egui-snarl) | Zakarum (zakarumych) | MIT OR Apache-2.0 | dependency | Node-graph canvas. The name Snarl is used with appreciation. |
| [egui_plot](https://github.com/emilk/egui_plot) | Emil Ernerfeldt and contributors | MIT OR Apache-2.0 | dependency | Signal plots |
| [can-dbc](https://github.com/oxibus/can-dbc) | Marcel Buesing, Yuri Astrakhan and contributors | MIT OR Apache-2.0 | dependency | DBC file parsing |
| [rfd](https://github.com/PolyMeilex/rfd) | Bartłomiej Maryńczak (PolyMeilex) and contributors | MIT | dependency | Native file dialogs |
| [serde](https://github.com/serde-rs/serde) | David Tolnay, Erick Tryzelaar and contributors | MIT OR Apache-2.0 | dependency | Serialization |
| [ron](https://github.com/ron-rs/ron) | Dzmitry Malyshau, Thomas Schaller and contributors | MIT OR Apache-2.0 | dependency | Save file format |
| [sha2](https://github.com/RustCrypto/hashes) | RustCrypto developers | MIT OR Apache-2.0 | dependency | SHA-256 hashing |
| [base64](https://github.com/marshallpierce/rust-base64) | Alice Maz, Marshall Pierce, et al. | MIT OR Apache-2.0 | dependency | Base64 encode/decode |
| [hex](https://github.com/KokaKiwi/rust-hex) | KokaKiwi | MIT OR Apache-2.0 | dependency | Hex encoding |
| [clap](https://github.com/clap-rs/clap) | Kevin K. and clap contributors | MIT OR Apache-2.0 | dependency | CLI |
| [zip](https://github.com/zip-rs/zip2) | zip-rs contributors | MIT | dependency | sigrok `.sr` ZIP container |
| [AccessKit](https://github.com/AccessKit/accesskit) | AccessKit contributors (via eframe) | Apache-2.0 OR MIT | dependency | Accessibility tree. UNVERIFIED crate license at each release. |
| [epaint_default_fonts](https://github.com/emilk/egui) | egui / Ubuntu / Hack authors | OFL-1.1, Ubuntu Font License 1.0 | bundled fonts | Default UI fonts. Texts ship in `docs/licenses/fonts/`. |

## Format interop (no code copied)

| Project | License of the project | Use | Thank you |
|---------|------------------------|-----|-----------|
| Vector BLF (LOGG/LOBJ) | proprietary format, published layout | format interop | Native reader in `readers/blf.rs`. The `blf_asc` crate (MIT OR Apache-2.0) was evaluated and not taken as a dependency. |
| [sigrok file format](https://sigrok.org/wiki/File_format:Sigrok) | GPL tools; the wiki describes the ZIP layout | format interop | `.sr` reader uses only the MIT `zip` crate. |
| candump (`can-utils`) | GPL-2.0 | format reference | Log line shape only. |
| Vector ASC | published ASCII log | format interop | Parser written in-house. |
| SAE J1939-21 PDU layout | SAE standard; public summaries | design reference | PGN split from 29-bit IDs. No SAE text is copied. |
| UART 8N1 | common async serial framing | design reference | Auto-baud from start-bit spacing. |

## Test oracles and converters (not shipped)

| Project | License | Use |
|---------|---------|-----|
| [cantools](https://github.com/cantools/cantools) | MIT | DBC decode oracle when installed |
| [python-can](https://github.com/hardbyte/python-can) | LGPL-3.0 | log format oracle, separate process only |
| [sigrok-cli](https://sigrok.org) / libsigrokdecode | GPL-3.0 | decoder oracle, never linked |
| [canmatrix](https://github.com/ebroecker/canmatrix) | BSD-2-Clause | optional converter |
| [RigolWFM](https://github.com/scottprahl/RigolWFM) by Scott Prahl | BSD-3-Clause | documented external converter; not vendored |

## Design references

| Project | License | Thank you |
|---------|---------|-----------|
| [ngscopeclient / libscopehal](https://github.com/ngscopeclient/scopehal) | BSD-3-Clause | Scope workflow ideas |
| [SavvyCAN](https://github.com/collin80/SavvyCAN) | MIT | CAN log workbench ideas |
| [ComfyUI](https://github.com/comfyanonymous/ComfyUI) | GPL-3.0 | Node-graph UX inspiration; not a dependency |

## Knowledge we learned from

Snarl's CAN and waveform work was guided by documentation that others took the time to write and publish. No text or code from these sources is included here. Thank you to:

- **Robert Bosch GmbH**, who created CAN and CAN FD, and **[CAN in Automation](https://www.can-cia.org)**, for clear public explanations of both.
- The technical writers at **Texas Instruments**, **NI**, **Microchip**, **Vector**, **Keysight** and **Saleae**, for application notes and file format references.
- The editors of Wikipedia's [CAN bus](https://en.wikipedia.org/wiki/CAN_bus) article.

## Sample data

Bundled examples and vendor-shaped CSV fixtures are synthetic, in-house, and CC0-1.0. They are not recordings from Rigol, Siglent, Keysight, Saleae or a live bus.

## Build tooling

| Project | License | Use |
|---------|---------|-----|
| [cargo-deny](https://github.com/EmbarkStudios/cargo-deny) | Apache-2.0 OR MIT | License allowlist |
| [cargo-fuzz](https://github.com/rust-fuzz/cargo-fuzz) | Apache-2.0 OR MIT | Fuzz targets (Linux) |

## The wider Rust community

`Cargo.lock` lists several hundred crates beyond the direct dependencies above. Every one has someone behind it who wrote it, fixed it and answered questions about it. Thank you to all of them, to the **Rust Project**, and to the volunteers who run crates.io and docs.rs.

## How to attribute Snarl

If you redistribute Snarl or a derivative work, please:

1. Preserve this `ATTRIBUTION.md` file (or an equivalent notice).
2. Include the copyright notices and license texts of Snarl and its dependencies.
3. Give credit to the projects listed above when you publicly describe what your software is built on.
4. Ship `NOTICE`, `THIRD-PARTY-LICENSES`, and the font license texts with binary releases.

`THIRD-PARTY-LICENSES` is generated from `Cargo.lock` by
`scripts/gen-third-party-licenses.sh` (cargo-about). Regenerate it when
dependencies change.

## Open source commitment

Snarl is intended to remain free software. Contributions that improve the tool while respecting the licenses of the works it builds on are welcome.

## Did we miss you?

If your work is in here and is not credited, or your name or license is wrong, please open an issue or a pull request. We want to get this right.
