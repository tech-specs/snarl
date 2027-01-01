# User guide

Snarl is a graph of nodes. Each node has typed ports. Wires that would mix
types or create a cycle are refused. Undo is Ctrl/Cmd+Z.

## Start screen

On launch, pick an example or **Blank graph**. **Examples** in the sidebar
opens the list again. Drop a `.ron` graph, a log, a CSV or a `.sr` file onto
the canvas to open it.

## Text

Text Input, Uppercase, Lowercase, Base64, UTF-8 Decode, SHA-256, Preview.

## CAN

| Node | Role |
|------|------|
| CAN Log | candump `-l`/`-L`, Vector ASC, Vector BLF |
| DBC File | Message and signal definitions (`can-dbc`) |
| Filter Frames | IDs, ranges, one channel |
| Decode Signal | Physical units from a DBC |
| Smooth Signal | Median, moving average, low-pass |
| Plot | Up to four signals. Colors are chosen for dark backgrounds and common color-blind pairings. |
| Bus Load | Average and peak load, stuff bits counted |
| Packing Planner | Small messages that could share a frame |
| J1939 PGN | PDU1/PDU2 parameter groups from 29-bit IDs |

## Waveforms

| Node | Role |
|------|------|
| Waveform File | CSV (auto layout) or sigrok `.sr` |
| Waveform Slice | First wire, second, difference, common mode |
| Repair Frames | Classic CAN bit reading. Repair is off. |
| Checked Frames | Frames that passed every check |
| Repair Report | What failed, without presenting a rewrite as proof |
| UART Decode | 8N1, idle high, optional auto-baud |

Damaged frames are reported, not repaired. See [ADR-0003](adr/0003-waveform-repair.md).

## Keyboard

- Ctrl/Cmd+Z undo, Ctrl/Cmd+Y or Shift+Z redo
- Tab through the sidebar; buttons have labels, not color alone for errors
- Right-click a node to remove it

AccessKit is on through eframe 0.38. A full screen-reader walkthrough on all
three OSes is UNVERIFIED in this beta.

## About

**About and licenses** shows `NOTICE`. `snarl licenses` prints the same from
the CLI. Release archives also include `THIRD-PARTY-LICENSES`.
