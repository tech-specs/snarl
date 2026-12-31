# Five-minute quick start

Timed from a downloaded archive, not from compiling.

1. Install per [install.md](install.md) (SmartScreen, right-click Open, or
   `chmod +x` as needed). Target: under five minutes.
2. Start `snarl`. The welcome window lists examples.
3. Click **CAN demo**. You should see EngineSpeed and VehicleSpeed on a plot,
   plus bus load and two J1939 PGNs.
4. Click **Examples** and open **UART demo**. UART Decode with Auto baud should
   list bytes `48`, `69`, `0A` (`Hi` and a newline).
5. Optional, from a terminal next to the extracted folder:

```bash
./snarl inspect examples/can-demo/demo.log
./snarl run examples/text-demo/demo.ron --out /tmp/snarl-out
```

Nothing here talks on a CAN bus or a serial port. Every file is local.
