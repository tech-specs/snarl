# Snarl

Modular drag-and-drop node graph editor for data transforms, encodings, hashes, and composable pipelines.

**Snarl is free and open-source software.** It is released under the MIT OR Apache-2.0 license so anyone can use, modify, and share it.

## Status

Early, but usable:

- Node model with typed ports and checked connections
- Built-in nodes: Text Input, Uppercase/Lowercase, Base64 Encode/Decode, UTF-8 Decode, SHA-256, Preview
- Incremental evaluation with results and errors shown on each node
- Undo/redo for every graph change
- Save and load as versioned RON files
- CAN bus nodes for analyzing recorded logs (below)

All graph changes go through one document layer; see [ADR-0001](docs/adr/0001-graph-document.md).

## CAN bus workbench

Analyze recorded CAN traffic by wiring nodes together:

| Node | What it does |
|------|--------------|
| CAN Log | Reads `candump -l` and Vector ASC logs, including CAN FD. Damaged lines are counted, not fatal. |
| DBC File | Reads message and signal definitions. |
| Filter Frames | Keeps chosen IDs, ID ranges or one channel. |
| Decode Signal | Turns frames into one signal's values in real units. If a message is on several channels, choose one with Filter Frames first. |
| Smooth Signal | Median, moving average or low-pass. |
| Plot | Shows up to four signals over time, with one chart per unit. |
| Bus Load | Average and peak load, and the share of each ID, counting real stuff bits. |
| Packing Planner | Finds small messages that could share a frame, and estimates the load saved. |

To try it, start Snarl from the repository folder, enter
`examples/can-demo/demo.ron` under File and click Load. The demo data is
synthetic.

Snarl only reads files. It cannot send anything on a CAN bus. Limits and design
are in [ADR-0002](docs/adr/0002-can-workbench.md).

On Linux, the file dialogs need an XDG desktop portal or `zenity`. Without
either, type the path into the node.

## Waveforms

Look at the voltages behind the frames, from an oscilloscope capture saved as
CSV:

| Node | What it does |
|------|--------------|
| Waveform File | Reads one or two voltages with their time column. Finds columns and units by itself; both can be corrected. Up to 10 million samples. |
| Waveform Slice | Turns one wire, the difference or the common mode into a signal for Plot, optionally for a limited time range. |
| Repair Frames | Reads frames from a waveform as a receiver on the bus would. Choose the interface and a common or custom bit rate. It does not repair yet: damaged frames are only reported. |
| Checked Frames | Passes on the frames that are intact, to the CAN nodes above. |
| Repair Report | Counts per ID how many frames were intact, cut off by an error flag, or wrong in stuffing, format or CRC, and when the first damage occurred. |

Classic CAN is the only interface so far. Captures need at least 10 samples per
bit, such as 5 MS/s for 500 kbit/s.

To try it, load `examples/waveform-demo/demo.ron`. It shows three CAN frames: a
clean one, one with ringing and one with slow edges and noise. Only the clean one
can be read without repair. The capture is synthetic. **Nothing here has been
tried with a real oscilloscope file or a real bus yet**, so check results before
relying on them.

CAN FD, repair, LIN and RS-485 come next; see
[ADR-0003](docs/adr/0003-waveform-repair.md).

## Build & Run

```bash
cargo run
```

Requires Rust 1.95+ (the minimum for egui 0.38).

## Design Goals

- ComfyUI-style typed dataflow graph
- Incremental evaluation (only dirty nodes recompute)
- Persistent graphs (RON; Postcard possible later)
- Undo/redo for every mutation
- Cross-platform (native + future WASM)
- Extensible nodes (WASI Component Model for sandboxed plugins later)

## Attribution & Thanks

Snarl stands on the work of others. We are grateful for the people and projects that made this possible:

- **[egui](https://github.com/emilk/egui)** and **[eframe](https://github.com/emilk/egui)** by **Emil Ernerfeldt** — the immediate-mode GUI foundation this application is built on. egui’s clarity, performance, and cross-platform nature are the reason a tool like Snarl can exist in pure Rust.
- **[egui-snarl](https://github.com/zakarumych/egui-snarl)** by **Zakarum (zakarumych)** — the node-graph library that gives Snarl its canvas, wires, and viewer model. The name of this project is a direct nod to the library that powers it.
- **[ComfyUI](https://github.com/comfyanonymous/ComfyUI)** — the node-based workflow that inspired the interaction model and the idea that complex pipelines should be composable, visual, and shareable.
- The broader Rust ecosystem: **can-dbc**, **egui_plot**, **rfd**, **serde**, **ron**, **sha2**, **base64**, **hex**, and the many other crates that make reliable data transforms straightforward.

If you build on Snarl, please keep the same spirit of attribution. See [`ATTRIBUTION.md`](ATTRIBUTION.md) for the full notice.

## License

Snarl is dual-licensed under the **MIT License** and the **Apache License 2.0**. You may choose either license. See `LICENSE-MIT` and `LICENSE-APACHE` for the full texts.

This project is open to contributions. Issues and pull requests are welcome.
