#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
# SPDX-FileCopyrightText: 2026 tech-specs
"""Write synthetic example captures. CC0-1.0 sample data."""

from __future__ import annotations

import os
import struct
import zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
EX = ROOT / "examples"


def write(path: Path, text: str) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(text, encoding="utf-8")


def example_readme(folder: str, title: str, body: str) -> None:
    write(
        EX / folder / "README.md",
        f"# {title}\n\n{body}\n\n"
        "Sample data is synthetic and licensed CC0-1.0. It is not from a live bus.\n",
    )
    write(EX / folder / "LICENSE", "CC0-1.0\n")


def uart_csv() -> str:
    baud = 115200
    bit = 1.0 / baud
    idle = 3.3
    samples_per_bit = 32
    step = bit / samples_per_bit
    levels: list[float] = [idle] * 24  # idle preamble

    def push_bit(high: bool, n: int = samples_per_bit) -> None:
        v = idle if high else 0.0
        levels.extend([v] * n)

    for byte in b"Hi\n":
        push_bit(False)  # start
        for i in range(8):
            push_bit(bool(byte & (1 << i)))
        push_bit(True)  # stop
    levels.extend([idle] * 24)
    lines = ["Time [s],UART [V]"]
    for i, v in enumerate(levels):
        lines.append(f"{i * step:.10f},{v:.3f}")
    return "\n".join(lines) + "\n"


def vendor_csvs() -> None:
    n = 64
    step = 1e-6
    def volts(i: int) -> tuple[float, float]:
        ch1 = 0.0 if (i // 8) % 2 == 0 else 3.3
        ch2 = 3.3 - ch1
        return ch1, ch2

    rigol = ["# Rigol DS1054Z", "# Start: 0.000000 s", "Time(s),CH1(V),CH2(V)"]
    siglent = [
        "Record Length,64",
        "Sample Interval,1.000000e-06",
        "Source,C1 C2",
        "Second,Volt,Volt",
    ]
    keysight = ["# Keysight InfiniiVision", "# x-axis, 1, 2", "x-axis,1,2"]
    saleae = ["Time [s],Channel 0,Channel 1"]
    for i in range(n):
        t = i * step
        a, b = volts(i)
        rigol.append(f"{t:.9e},{a:.6e},{b:.6e}")
        siglent.append(f"{t:.9e},{a:.6e},{b:.6e}")
        keysight.append(f"{t:.9e},{a:.6e},{b:.6e}")
        saleae.append(f"{t:.9f},{1 if a > 1.5 else 0},{1 if b > 1.5 else 0}")
    dest = EX / "vendor-csv"
    write(dest / "rigol_ds1054z.csv", "\n".join(rigol) + "\n")
    write(dest / "siglent_sds.csv", "\n".join(siglent) + "\n")
    write(dest / "keysight_infiniiVision.csv", "\n".join(keysight) + "\n")
    write(dest / "saleae_logic.csv", "\n".join(saleae) + "\n")
    write(
        dest / "README.md",
        "# Vendor-shaped scope CSV fixtures\n\n"
        "Synthetic files that follow common export layouts from Rigol, Siglent, "
        "Keysight and Saleae. They are not captured from vendor hardware. "
        "No permissively licensed real captures were available, so these are "
        "in-house CC0-1.0 stand-ins for parser tests.\n",
    )
    write(dest / "LICENSE", "CC0-1.0\n")


def blf_bytes() -> bytes:
    # Matches crates/snarl-core/src/readers/blf.rs::synthetic_demo
    stats = 144
    out = bytearray(b"LOGG")
    out += struct.pack("<I", stats)
    out.extend(b"\0" * (stats - 8))
    header_size = 32
    object_size = 48
    obj = bytearray(b"LOBJ")
    obj += struct.pack("<HH", header_size, 1)
    obj += struct.pack("<I", object_size)
    obj += struct.pack("<I", 1)  # CAN_MESSAGE
    obj += struct.pack("<Q", 1_000_000)
    obj += struct.pack("<Q", 0)
    obj += struct.pack("<H", 1)
    obj += bytes([0, 2])
    obj += struct.pack("<I", 0x18FEF100)
    obj += bytes([0x11, 0x22, 0, 0, 0, 0, 0, 0])
    obj.extend(b"\0" * (object_size - len(obj)))
    out += obj
    return bytes(out)


def sr_bytes() -> bytes:
    samples = bytearray()
    for i in range(64):
        v = 0.0 if i % 8 < 4 else 3.3
        samples += struct.pack("<f", v)
    buf = Path("/tmp/snarl-demo.sr")
    # built via zipfile below
    import io

    bio = io.BytesIO()
    with zipfile.ZipFile(bio, "w", compression=zipfile.ZIP_STORED) as zf:
        zf.writestr(
            "metadata",
            "[device 1]\nsamplerate=1 MHz\nanalog1=CH1\nanalog2=CH2\n",
        )
        zf.writestr("analog-1-1-1", bytes(samples))
        zf.writestr("analog-1-2-1", bytes(samples))
    return bio.getvalue()


def ron_text(nodes: str, wires: str, version: int = 5) -> str:
    return f"(\n    version: {version},\n    nodes: [\n{nodes}\n    ],\n    wires: [\n{wires}\n    ],\n)\n"


def main() -> None:
    vendor_csvs()

    # UART
    write(EX / "uart-demo" / "uart.csv", uart_csv())
    write(
        EX / "uart-demo" / "demo.ron",
        ron_text(
            '        (key: (0), kind: WaveformFile(capture: (path: "uart.csv", second_path: "", time: None, first: None, second: Auto, probe_factor: 1.0)), pos: (0.0, 40.0), open: true),\n'
            "        (key: (1), kind: UartDecode(options: (baud: None, invert: false)), pos: (420.0, 40.0), open: true),",
            "        (from: (0), output: 0, to: (1), input: 0),",
        ),
    )
    example_readme(
        "uart-demo",
        "UART demo",
        "A 115200 bit/s 8N1 idle-high capture of the bytes `Hi` and a newline. "
        "Open it, enable Auto baud on UART Decode, and check the table for 48 69 0A.",
    )

    # text
    write(
        EX / "text-demo" / "demo.ron",
        ron_text(
            '        (key: (0), kind: TextInput(value: "Hello, Snarl!"), pos: (0.0, 120.0), open: true),\n'
            "        (key: (1), kind: Uppercase, pos: (340.0, 60.0), open: true),\n"
            "        (key: (2), kind: Sha256, pos: (560.0, 160.0), open: true),\n"
            "        (key: (3), kind: Preview, pos: (340.0, 280.0), open: true),",
            "        (from: (0), output: 0, to: (1), input: 0),\n"
            "        (from: (1), output: 0, to: (2), input: 0),\n"
            "        (from: (0), output: 0, to: (3), input: 0),",
            version=1,
        ),
    )
    example_readme(
        "text-demo",
        "Text demo",
        "Uppercase, SHA-256 and Preview on a short string. This is the same graph "
        "the app shows when you pick Blank graph.",
    )

    # can-demo paths
    write(
        EX / "can-demo" / "demo.ron",
        """(
    version: 5,
    nodes: [
        (key: (0), kind: CanLog(path: "demo.log"), pos: (0.0, 0.0), open: true),
        (key: (1), kind: DbcFile(path: "demo.dbc"), pos: (0.0, 200.0), open: true),
        (key: (2), kind: DecodeSignal(message: "EngineData", signal: "EngineSpeed"), pos: (420.0, 0.0), open: true),
        (key: (3), kind: SmoothSignal(smoothing: Median(window: 5)), pos: (860.0, 0.0), open: true),
        (key: (4), kind: DecodeSignal(message: "VehicleData", signal: "VehicleSpeed"), pos: (420.0, 260.0), open: true),
        (key: (5), kind: Plot, pos: (1300.0, 0.0), open: true),
        (key: (6), kind: BusLoad(rates: (nominal_kbps: 500, data_kbps: 2000), window_ms: 100), pos: (420.0, 500.0), open: true),
        (key: (7), kind: PackingPlanner(rates: (nominal_kbps: 500, data_kbps: 2000), fd: false, tolerance_percent: 20), pos: (1300.0, 500.0), open: true),
        (key: (8), kind: J1939Pgn, pos: (420.0, 720.0), open: true),
    ],
    wires: [
        (from: (0), output: 0, to: (2), input: 0),
        (from: (0), output: 0, to: (4), input: 0),
        (from: (0), output: 0, to: (6), input: 0),
        (from: (0), output: 0, to: (7), input: 0),
        (from: (0), output: 0, to: (8), input: 0),
        (from: (1), output: 0, to: (2), input: 1),
        (from: (1), output: 0, to: (4), input: 1),
        (from: (1), output: 0, to: (6), input: 1),
        (from: (1), output: 0, to: (7), input: 1),
        (from: (2), output: 0, to: (3), input: 0),
        (from: (2), output: 0, to: (5), input: 0),
        (from: (3), output: 0, to: (5), input: 1),
        (from: (4), output: 0, to: (5), input: 2),
    ],
)
""",
    )
    log_path = EX / "can-demo" / "demo.log"
    log_text = log_path.read_text(encoding="utf-8")
    if "18EAFF21" not in log_text:
        with log_path.open("a", encoding="utf-8") as f:
            f.write("(1700000001.000000) can0 18EAFF21#EE00\n")
            f.write("(1700000001.001000) can0 0CF00400#1122334455667788\n")
    example_readme(
        "can-demo",
        "CAN demo",
        "Synthetic candump log plus a DBC. Expected: EngineSpeed and VehicleSpeed "
        "on the plot, a bus-load table, packing suggestions, and two J1939 PGNs "
        "(EA00 and F004) in the J1939 PGN table.",
    )

    write(
        EX / "waveform-demo" / "demo.ron",
        """(
    version: 5,
    nodes: [
        (key: (0), kind: WaveformFile(capture: (path: "capture.csv", second_path: "", time: None, first: None, second: Auto, probe_factor: 1.0)), pos: (0.0, 60.0), open: true),
        (key: (1), kind: WaveformSlice(trace: Difference, range_ms: None), pos: (340.0, 0.0), open: true),
        (key: (2), kind: WaveformSlice(trace: CommonMode, range_ms: None), pos: (340.0, 220.0), open: true),
        (key: (3), kind: Plot, pos: (780.0, 0.0), open: true),
        (key: (4), kind: RepairFrames(reading: (interface: ClassicCan(bit_rate: 500000), sample_point: 80, invert: false)), pos: (340.0, 440.0), open: true),
        (key: (5), kind: RepairReport, pos: (780.0, 440.0), open: true),
        (key: (6), kind: CheckedFrames, pos: (780.0, 760.0), open: true),
        (key: (7), kind: BusLoad(rates: (nominal_kbps: 500, data_kbps: 2000), window_ms: 100), pos: (1140.0, 760.0), open: true),
    ],
    wires: [
        (from: (0), output: 0, to: (1), input: 0),
        (from: (0), output: 0, to: (2), input: 0),
        (from: (0), output: 0, to: (4), input: 0),
        (from: (1), output: 0, to: (3), input: 0),
        (from: (2), output: 0, to: (3), input: 1),
        (from: (4), output: 0, to: (5), input: 0),
        (from: (4), output: 0, to: (6), input: 0),
        (from: (6), output: 0, to: (7), input: 0),
    ],
)
""",
    )
    example_readme(
        "waveform-demo",
        "Waveform demo",
        "Synthetic differential CAN at 500 kbit/s: a clean frame, ringing, and "
        "slow edges. Repair Frames reports damage; it does not rewrite bits.",
    )

    (EX / "blf-demo").mkdir(exist_ok=True)
    (EX / "blf-demo" / "demo.blf").write_bytes(blf_bytes())
    write(
        EX / "blf-demo" / "demo.ron",
        ron_text(
            '        (key: (0), kind: CanLog(path: "demo.blf"), pos: (0.0, 40.0), open: true),\n'
            "        (key: (1), kind: J1939Pgn, pos: (420.0, 40.0), open: true),",
            "        (from: (0), output: 0, to: (1), input: 0),",
        ),
    )
    example_readme(
        "blf-demo",
        "BLF demo",
        "A one-frame Vector BLF (LOGG/LOBJ) with an extended ID. The J1939 PGN "
        "table should list FEF1 (engine fluid temperature / EEC-related).",
    )

    (EX / "sigrok-demo").mkdir(exist_ok=True)
    (EX / "sigrok-demo" / "demo.sr").write_bytes(sr_bytes())
    write(
        EX / "sigrok-demo" / "demo.ron",
        ron_text(
            '        (key: (0), kind: WaveformFile(capture: (path: "demo.sr", second_path: "", time: None, first: None, second: Auto, probe_factor: 1.0)), pos: (0.0, 40.0), open: true),\n'
            "        (key: (1), kind: WaveformSlice(trace: First, range_ms: None), pos: (420.0, 40.0), open: true),\n"
            "        (key: (2), kind: Plot, pos: (840.0, 40.0), open: true),",
            "        (from: (0), output: 0, to: (1), input: 0),\n"
            "        (from: (1), output: 0, to: (2), input: 0),",
        ),
    )
    example_readme(
        "sigrok-demo",
        "sigrok demo",
        "A tiny .sr ZIP with two analog channels. Format reference: "
        "https://sigrok.org/wiki/File_format:Sigrok . No libsigrok code is used.",
    )

    import shutil

    (EX / "damaged-demo").mkdir(exist_ok=True)
    shutil.copyfile(EX / "waveform-demo" / "capture.csv", EX / "damaged-demo" / "capture.csv")
    write(
        EX / "damaged-demo" / "demo.ron",
        ron_text(
            '        (key: (0), kind: WaveformFile(capture: (path: "capture.csv", second_path: "", time: None, first: None, second: Auto, probe_factor: 1.0)), pos: (0.0, 40.0), open: true),\n'
            "        (key: (1), kind: RepairFrames(reading: (interface: ClassicCan(bit_rate: 500000), sample_point: 80, invert: false)), pos: (420.0, 40.0), open: true),\n"
            "        (key: (2), kind: RepairReport, pos: (840.0, 40.0), open: true),\n"
            "        (key: (3), kind: CheckedFrames, pos: (840.0, 260.0), open: true),",
            "        (from: (0), output: 0, to: (1), input: 0),\n"
            "        (from: (1), output: 0, to: (2), input: 0),\n"
            "        (from: (1), output: 0, to: (3), input: 0),",
        ),
    )
    example_readme(
        "damaged-demo",
        "Damaged demo",
        "The same synthetic CAN voltages as the waveform demo, focused on the "
        "repair report. Intact frames stay on Checked Frames; damaged ones are "
        "counted, not rewritten.",
    )

    write(
        EX / "README.md",
        "# Examples\n\n"
        "Each folder is a complete graph plus its input files. Paths in the "
        "`.ron` files are relative to the folder, so they work from any working "
        "directory. All captures are synthetic and CC0-1.0.\n\n"
        "| Folder | Opens |\n"
        "| --- | --- |\n"
        "| text-demo | Text nodes |\n"
        "| can-demo | CAN log, DBC, J1939 PGN |\n"
        "| waveform-demo | Scope CSV and classic CAN reading |\n"
        "| blf-demo | Vector BLF |\n"
        "| sigrok-demo | sigrok .sr analog |\n"
        "| damaged-demo | Repair report |\n"
        "| uart-demo | UART 8N1 auto-baud |\n"
        "| vendor-csv | Rigol, Siglent, Keysight, Saleae shaped CSVs |\n",
    )


if __name__ == "__main__":
    os.chdir(ROOT)
    main()
    print("wrote examples")
