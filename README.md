# Snarl

Modular drag-and-drop node graph editor for data transforms, encodings, hashes, and composable pipelines.

Built in Rust with [egui](https://github.com/emilk/egui) and [egui-snarl](https://github.com/zakarumych/egui-snarl).

## Status

Early scaffold. The public repo now contains a compilable core:

- Node model (`Text`, `Bytes`, `Hash` values + port types)
- Built-in converter nodes (Text Input, Upper/Lower, Base64, SHA-256, Preview)
- Topological evaluation with dirty caching
- Command-pattern undo/redo skeleton
- Live node graph UI with a node library sidebar

## Build & Run

```bash
cargo run
```

Requires Rust 1.80+ (edition 2021).

## Design Goals

- ComfyUI-style typed dataflow graph
- Incremental evaluation (only dirty nodes recompute)
- Persistent graphs (RON / Postcard planned)
- Undo/redo for every mutation
- Cross-platform (native + future WASM)
- Extensible nodes (WASI Component Model for sandboxed plugins later)

## License

MIT OR Apache-2.0
