# File formats

Every input is untrusted. Data files are capped at 2 GiB, graph files at 16 MiB,
before bytes are allocated. Parsers return errors; they must not panic.

## Graphs

Versioned RON, versions 1 to 5. Relative paths resolve against the graph
folder. `..` is left unresolved.

## CAN logs

- **candump** `-l` / `-L`: `(seconds) channel ID#payload`. Eight hex digits
  means a 29-bit ID.
- **Vector ASC**: `base hex` / `base dec`, classic and CAN FD lines.
- **Vector BLF**: `LOGG` file statistics plus `LOBJ` objects of type
  CAN_MESSAGE (and FD variants when present). Format interop only.

## DBC

Read with `can-dbc`. Multiplex and extended value types are handled in
`snarl-core`.

## Waveform CSV

Vendor exports disagree. The reader looks for the first row of numbers and
uses the header for names and units. Bundled stand-ins:

- Rigol-shaped `Time(s),CH1(V),CH2(V)`
- Siglent-shaped `Second,Volt,Volt`
- Keysight-shaped `x-axis,1,2`
- Saleae-shaped `Time [s],Channel 0,Channel 1`

These are synthetic CC0-1.0 files, not captures from those products. Native
`.wfm`, `.trc` and `.isf` are out of scope; use a converter such as RigolWFM
(BSD-3-Clause, external).

## sigrok `.sr`

ZIP of `metadata` plus analog or logic chunks. Limits: 256 entries, 64 MiB
uncompressed, compression ratio 100, no `..`, no absolute paths, no symlinks.
Format reference: https://sigrok.org/wiki/File_format:Sigrok
No libsigrok code is used.

## Export

Checked frames: CSV schema 1 (`# snarl-frames-csv 1`), candump, ASC, JSON.
Tables and signals: CSV from the node **Export CSV** button.
