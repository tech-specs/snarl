# CLI

The `snarl` binary with no arguments opens the GUI.

| Command | Meaning |
|---------|---------|
| `snarl --version` | Print 0.2.0-beta |
| `snarl run GRAPH --out DIR --format csv` | Evaluate a graph. Formats: csv, candump, asc, json |
| `snarl inspect FILE` | Format probe, SHA-256, summary |
| `snarl decode FILE --protocol can\|uart [--bitrate N] [--report PATH]` | Headless decode |
| `snarl validate GRAPH` | Load and type-check the graph file |
| `snarl licenses` | Print NOTICE and ATTRIBUTION.md |
| (release archive) | `THIRD-PARTY-LICENSES` is the full crate license texts |

Exit codes: 0 ok, 1 usage, 2 invalid input, 3 evaluation error, 4 limit exceeded.

GUI and CLI share `snarl-core`. Example graphs must produce a value on every
node in both.
