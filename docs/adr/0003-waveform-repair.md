# ADR-0003: Waveform repair for CAN, LIN and RS-485

**Status:** Accepted. Steps 1 and 2 of the [build order](#build-order) are built.
**Date:** 2026-12-28, LIN and RS-485 added 2026-12-30

## Summary

Load a recorded oscilloscope capture of a bus, read its frames, and use
an equalizer to read the frames that a normal receiver would get wrong. The
equalizer is trained on frames from the same capture that already pass their
CRC. A repaired frame is only reported when it passes the CRC and three further
checks.

- **Recommended:** a small linear equalizer trained per sender, by ID (option B).
- **Interfaces:** chosen from a dropdown, with common bit rates in a list and a
  field for custom ones. CAN comes first, then LIN, then RS-485 with Modbus RTU.
  All use the same nodes, planned for several buses from the start.
- **Trust differs by bus.** Repairs on CAN and Modbus are backed by a CRC of 15
  bits or more. LIN has only an 8-bit checksum, so its repairs are shown as
  "possible", never as repaired.
- **First version reads** CSV captures and needs no new dependencies.
- **Files only:** no code that can send on a bus, as in
  [ADR-0002](0002-can-workbench.md).
- **Main limit on CAN:** when a node on the bus notices the damage during the
  frame, it normally overwrites the rest of the frame. That part was never sent
  and no processing can bring it back.

## What can be recovered

### CAN

What happens on the bus after the damage decides whether repair is possible:

| Situation | What the capture holds | Repair |
|---|---|---|
| Damage only at the probe or at one passive listener | The whole frame, acknowledged, no error flag | Possible |
| A receiver finds a CRC error | Everything up to the ACK delimiter, then an error flag in place of the end of frame. Receivers [wait until after the ACK delimiter](https://www.bosch-semiconductors.com/media/ip_modules/pdf_2/papers/icc_2015_mutter_1.pdf) | Possible |
| A node finds a stuffing or bit error | The start of the frame, then six or more dominant bits. The error frame [starts with the next bit](https://onlinedocs.microchip.com/oxy/GUID-4D282FC5-82FC-4934-8BAD-D4A5D8422E6C-en-US-7/GUID-358DD068-E7B7-41C9-8596-8C358E87DED9.html) | Not possible; reported as cut off |
| The same, but the node is error-passive after many errors | Its error flag is recessive and overwrites nothing. If it was a receiver, the sender carries on | Possible |

After an error flag the sender normally sends the frame again. A repaired frame
that was followed by an error flag is therefore usually a **duplicate** of a
later good one, and no receiver acted on it. Its value is in diagnosis: which
sender is affected, and what is wrong with its signal. It must not silently
enter decoded signals or bus load.

### LIN and RS-485

Neither bus has an error flag that overwrites a frame, so damaged frames mostly
stay in the capture at full length. There are exceptions on LIN: a node that
notices its own answer is disturbed may stop sending, and a damaged header may
get no answer at all. Such frames are reported as cut off. LIN also does not
resend a damaged frame by itself. A repair there can
bring back data that is otherwise lost, not only a duplicate. A Modbus master
usually asks again when an answer is damaged, so duplicates are likely.

## Decision

### Capture files

| Order | Format | Why |
|---|---|---|
| 1 | CSV with a time column and one or two voltage columns | The common export of scopes, and it needs no new crate |
| 2 | sigrok `.sr` | An open format, but a ZIP archive, so it needs a crate |
| Not planned | `.wfm`, `.trc`, `.isf`, vendor `.bin` | Many variants per vendor. [RigolWFM](https://pypi.org/project/RigolWFM/) (BSD-3-Clause) already converts many of them to CSV outside Snarl |

The CSV reader finds the first numeric row and uses the text above it only for
names and units. Three layouts have to work:

- **All channels in one file**, such as
  [Saleae Logic 2](https://www.saleae.com/support/logic-software/saving-and-exporting-data/binary-and-csv-export-formats-2025-update):
  `Trigger [s],Time [s],Ch0,Ch1`.
- **One channel per file**, such as
  [Keysight Infiniium](https://helpfiles.keysight.com/csg/d9300a/Help/Infiniium-UG/Content/Topics/Files/waveform_xy_files.htm).
  Two wires are then two files with the same time axis.
- **Sample number instead of time**, with start and step in the header, as some
  Rigol scopes write. This layout is from memory and needs a real file to check.

The reader suggests the columns and the user can change them. Units in the header,
such as mV or ms, are applied. A file is rejected
with a clear message if samples are missing, not finite or not evenly spaced, or
if two files do not line up.

**Sampling:** at least 10 samples per bit, 20 recommended, at the fastest rate on
the bus: 5 to 10 MS/s for 500 kbit/s, 20 to 40 MS/s for CAN FD at 2 Mbit/s, and
0.2 to 0.4 MS/s for LIN. A logic analyzer's digital channels are not enough,
because repair needs voltages.

### Interface and bit rate

Repair Frames has an **interface** dropdown. The choice sets the voltage levels,
the frame format and which bit rates are shown:

| Interface | Bit rates in the list | What it takes | When |
|---|---|---|---|
| Classic CAN (high-speed) | 125, 250, 500, 800, 1000 kbit/s | The base case | First version |
| CAN FD (ISO) | Arbitration as above; data 1, 2, 4, 5, 8 Mbit/s | Second bit rate, two more CRCs, stuff-bit count, fixed stuff bits, a second equalizer | First version |
| CAN FD (non-ISO) | As CAN FD | [No stuff-bit count](https://ti.com/document-viewer/lit/html/SPRUJB3/GUID-E6976B2F-035C-46F2-87D9-C04FB3AB7BF9) and different CRC start values | Next, small |
| Fault-tolerant CAN (ISO 11898-3) | 50, 100, 125 kbit/s | Classic frames, other voltages: [about 5 V apart when recessive](https://elearning.vector.com/mod/page/view.php?id=341) | Next, small |
| Single-wire CAN (SAE J2411) | [33.333, 83.333 kbit/s](https://www.ni.com/docs/en-US/bundle/ecan-labview-api-ref/page/single-wire-can.html) | Classic frames on one wire, 0 V and 4 V | Next, small |
| CAN XL | [Up to 20 Mbit/s](https://en.wikipedia.org/wiki/CAN_bus) | A new frame format, longer payloads than `Frame` can hold, captures of 200 MS/s | Later, own design |
| LIN | 2.4, 9.6, 19.2 kbit/s; [20 at most](https://kvaser.com/about-can/can-standards/linbus/) | One wire at battery voltage, byte framing, its own checksum | After CAN |
| RS-485, Modbus RTU | 9.6, 19.2, 38.4, 57.6, 115.2 kbit/s | Two wires driven both ways, byte framing, CRC-16, parity setting | After LIN |
| RS-485, plain bytes | As Modbus | Bytes grouped by pauses. Has no check, so repair is off | With Modbus |

- **Custom** is the last entry of each bit rate list and opens a number field.
  Rates are stored in bit/s, because 33.333 kbit/s does not fit the whole
  kbit/s that Bus Load uses.
- **Limits:** a rate must be above 0 and within what the interface allows, and a
  data rate must not be below the arbitration rate. The node reports an error
  when the capture has fewer than 10 samples per bit at the chosen rate, and a
  warning when the edges in the capture do not fit it.
- **CAN FD also reads classic frames**, because both can share a bus. With
  Classic CAN selected, FD frames are counted and the node suggests CAN FD.
- **Sample points** default to 80 % and can be changed. For CAN FD the
  arbitration one matters, because the [rate switches at the sample point of the
  BRS bit](https://www.can-cia.org/can-knowledge/can-fd-the-basic-idea).
- Only interfaces that work appear in the dropdown.

```rust
/// Bit rates in bit/s. Variant names are part of the save format.
pub enum Interface {
    ClassicCan { bit_rate: u32 },
    CanFd { arbitration: u32, data: u32 },
    Lin { bit_rate: u32, classic_checksum_ids: Vec<u8> },
    ModbusRtu { bit_rate: u32, parity: Parity },
    SerialBytes { bit_rate: u32, parity: Parity },
}
```

Each interface supplies its voltage levels and its frame reader. Clock recovery,
training, equalizer and report are shared. A new bus is one more variant, and
existing graphs keep working.

### LIN

A LIN frame is a [break of at least 13 dominant bits, the sync byte 0x55, a
protected ID](https://developerhelp.microchip.com/xwiki/bin/view/applications/lin/data-link-layer/),
up to 8 data bytes and a checksum.

- **Voltage:** the threshold is half of the idle level measured in the capture,
  because the levels follow the battery voltage.
- **Clock:** taken from the sync byte and corrected at the start of each byte.
- **Length:** a frame does not contain its data length. It is read from where the
  bytes stop, and compared with intact frames of the same ID.
- **Checksum:** "enhanced" covers the ID and is the default; "classic" covers only
  the data. One bus can use both, because older nodes only know classic. The user
  lists the IDs that use classic; 60 and 61 always do. Trying both would double
  the chance of a false match.
- **Sender:** the master sends the header and another node may send the answer. The
  header is read with an equalizer trained on all headers, the answer with one
  trained on the answers for that ID.

### RS-485 and Modbus RTU

RS-485 defines only the electrical side, so the dropdown names the protocol too.
A [Modbus RTU
frame](https://industrialmonitordirect.com/blogs/knowledgebase/modbus-serial-line-macllc-specification-and-osi-layer-reference)
is an address, a function code, data and a CRC-16, at most 256 bytes, with a
pause of 3.5 characters around it.

- **Voltage:** the difference of the two wires, with the threshold at 0 V. Makers
  label A and B in opposite ways, so the node has an "invert" setting.
- **Clock:** corrected at the start of each byte, because a frame can be over
  2,000 bits long.
- **Sender:** the address names the device, but requests and answers carry the
  same one. An equalizer trained per address would mix the master and the
  device, so requests and answers are told apart by their order. If that is
  unclear, only the equalizer for the whole capture is used.
- **Plain bytes** shows other protocols on RS-485. Parity and stop bits are
  checked, but nothing is repaired, because a wrong repair could not be noticed.

### Data types

```rust
/// Evenly sampled voltages. All values are finite.
pub struct Waveform {
    pub start_s: f64,
    pub step_s: f64,
    wires: Wires,
    pub columns: [Vec<String>; 2], // names in the files, to choose from
}

/// `Pair` channels have the same length. A channel is a name and `Arc<[f32]>`.
enum Wires {
    /// CANH and CANL, or the two RS-485 wires.
    Pair(Channel, Channel),
    /// One wire, such as LIN, or a difference measured by the probe.
    Single(Channel),
}
```

`Series` is not reused: it stores a time for every point, 16 bytes per value
instead of 4. Keeping CANH and CANL apart allows checks that the difference
hides, such as a broken wire or a shifted ground.

```rust
/// Everything read from one waveform, including what failed.
pub struct Reception {
    pub attempts: Vec<Attempt>, // ordered by time
    pub traffic: Traffic,       // the frames that passed
}

pub enum Traffic {
    Can(FrameLog),
    Bytes(MessageLog),
}

/// LIN frames, Modbus frames or groups of plain bytes.
pub struct MessageLog {
    pub protocol: Protocol,
    pub messages: Vec<Message>, // time, LIN ID or Modbus address, payload range
    data: Arc<[u8]>,
}

pub struct Attempt {
    pub start_s: f64,
    pub outcome: Outcome,
    /// Only CAN reports this on the bus.
    pub can: Option<CanStatus>, // acknowledged, error flag seen
}

pub enum Outcome {
    Intact { frame: usize },   // index into `traffic`
    Repaired { frame: usize },
    Possible { bytes: Vec<u8> }, // LIN only; not part of `traffic`
    Failed(Failure),           // cut off, stuffing, format, CRC, conflict, ...
}
```

`FrameLog` has a constructor for frames read from a waveform. They keep the time
of the capture, so decoded signals line up with Waveform Slice in a plot, and bus
load refers to the whole capture. Until step 5, `Reception` holds a `FrameLog`
directly instead of `Traffic`. LIN and Modbus get their own `MessageLog` instead
of being forced into CAN frames, whose IDs, lengths and bus load would be wrong
for them.

### Nodes

Each node has one output, so reading, choosing and reporting are separate nodes:

| Node | In | Out | Settings |
|---|---|---|---|
| Waveform File | none | Waveform | One or two files, columns, probe factor |
| Repair Frames | Waveform | Reception | Interface, bit rates, sample points, invert, repair on or off |
| Checked Frames | Reception | Frames | Intact only (default), or intact and repaired |
| Checked Messages | Reception | Messages | Intact only (default), or intact and repaired |
| Message Table | Messages | table on the node | none |
| Repair Report | Reception | table on the node | none |
| Waveform Slice | Waveform | Signal | Either wire, difference or common mode; time range |

- **Checked Frames** feeds the existing filter, decode, bus load and planner
  nodes. Repaired frames enter an analysis only when the user chooses that here.
- **Checked Messages** does the same for LIN and Modbus. Connected to a capture of
  the wrong kind, either node says which one to use.
- **Message Table** lists time, ID or address, and bytes. Turning bytes into named
  values needs LIN description files (LDF) or a register map, and is not part of
  this design.
- **Repair Report** lists per ID or address: frames seen, intact, repaired,
  possible, cut off, failed, and followed by an error flag. CSV export works as
  for other tables.
- **Waveform Slice** feeds the existing Plot node, which already keeps spikes
  visible when zoomed out.

This adds the port types `Waveform`, `Reception` and `Messages` and moves the save
format to version 3, and to version 4 with the nodes of step 2. Older files still
open. The shared code goes in `src/wave/`, and the frame readers in `src/can/receive.rs`, `src/lin.rs` and
`src/modbus.rs`, all without UI dependencies. The bit-stuffing and CRC-15 code in
`src/can/bus.rs` moves to a shared module that the CAN reader also uses.

### How a frame is read and repaired

These are the steps for CAN. LIN and Modbus differ in how a frame starts, in the
clock and in the voltage levels, as described above.

1. **Find frames.** A frame starts at the first dominant edge after at least 10
   recessive bits. That covers an idle bus and also frames that follow each other
   directly, where the third bit of the pause may already be the next start. A
   late end of the bit before can shorten the gap, so the reader asks for 9. What
   comes before the first gap in a capture counts only if it passes every check,
   because it may be the rest of a frame.
2. **Recover the bit clock** for each frame by fitting a line through its
   recessive-to-dominant edges, one line per bit rate for CAN FD. These are
   actively driven and
   [usually clean](https://ti.com/document-viewer/lit/html/SLLA581/GUID-A5EE38A4-C8FE-486C-8FE5-FCF5DDE895F0).
   The other edge is where ringing and slow decay occur.
3. **Read normally:** one sample at 80 % of the bit, 0.7 V threshold. A frame
   that passes every format check and its CRC is **intact**.
4. **Find training frames.** If normal reading fails, try a fixed list of 25
   thresholds and sample points. A setting counts only if at least three
   different frames pass with it. These frames are used for training and are
   never reported on the strength of this step.
5. **Train** one equalizer for the whole capture, and one for each ID with at
   least three training frames. An ID normally has one sender, and the signal
   shape depends on the sender's place on the bus. The ID bits and the ACK slot
   are left out, because several nodes can drive the bus there.
6. **Repair.** Read each remaining frame with the capture's equalizer, then with
   the one for its ID.

The equalizer computes each bit as a weighted sum of 10 averaged samples from
the bit itself, the one before and the one after, plus a constant: 31 weights,
found by regularized least squares. CAN FD gets a second equalizer for the data
phase, because the same ringing covers more of a shorter bit.

### How recovery is checked

The CRC alone is not proof. With the 15 bits of classic CAN, a random result
passes about once in 32,768 tries, so every extra attempt adds risk. Also, [stuff bits can lower its guaranteed
detection from five wrong bits to
one](https://can-cia.org/can-knowledge/cyclic-redundancy-check-crc-in-can-frames).
CAN FD is safer, with 17 or 21 bits. A repaired frame must pass all of these:

1. **Format:** stuffing, fixed bits, length code, CRC and ACK delimiters. After
   that comes either a normal end of frame or an error flag. A flag is how
   receivers report a CRC error, and how the sender reports that nobody
   acknowledged, so it must not rule a repair out once the CRC delimiter has
   passed. The frame is then marked as rejected on the bus. A flag before that
   point means the frame was cut off, and it is not repaired.
2. **CRC** over the decoded bits, and for CAN FD the stuff-bit count.
3. **Few attempts:** at most three results per frame (normal, capture, ID). If
   two pass and differ, the frame is reported as a conflict, not repaired.
4. **Waveform match:** rebuild the expected voltages from the decoded bits and
   compare them with the capture, up to the end of the CRC. One bit that does not
   fit rejects the frame.

For the other buses, points 3 and 4 stay the same and the rest changes:

| Bus | Format check | Data check | Result shown as |
|---|---|---|---|
| CAN | As above | CRC-15, 17 or 21 | Repaired |
| Modbus RTU | Start, stop and parity bits, pauses | CRC-16 | Repaired |
| LIN | Break, sync, ID parity, start and stop bits, usual length for the ID | 8-bit checksum | Possible |
| Plain bytes | Start, stop and parity bits | None | Not repaired |

"Possible" LIN frames appear only in Repair Report. They never reach Checked
Messages. If the equalizer makes fewer than half of the damaged frames of an ID
readable, none of them are shown, because false matches then become more likely.

Bits are never flipped to make the CRC fit. In a simulation, trying every one-
and two-bit change on 60 damaged frames already produced one wrong frame with a
valid CRC.

"Repaired" therefore means "very likely what was sent". The report says so, and
always keeps repaired and intact frames apart.

## Options considered

- **A. Better thresholds only.** Try several thresholds, sample points and
  averages. Simplest, and often enough. It fails when slow edges and noise come
  together, and choosing a result from many settings weakens the CRC check.
- **B. Trained linear equalizer (recommended).** Little code, no new crate, and
  cheap to run. It needs a few readable frames from the same capture.
- **C. Sequence detection.** Learn the waveform for every pattern of four bits
  and find the most likely sequence (Viterbi). It suits CAN better in theory,
  because the bus behaves differently when driven and when released. It is more
  code, needs more training data, and did worse on ringing.

A throwaway simulation compared them: 400 frames per case with random IDs and
data, 20 samples per bit, clock errors up to 0.4 %, and training only on frames
found by step 4. Share of frames read correctly:

| Simulated damage | Normal | A | B | C |
|---|---|---|---|---|
| None | 100 % | 100 % | 100 % | 100 % |
| Noise, 0.6 V RMS | 5 % | 100 % | 100 % | 100 % |
| Heavy noise, 1.2 V RMS | 0 % | 27 % | 62 % | 63 % |
| Slow recessive edge | 0 % | 100 % | 100 % | 100 % |
| Slow recessive edge and noise | 0 % | 47 % | 94 % | 100 % |
| Ringing | 0 % | 100 % | 100 % | 99 % |
| Ringing and noise | 0 % | 100 % | 100 % | 98 % |
| Very slow recessive edge | 0 % | 0 % | 0 % | 0 % |

Other results from the same simulation:

- **No wrong frame was accepted** in any of these cases, before the waveform
  match was applied.
- **Three senders with different damage in one capture:** training per ID
  matters. For the sender with slow edges and noise, one equalizer for the whole
  capture read 26 % of frames; adding one per ID raised that to 73 %.
- **Cut-off frames:** 200 frames ended by an error flag gave no repaired frame
  and no wrong one.
- **Frames rejected for a CRC error:** with an error flag in place of the end of
  frame, option B read 582 of 600, none wrong.
- **Four times faster bits,** as in a CAN FD data phase at 2 Mbit/s on the same
  damaged bus: ringing stayed repairable, at 96 to 99 % for B and 98 to 99 % for
  A. Slow edges did not: no frame was read by any option. This used classic
  frames at the higher rate, not real CAN FD frames.
- **LIN and Modbus,** with frames of 1 to 8 data bytes and damage relative to the
  bit length. Share of 600 frames read by B: noise of 0.6 V, 100 % on both; heavy
  noise of 1.2 V, 55 % and 57 %; slow edges and noise, 89 % and 75 %; reflections
  and noise on RS-485, 100 %. None were wrong.
- **LIN trust:** with 2 to 4 random wrong bits, the LIN checks accepted 550 of
  60,000 frames, about 1 in 110. The Modbus checks accepted 4 of 60,000. In a
  longer LIN run with heavy noise, 1 of 2,312 accepted frames was wrong, and 4 of
  440 with even more noise. The waveform match caught none of these five. The rule
  that half the frames must become readable would have hidden both runs.
- **Waveform match on CAN:** it caught 736 of 750 frames with two wrong bits. It is a
  useful extra check, not proof.
- **10 samples per bit** gave similar results, with option B at 87 % instead of
  94 % for slow edges and noise. The prototype did not work at 5, even on clean
  signals.

The signal model is ours, and simpler than a real bus. The numbers rank the
options; they do not predict success on a vehicle. The simulation code is not in
the repository.

If real captures show slow edges with noise to be the common case, option C can
replace the equalizer in step 6 without changing nodes or files.

## Size and speed

One second at 10 MS/s with two channels is about 290 MB of CSV and 80 MB in
memory. Reading and checking such a file, already in memory, takes 1.9 s. Applying 31
weights to every bit in it took 13 ms, so reading the file is the main cost.
Reading the 5,403 frames in 10 million samples took 68 ms.

Evaluation stays on the UI thread for now, with a limit of 10 million samples
per capture and a message that asks for a shorter export above it. If larger
captures are needed, evaluation should move to a background thread first. That
affects every node and deserves its own decision. At 40 MS/s, for CAN FD, the
limit is a quarter of a second. For LIN at 0.4 MS/s it is 25 seconds.

## Dependencies

None in the first version. Current releases, checked on crates.io:

| Crate | License | Use |
|---|---|---|
| `csv` 1.4 | Unlicense or MIT | Not needed: rows are plain numbers, and the vendor headers need our own code anyway |
| `nalgebra` 0.35 | Apache-2.0 | Not needed: the only matrix step solves one 31 × 31 system |
| `rustfft` 6.4 | MIT or Apache-2.0 | Not needed: nothing uses a spectrum |
| `zip` 9.10 | MIT | Only for sigrok files, in a later step |

libsigrok is GPL-licensed. Snarl must not copy or link its code, only read the
file format.

## Testing

- **Synthetic captures** come from a generator in the test code: frame to bits
  to voltages, with separate driven and released behavior, ringing, slow edges,
  noise, clock error, 8-bit steps and error flags. Seeds are fixed. The
  generator writes CSV, so tests cover the file reader too.
- **Independent frame bits.** The generator must not share the reader's stuffing
  and CRC code, or both could be wrong in the same way. It uses bit sequences
  exported once from another CAN implementation and stored as test data.
- **Every interface** in the dropdown gets its own captures, including CAN FD with
  and without rate switch, classic frames on an FD bus, both LIN checksums, Modbus
  requests and answers, swapped RS-485 wires, and a custom bit rate.
- **Required results in CI:** clean captures read 100 %; each damage type
  reaches a fixed minimum; frames cut off before their CRC are never repaired,
  and frames rejected for a CRC error are; frames that follow each other directly
  are all found;
  **no wrong frame is ever reported as intact or repaired**, including on pure
  noise. For LIN, the rate of wrong "possible" frames is measured and has a limit.
- **One-off checks, recorded in the pull request:** at least one million damaged
  frames to measure the rate of wrong repairs, damaged CSV files for panics, and
  speed at the size limit.
- **A real capture** is needed before the README calls this more than
  experimental, ideally with a log of the same traffic from a bus adapter to
  compare against. Each bus needs its own.

## What it cannot do

- Bring back the part of a CAN frame that an error flag overwrote.
- Confirm a LIN repair. The checksum is too short.
- Repair RS-485 protocols other than Modbus RTU.
- Name the values in LIN or Modbus data.
- Repair a capture without any readable frames, because there is nothing to
  train on. The very slow edge in the table is such a case.
- Separate two senders that transmit at the same time, or restore clipped
  voltages.
- Work from a `candump` or ASC log. Those no longer contain the waveform.
- Prove that a repaired frame is right. Do not use one as sole evidence, or as
  input to anything safety-related.
- Fix the bus. It can show that an ID has slow edges or ringing; the remedy is
  still termination, wiring or a different transceiver.
- Repair the CAN FD data phase as well as slower bits. Damage that is mild at
  500 kbit/s can be beyond repair at 2 Mbit/s or more.

## Build order

Each step is a separate pull request and useful by itself:

1. Waveform File and Waveform Slice: load a capture and look at it. **Built.**
2. Repair Frames with repair off, Checked Frames and Repair Report: decode a
   capture and see what is damaged and why. The interface dropdown and custom
   bit rates arrive here, with classic CAN. **Built.**
3. CAN FD in the dropdown, still without repair.
4. Repair for both, with all checks.
5. LIN, with "possible" repairs.
6. RS-485 with Modbus RTU and plain bytes.
7. The three small interfaces: non-ISO FD, fault-tolerant and single-wire CAN.

The interface is a choice in the saved settings from step 2, so steps 5 and 6
add readers and nodes without changing saved graphs. Their order can be swapped.

Step 2 or 3 on a real capture also shows how many damaged frames are cut off. If
nearly all are, step 4 is not worth building for CAN. The equalizer would then
arrive with step 5, where damaged frames are not cut off.

## Not tried on real equipment

No hardware is available for now, so building continues on synthetic data. To
check when a scope or a bus is at hand:

- CSV files from real scopes. The layouts in the tests are written from vendor
  documentation, or from memory for Rigol and PicoScope. Tektronix files, which
  put text and numbers in the same rows, may lose their first samples.
- Whether real time columns are precise enough. Times rounded to more than half a
  sample are refused.
- Probe factors and wires that are swapped or inverted.
- Loading a real capture of several million samples.
- Reading frames from any real bus: the 0.7 V threshold, the clock, and whether
  damage is named correctly. An edge so slow that the bus never gets back to
  recessive looks like an error flag, for example.
- Real CAN FD frames, which step 2 only recognizes and counts.

## Open questions

1. **From which scope will real captures come?** None is available yet. It decides
   which CSV layout to check first.
2. **Which protocol runs on the RS-485 bus?** This design assumes Modbus RTU. For
   another one, its frame format and check are needed; without a check, only
   plain bytes are possible.
3. **Is diagnosis enough of a reason to build step 4?** Repaired CAN frames are
   often duplicates of a retransmission. If the aim was to get lost data back,
   the gain is limited to frames that only the probe received badly.
4. **How long are the captures?** Above 10 million samples, background
   evaluation has to come first.
