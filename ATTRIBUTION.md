# Attribution

Snarl is an open-source project released for everyone to use, study, modify, and share.

## Direct Dependencies

| Project | Author / Maintainer | License | Role |
|---------|---------------------|---------|------|
| [egui](https://github.com/emilk/egui) | Emil Ernerfeldt | MIT OR Apache-2.0 | Immediate-mode GUI |
| [eframe](https://github.com/emilk/egui) | Emil Ernerfeldt | MIT OR Apache-2.0 | Native application framework |
| [egui-snarl](https://github.com/zakarumych/egui-snarl) | Zakarum (zakarumych) | MIT OR Apache-2.0 | Node-graph canvas and viewer |
| [egui_plot](https://github.com/emilk/egui_plot) | Emil Ernerfeldt and contributors | MIT OR Apache-2.0 | Signal plots |
| [can-dbc](https://github.com/oxibus/can-dbc) | Marcel Buesing, Yuri Astrakhan and contributors | MIT OR Apache-2.0 | DBC file parsing |
| [rfd](https://github.com/PolyMeilex/rfd) | Bartłomiej Maryńczak (PolyMeilex) and contributors | MIT | Native file dialogs |
| [serde](https://github.com/serde-rs/serde) | David Tolnay, Erick Tryzelaar and contributors | MIT OR Apache-2.0 | Serialization |
| [ron](https://github.com/ron-rs/ron) | Dzmitry Malyshau, Thomas Schaller and contributors | MIT OR Apache-2.0 | Save file format |
| [sha2](https://github.com/RustCrypto/hashes) | RustCrypto developers | MIT OR Apache-2.0 | SHA-256 hashing |
| [base64](https://github.com/marshallpierce/rust-base64) | Alice Maz, Marshall Pierce, et al. | MIT OR Apache-2.0 | Base64 encode/decode |
| [hex](https://github.com/KokaKiwi/rust-hex) | KokaKiwi | MIT OR Apache-2.0 | Hex encoding |

## Inspiration

- **[ComfyUI](https://github.com/comfyanonymous/ComfyUI)** — the node-based dataflow interface that shaped how Snarl thinks about composable pipelines. ComfyUI itself is not a dependency; it is an influence. We thank its authors and community for showing what a powerful, shareable node graph can look like.

## Knowledge We Learned From

Snarl's CAN and waveform work was guided by documentation that others took the time to write and publish. No text or code from these sources is included here. Thank you to:

- **Robert Bosch GmbH**, who created CAN and CAN FD, and **[CAN in Automation](https://www.can-cia.org)**, for clear public explanations of both.
- The technical writers at **Texas Instruments**, **NI**, **Microchip**, **Vector**, **Keysight** and **Saleae**, for application notes and file format references.
- **[RigolWFM](https://github.com/scottprahl/RigolWFM)** by **Scott Prahl**, for documenting Rigol waveform files in the open.
- The editors of Wikipedia's [CAN bus](https://en.wikipedia.org/wiki/CAN_bus) article.

## The Wider Rust Community

`Cargo.lock` lists several hundred crates beyond the direct dependencies above. Every one has someone behind it who wrote it, fixed it and answered questions about it. Thank you to all of them, to the **Rust Project**, and to the volunteers who run crates.io and docs.rs.

## How to Attribute Snarl

If you redistribute Snarl or a derivative work, please:

1. Preserve this `ATTRIBUTION.md` file (or an equivalent notice).
2. Include the copyright notices and license texts of Snarl and its dependencies.
3. Give credit to the projects listed above when you publicly describe what your software is built on.

## Open Source Commitment

Snarl is intended to remain free software. Contributions that improve the tool while respecting the licenses of the works it builds on are welcome.

## Did We Miss You?

If your work is in here and is not credited, or your name or license is wrong, please open an issue or a pull request. We want to get this right.
