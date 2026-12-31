// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: 2026 tech-specs
//
// UART 8N1 decoder with auto-baud. Idle-high, one start bit, one stop bit,
// no parity. Designed from the common async serial framing; no sigrok
// decoder code is used.

use serde::{Deserialize, Serialize};

use crate::table::Table;
use crate::wave::levels::Levels;
use crate::wave::Waveform;

/// Common rates tried when auto-baud is on, in bit/s.
pub const COMMON_BAUDS: [u32; 8] = [1_200, 2_400, 4_800, 9_600, 19_200, 38_400, 57_600, 115_200];
pub const MAX_BAUD: u32 = 3_000_000;

/// How to read UART from a waveform.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct UartOptions {
    /// `None` measures the bit time from start bits.
    pub baud: Option<u32>,
    pub invert: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct UartByte {
    pub time_s: f64,
    pub value: u8,
}

#[derive(Clone, Debug, PartialEq)]
pub struct UartDecode {
    pub baud: u32,
    pub auto: bool,
    pub bytes: Vec<UartByte>,
    pub framing_errors: usize,
    pub hint: Option<String>,
}

impl UartDecode {
    pub fn report(&self) -> Table {
        let mut summary = vec![format!(
            "UART 8N1, {} bit/s{}",
            self.baud,
            if self.auto { " (auto)" } else { "" }
        )];
        summary.push(format!(
            "{} bytes, {} framing errors",
            self.bytes.len(),
            self.framing_errors
        ));
        if let Some(hint) = &self.hint {
            summary.push(hint.clone());
        }
        let rows = self
            .bytes
            .iter()
            .map(|b| vec![format!("{:.6}", b.time_s * 1e3), format!("{:02X}", b.value)])
            .collect();
        Table {
            summary,
            columns: vec!["Time [ms]", "Byte"],
            rows,
        }
    }
}

/// Idle-high UART. `invert` treats a low idle as high.
pub fn decode(waveform: &Waveform, options: UartOptions) -> Result<UartDecode, String> {
    let samples_per_bit = |baud: u32| 1.0 / (f64::from(baud) * waveform.step_s);
    if let Some(baud) = options.baud {
        if !(1..=MAX_BAUD).contains(&baud) {
            return Err(format!("the baud rate must be between 1 and {MAX_BAUD}"));
        }
        if samples_per_bit(baud) < 4.0 {
            return Err(format!(
                "the capture has {:.1} samples per bit; at least 4 are needed",
                samples_per_bit(baud)
            ));
        }
    }

    // UART idle is high. Dominant/high in Levels is voltage above 0.7 of the
    // span, but here we threshold at the mid-rail of the difference.
    let (low, high) = voltage_range(waveform, options.invert);
    let mid = (low + high) / 2.0;
    if high - low < 0.2 {
        return Err("the capture has almost no voltage swing".to_owned());
    }
    let levels = Levels::new(waveform, mid, options.invert);
    let (_starts_high, edges) = levels.edges(2.0);
    if edges.iter().all(|e| e.high) {
        return Err("no start bits found; idle should be high".to_owned());
    }

    let (baud, auto) = match options.baud {
        Some(baud) => (baud, false),
        None => (auto_baud(waveform, &edges)?, true),
    };
    let bit = samples_per_bit(baud);
    // Walk falling edges that follow a high stretch. After a start, skip the
    // rest of that 10-bit frame so data 1-to-0 edges are not new starts.
    let mut bytes = Vec::new();
    let mut framing_errors = 0usize;
    let mut last_high = 0.0;
    let mut high = _starts_high;
    let mut skip_until = -1.0;
    for edge in &edges {
        if edge.at < skip_until {
            high = edge.high;
            if edge.high {
                last_high = edge.at;
            }
            continue;
        }
        if edge.high {
            last_high = edge.at;
            high = true;
            continue;
        }
        if !(high && edge.at - last_high >= 0.7 * bit) {
            high = false;
            continue;
        }
        let start = edge.at;
        high = false;
        let mut value = 0u8;
        let mut ok = true;
        for n in 0..8 {
            let at = start + (1.5 + n as f64) * bit;
            if at > levels.end {
                ok = false;
                break;
            }
            if levels.is_high(at) {
                value |= 1 << n;
            }
        }
        let stop_at = start + 9.5 * bit;
        if !ok || stop_at > levels.end {
            break;
        }
        if levels.is_high(stop_at) {
            let time_s = waveform.start_s + start * waveform.step_s;
            bytes.push(UartByte { time_s, value });
        } else {
            framing_errors += 1;
        }
        // Stop sampling is at 9.5 bits. Leave a little room so the next
        // start, 10 bits later, is not skipped when `start` is a late edge.
        skip_until = start + 9.6 * bit;
    }

    let hint = if bytes.is_empty() {
        Some("No byte had a valid stop bit. Try invert, or a different baud.".to_owned())
    } else {
        None
    };
    Ok(UartDecode {
        baud,
        auto,
        bytes,
        framing_errors,
        hint,
    })
}

fn voltage_range(waveform: &Waveform, invert: bool) -> (f32, f32) {
    let sign = if invert { -1.0 } else { 1.0 };
    let mut low = f32::INFINITY;
    let mut high = f32::NEG_INFINITY;
    for i in 0..waveform.samples() {
        let v = sign * waveform.difference(i);
        low = low.min(v);
        high = high.max(v);
    }
    (low, high)
}

/// Picks the common baud whose bit time best matches the shortest stable pulse.
fn auto_baud(waveform: &Waveform, edges: &[crate::wave::levels::Edge]) -> Result<u32, String> {
    let mut widths = Vec::new();
    for pair in edges.windows(2) {
        let gap = pair[1].at - pair[0].at;
        if gap > 3.0 {
            widths.push(gap);
        }
    }
    if widths.is_empty() {
        return Err("not enough edges to measure baud; set it by hand".to_owned());
    }
    widths.sort_by(|a, b| a.total_cmp(b));
    let bit_samples = widths[0];
    if bit_samples < 3.0 {
        return Err("pulses are too short to be UART bits".to_owned());
    }
    let measured = 1.0 / (bit_samples * waveform.step_s);
    let nearest = COMMON_BAUDS
        .into_iter()
        .min_by(|a, b| {
            let da = (f64::from(*a) - measured).abs();
            let db = (f64::from(*b) - measured).abs();
            da.total_cmp(&db)
        })
        .unwrap_or(9_600);
    let error = (f64::from(nearest) / measured - 1.0).abs();
    if error > 0.12 {
        return Ok(measured.round() as u32);
    }
    Ok(nearest)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wave::csv::Capture;
    use crate::wave::{Channel, Waveform};
    use std::path::PathBuf;

    fn frame_bits(byte: u8) -> String {
        let mut bits = String::from("0"); // start
        for i in 0..8 {
            bits.push(if byte >> i & 1 == 1 { '1' } else { '0' });
        }
        bits.push('1'); // stop
        bits
    }

    fn wave(bits: &str, samples_per_bit: usize, baud: u32) -> Waveform {
        let mut volts = Vec::new();
        for bit in bits.bytes() {
            let v = if bit == b'1' { 3.3f32 } else { 0.0 };
            volts.extend(std::iter::repeat_n(v, samples_per_bit));
        }
        Waveform::new(
            0.0,
            1.0 / (f64::from(baud) * samples_per_bit as f64),
            Channel::new("UART".into(), volts),
            None,
            Default::default(),
        )
        .unwrap()
    }

    #[test]
    fn auto_baud_reads_packed_bytes() {
        let mut bits = "1".repeat(20);
        for byte in [0x55u8, 0x00, 0xFF, b'S'] {
            bits += &frame_bits(byte);
        }
        bits += &"1".repeat(20);
        let wave = wave(&bits, 10, 115_200);
        let decoded = decode(&wave, UartOptions::default()).unwrap();
        assert_eq!(decoded.baud, 115_200);
        assert!(decoded.auto);
        let values: Vec<u8> = decoded.bytes.iter().map(|b| b.value).collect();
        assert_eq!(values, [0x55, 0x00, 0xFF, b'S']);
        assert_eq!(decoded.framing_errors, 0);
    }

    #[test]
    fn a_forced_baud_reads_a_byte() {
        let bits = format!("{}{}{}", "1".repeat(16), frame_bits(0xA5), "1".repeat(16));
        let wave = wave(&bits, 16, 9_600);
        let ok = decode(
            &wave,
            UartOptions {
                baud: Some(9_600),
                invert: false,
            },
        )
        .unwrap();
        assert_eq!(ok.bytes[0].value, 0xA5);
    }

    #[test]
    fn report_keeps_every_decoded_byte() {
        let bytes = (0..201)
            .map(|i| UartByte {
                time_s: f64::from(i) * 1e-3,
                value: i as u8,
            })
            .collect();
        let decoded = UartDecode {
            baud: 9_600,
            auto: false,
            bytes,
            framing_errors: 0,
            hint: None,
        };
        assert_eq!(decoded.report().rows.len(), 201);
    }

    #[test]
    fn bundled_uart_csv_reads_hi() {
        let path =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples/uart-demo/uart.csv");
        let bytes = std::fs::read(path).unwrap();
        let wave = Capture::default().parse(&bytes, None).unwrap();
        let decoded = decode(&wave, UartOptions::default()).unwrap();
        let values: Vec<u8> = decoded.bytes.iter().map(|b| b.value).collect();
        assert_eq!(
            values,
            [b'H', b'i', b'\n'],
            "{values:?} at {} bit/s",
            decoded.baud
        );
    }
}
