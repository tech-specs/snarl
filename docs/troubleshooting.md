# Troubleshooting

## SmartScreen, Gatekeeper, or "permission denied"

Beta builds are unsigned (D-370). Windows: More info > Run anyway. macOS
(Apple Silicon only): right-click Open. Linux: `chmod +x snarl`. Intel Macs
are UNVERIFIED. Security reports: [SECURITY.md](../SECURITY.md).

## File dialogs do nothing on Linux

Install `xdg-desktop-portal` for your session, or `zenity`. Or type the path
into the node, or drop the file on the graph.

## "is over the N byte limit"

Data files stop at 2 GiB, graphs at 16 MiB. Split the capture. This is not a
hint to raise the cap in a public build without a size discussion.

## BLF or `.sr` refused

BLF must start with `LOGG`. `.sr` must be a ZIP, with no `..` paths, no
symlinks, and a `metadata` file that names a samplerate.

## UART finds no bytes

Idle should be high. Try **Invert idle**. Auto-baud needs at least two start
bits; otherwise set 115200 (or another common rate) by hand.

## Repair Frames shows damage on a clean-looking CSV

The reader samples classic CAN only. Ringing and slow edges in the waveform
demo are intentional. Nothing is rewritten. Real scope files are UNVERIFIED.

## `cargo deny` fails on a new crate

Only permissive licenses on the allowlist in `deny.toml` may be added. GPL
decoders stay out of the tree.

## Network crates

`reqwest`, `hyper` and `ureq` are banned. Snarl stays offline.
