# ADR-0004: Workspace split and headless CLI

## Status

Accepted for 0.2.0-beta.

## Context

Snarl started as a single binary crate. The public beta needs a library that
can evaluate graphs without opening a window, a CLI for scripts, and a GUI
that stays on the same document layer (ADR-0001).

## Decision

- `snarl-core` holds the graph, model, storage, readers, decoders and
  analysis. It still depends on `egui` and `egui-snarl` because
  `GraphDocument` is the in-memory graph (ADR-0001). It does not open a
  window and it does not talk on a bus.
- `snarl-gui` is the eframe shell: library panel, start screen, diagnostics
  and file dialogs.
- `snarl-cli` is the `snarl` binary. No arguments opens the GUI. Subcommands
  are headless.
- Save files are RON versions 1 through 5. Version 5 adds J1939 PGN and UART
  decode nodes. Older files still load.
- Relative file settings resolve against the graph file's folder. Paths that
  walk above that folder with `..` are left unresolved.

## Consequences

GUI and CLI must agree on example results. Golden tests load each bundled
graph and require every node to have a value. A true UI-free core (no egui
types in `snarl-core`) is a later split and is not this beta.
