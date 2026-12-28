# ADR-0002: CAN workbench as built-in nodes over recorded files

**Status:** Accepted
**Date:** 2026-12-28

## Context

The request was to clean up noise on a CAN bus and make room for more devices,
borrowing from ADSL line processing and coax compression. Those techniques do
not carry over. They change the signal on the wire, and every CAN device has to
sample the same standard bits at the same moment to arbitrate and acknowledge.
Noise that corrupts a frame is already caught by the CRC and the frame is sent
again.

What does help can be done with recordings:

- **Noise** that reaches decoded values comes from sensors. It can be smoothed
  after decoding.
- **Room on the bus** comes from sending fewer, fuller frames. A classic frame
  with an 11-bit ID costs 47 bits besides its data, so eight 1-byte messages
  take 440 bits and one 8-byte message 111, before stuffing.

## Decision

Add a group of CAN nodes: log, DBC file, frame filter, decode, smooth, plot, bus
load and packing planner.

- **Files only.** Snarl reads `candump` and Vector ASC logs. It contains no code
  that can send on a bus. If live capture is added, it will be listen-only.
- **Built in, behind `NodeKind`.** The analysis code is in `src/can/`,
  `src/signal.rs` and `src/table.rs` and does not depend on the UI, so it can
  move into a plugin once there is a plugin system.
- **One settings command.** `Configure` replaces `SetText` and carries the whole
  `NodeKind`. Undo works for every setting without a command for each.
- **Shared values.** Logs, databases and series are in an `Arc`. Passing them
  between nodes does not copy them.
- **Reading files is part of evaluation.** File nodes read when their path is
  set and when Reload is clicked. Reloading changes no graph, so it is not an
  undo step. Dialogs and writing stay in the application, outside drawing.
- **Evaluation stays on the UI thread.** A log with one million frames takes
  0.3 s to load, and each analysis of it 0.12 s or less (release build).
- **Save format 2.** It adds the new nodes. Version 1 files still open.

The [`can-dbc`](https://crates.io/crates/can-dbc) crate parses DBC files,
[`egui_plot`](https://crates.io/crates/egui_plot) draws plots and
[`rfd`](https://crates.io/crates/rfd) opens file dialogs. Log parsing, signal
decoding and frame lengths are our own code.

## How it was checked

- Decoding: 31,904 values from random payloads for the DBC files in the
  `cantools` test suite match `cantools` 46.0.0. They cover both byte orders,
  signed, float and multiplexed signals, and long names.
- Logs: 3,000 random frames written by `python-can` as ASC and as `candump` read
  back identically.
- Frame lengths: 20,000 random classic, remote and CAN FD frames match a separate
  bit-by-bit model, including stuff bits.

These comparisons were run once and are not part of CI.

## Options considered

- **Sandboxed plugins first.** Would be the right home for this in the long run,
  but the node interface was too narrow to design a plugin API around. These
  nodes show what it needs: settings, optional inputs and large shared values.
- **A separate application.** Would duplicate the document, undo and storage.
- **Built-in group (chosen).**

## Consequences

- Bus load uses the bit rate the user enters. Logs do not contain it.
- Error frames are counted but not included in the load, because a log does not
  say how much of a frame was cut off.
- The planner is an estimate. It only merges periodic messages of one sender at
  similar rates, and ignores stuff bits. Carrying a plan out means changing the
  sender's firmware, the DBC file and every receiver.
- IDs match exactly. J1939 messages whose source address differs from the DBC
  file are not found.
- Files are saved with the path that was chosen, so a graph moved to another
  computer needs its files chosen again.
- Opening a graph reads the files it names. Only regular files up to 2 GiB are
  read.
