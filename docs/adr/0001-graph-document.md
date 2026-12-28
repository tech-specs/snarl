# ADR-0001: Route all graph mutations through a single document layer

**Status:** Accepted
**Date:** 2026-12-28

## Context

Undo, incremental evaluation, connection checks and saving all need to know
when the graph changes. The app, the viewer and egui-snarl's default callbacks
each mutated `Snarl<NodeInstance>` directly, so undo missed most edits, results
went stale, and port types were never enforced.

## Decision

`GraphDocument` (`src/document.rs`) owns the graph, history and evaluator.

- The viewer only emits `Command`s. The document validates each one and turns
  it into reversible `Edit`s, which are applied, recorded and invalidated in
  one place.
- Nodes are identified by an application-owned `NodeKey`. `egui_snarl::NodeId`
  is a reusable slot index and never leaves the document and viewer.
- egui-snarl also changes the graph without asking the viewer: dragging moves
  nodes, and Ctrl/Cmd-dragging a pin drops its wires. `GraphDocument::show`
  compares the graph before and after drawing and records those changes too.
- Moving a wire by Ctrl/Cmd-drag is one undo step. If the new connection is
  rejected, the original wire is put back; dropping on empty canvas detaches it.
- Connections need compatible types and must not create a cycle. A new wire
  replaces the one already on an input.
- Only lossless conversions are implicit (text to UTF-8 bytes, hash to hex
  text). Bytes to text needs a UTF-8 Decode node, which fails on invalid input.
- Files use a versioned RON schema of application-owned types.

## Options considered

- **Patch each call site.** Smallest change, but every new edit can forget a
  step, which is what caused the problem.
- **Document wrapping `Snarl` (chosen).** One enforcement point, one graph.
- **Separate domain graph synchronized to the widget.** Best isolation, but two
  graphs to keep in step. Only pays off with a headless runner or second UI.

## Consequences

- Undo, evaluation, validation and storage are testable without a GUI.
- Each frame costs a comparison of wires and positions, linear in graph size.
- New mutations need a `Command`, and an `Edit` if they are a new kind of change.
- Collapsing a node is saved but is not an undo step.
- Evaluation runs on the UI thread. Revisit for slow nodes or large inputs.
- The closed `NodeKind` enum stays until plugins are real work.
