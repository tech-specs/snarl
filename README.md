# Snarl

Modular drag-and-drop node graph editor for data transforms, encodings, hashes, and composable pipelines.

**Snarl is free and open-source software.** It is released under the MIT OR Apache-2.0 license so anyone can use, modify, and share it.

## Status

Early, but usable:

- Node model with typed ports (`Text`, `Bytes`, `Hash`) and checked connections
- Built-in nodes: Text Input, Uppercase/Lowercase, Base64 Encode/Decode, UTF-8 Decode, SHA-256, Preview
- Incremental evaluation with results and errors shown on each node
- Undo/redo for every graph change
- Save and load as versioned RON files

All graph changes go through one document layer; see [ADR-0001](docs/adr/0001-graph-document.md).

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
- The broader Rust ecosystem: **serde**, **ron**, **sha2**, **base64**, **hex**, and the many other crates that make reliable data transforms straightforward.

If you build on Snarl, please keep the same spirit of attribution. See [`ATTRIBUTION.md`](ATTRIBUTION.md) for the full notice.

## License

Snarl is dual-licensed under the **MIT License** and the **Apache License 2.0**. You may choose either license. See `LICENSE-MIT` and `LICENSE-APACHE` for the full texts.

This project is open to contributions. Issues and pull requests are welcome.
