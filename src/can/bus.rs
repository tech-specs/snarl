// Frame lengths on the wire and bus load.

use std::collections::{BTreeMap, VecDeque};

use serde::{Deserialize, Serialize};

use super::dbc::Database;
use super::log::{CanId, Frame, FrameKind, FrameLog};
use crate::table::Table;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct BitRates {
    pub nominal_kbps: u32,
    /// CAN FD data phase, for frames that switch the bit rate.
    pub data_kbps: u32,
}

impl Default for BitRates {
    fn default() -> Self {
        Self {
            nominal_kbps: 500,
            data_kbps: 2000,
        }
    }
}

impl BitRates {
    pub fn check(self) -> Result<Self, String> {
        if self.nominal_kbps == 0 || self.data_kbps == 0 {
            return Err("bit rates must be above 0".to_owned());
        }
        Ok(self)
    }

    /// Time that `bits` occupy the bus. Rates must have passed `check`.
    pub fn duration_ns(self, bits: Bits) -> i64 {
        let ns = |bits: u32, kbps: u32| i64::from(bits) * 1_000_000 / i64::from(kbps);
        ns(bits.nominal, self.nominal_kbps) + ns(bits.data, self.data_kbps)
    }
}

/// Bits sent at the nominal and at the data bit rate.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bits {
    pub nominal: u32,
    pub data: u32,
}

/// CRC delimiter, ACK slot and delimiter, end of frame, intermission.
const TRAILER_BITS: u32 = 1 + 1 + 1 + 7 + 3;

/// Counts bits including the stuff bit that follows five equal bits, and
/// computes the classic CAN checksum along the way.
struct Stuffer {
    count: u32,
    last: bool,
    run: u32,
    crc: u16,
}

impl Stuffer {
    fn new() -> Self {
        Self {
            count: 0,
            last: true, // the idle bus is recessive
            run: 0,
            crc: 0,
        }
    }

    fn push(&mut self, value: u32, width: u32) {
        for i in (0..width).rev() {
            let bit = value >> i & 1 != 0;
            self.stuff();
            self.count += 1;
            if self.run > 0 && bit == self.last {
                self.run += 1;
            } else {
                self.run = 1;
            }
            self.last = bit;
            let feedback = bit != (self.crc & 0x4000 != 0);
            self.crc = self.crc << 1 & 0x7FFF;
            if feedback {
                self.crc ^= 0x4599;
            }
        }
    }

    /// Adds a pending stuff bit. It also starts the next run.
    fn stuff(&mut self) {
        if self.run == 5 {
            self.count += 1;
            self.last = !self.last;
            self.run = 1;
        }
    }
}

/// Exact length of a frame on the wire, including the pause after it.
/// Error frames are not covered: how much of a frame they cut off is unknown.
fn frame_bits(frame: &Frame, payload: &[u8]) -> Bits {
    let mut bits = Stuffer::new();
    let remote = u32::from(frame.kind == FrameKind::Remote);
    let id = frame.id.value();
    bits.push(0, 1); // start of frame
    if frame.id.is_extended() {
        bits.push(id >> 18, 11);
        bits.push(0b11, 2); // SRR, IDE
        bits.push(id & 0x3_FFFF, 18);
        bits.push(remote, 1);
    } else {
        bits.push(id, 11);
        bits.push(remote << 1, 2); // RTR, IDE
    }

    if !frame.fd {
        // Reserved bits: r0, and r1 for extended IDs.
        bits.push(0, if frame.id.is_extended() { 2 } else { 1 });
        bits.push(u32::from(frame.dlc), 4);
        for byte in payload {
            bits.push(u32::from(*byte), 8);
        }
        bits.push(u32::from(bits.crc), 15);
        bits.stuff();
        return Bits {
            nominal: bits.count + TRAILER_BITS,
            data: 0,
        };
    }

    bits.push(0b10, 2); // FDF, reserved
    bits.push(u32::from(frame.brs), 1);
    let nominal = bits.count;
    bits.push(u32::from(frame.esi), 1);
    bits.push(u32::from(frame.dlc), 4);
    for byte in payload {
        bits.push(u32::from(*byte), 8);
    }
    // Here stuff bits are at fixed places, so the values do not matter. If the
    // data ends in five equal bits, the first fixed one takes the place of the
    // usual stuff bit (ISO 11898-1), so there is no `stuff()` as above.
    let rest = bits.count - nominal + fd_checksum_bits(payload.len());
    if frame.brs {
        Bits {
            nominal: nominal + TRAILER_BITS,
            data: rest,
        }
    } else {
        Bits {
            nominal: nominal + rest + TRAILER_BITS,
            data: 0,
        }
    }
}

/// Stuff count, CRC and one fixed stuff bit before every four of those bits.
fn fd_checksum_bits(len: usize) -> u32 {
    let bits: u32 = 4 + if len <= 16 { 17 } else { 21 };
    bits + bits.div_ceil(4)
}

/// Smallest payload that a frame can carry `len` bytes in.
pub fn padded_len(len: usize) -> usize {
    [12, 16, 20, 24, 32, 48, 64]
        .into_iter()
        .find(|size| len <= *size)
        .filter(|_| len > 8)
        .unwrap_or(len)
}

/// Frame length without stuff bits, for estimates of frames that do not exist.
pub fn unstuffed_bits(extended: bool, fd: bool, len: usize) -> Bits {
    let id = if extended {
        1 + 11 + 2 + 18 + 1
    } else {
        1 + 11 + 2
    };
    let payload = 8 * len as u32;
    if fd {
        Bits {
            nominal: id + 3 + TRAILER_BITS,
            data: 1 + 4 + payload + fd_checksum_bits(len),
        }
    } else {
        let reserved = if extended { 2 } else { 1 };
        Bits {
            nominal: id + reserved + 4 + payload + 15 + TRAILER_BITS,
            data: 0,
        }
    }
}

#[derive(Default)]
struct Usage {
    frames: usize,
    ns: i64,
}

/// Sum over the most recent `window_ns`, and its maximum so far.
#[derive(Default)]
struct Peak {
    recent: VecDeque<(i64, i64)>,
    sum: i64,
    max: i64,
}

impl Peak {
    fn add(&mut self, time: i64, ns: i64, window_ns: i64) {
        self.recent.push_back((time, ns));
        self.sum += ns;
        while let Some((oldest, ns)) = self.recent.front().copied() {
            if time - oldest < window_ns {
                break;
            }
            self.sum -= ns;
            self.recent.pop_front();
        }
        self.max = self.max.max(self.sum);
    }
}

pub fn percent(part_ns: i64, whole_ns: i64) -> f64 {
    100.0 * part_ns as f64 / whole_ns as f64
}

/// Average and peak load per channel, and the share of each ID.
pub fn load(
    log: &FrameLog,
    names: Option<&Database>,
    rates: BitRates,
    window_ms: u32,
) -> Result<Table, String> {
    let rates = rates.check()?;
    if window_ms == 0 {
        return Err("the peak window must be above 0 ms".to_owned());
    }
    if log.span_ns <= 0 {
        return Err("the log is too short to measure load".to_owned());
    }
    // A window longer than the log would understate the peak.
    let window_ns = (i64::from(window_ms) * 1_000_000).min(log.span_ns);

    let mut usage: BTreeMap<(u16, CanId), Usage> = BTreeMap::new();
    let mut peaks: BTreeMap<u16, Peak> = BTreeMap::new();
    let mut errors = 0;
    for frame in &log.frames {
        if frame.kind == FrameKind::Error {
            errors += 1;
            continue;
        }
        let ns = rates.duration_ns(frame_bits(frame, log.payload(frame)));
        let entry = usage.entry((frame.channel, frame.id)).or_default();
        entry.frames += 1;
        entry.ns += ns;
        peaks
            .entry(frame.channel)
            .or_default()
            .add(frame.time_ns, ns, window_ns);
    }

    let mut summary = Vec::new();
    for (channel, peak) in &peaks {
        let total: i64 = usage
            .iter()
            .filter(|((c, _), _)| c == channel)
            .map(|(_, u)| u.ns)
            .sum();
        let average = percent(total, log.span_ns);
        summary.push(format!(
            "{}: {average:.1} % average, {:.1} % peak",
            log.channels[usize::from(*channel)],
            percent(peak.max, window_ns),
        ));
        if average > 100.0 {
            summary.push("More than 100 %: check the bit rate.".to_owned());
        }
    }
    if errors > 0 {
        summary.push(format!("{errors} error frames, not included in the load"));
    }

    let mut usage: Vec<_> = usage.into_iter().collect();
    usage.sort_by_key(|(_, u)| std::cmp::Reverse(u.ns));
    let seconds = log.span_ns as f64 / 1e9;
    let rows = usage
        .into_iter()
        .map(|((channel, id), u)| {
            let name = names.and_then(|n| n.by_id(id)).map(|m| m.name.clone());
            vec![
                log.channels[usize::from(channel)].clone(),
                id.to_string(),
                name.unwrap_or_default(),
                u.frames.to_string(),
                format!("{:.1}", u.frames as f64 / seconds),
                format!("{:.2}", percent(u.ns, log.span_ns)),
            ]
        })
        .collect();
    Ok(Table {
        summary,
        columns: vec!["Channel", "ID", "Name", "Frames", "Per second", "Load %"],
        rows,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::can::log;

    fn bits(line: &str) -> Bits {
        let log = log::parse(format!("(1.0) can0 {line}").as_bytes()).unwrap();
        frame_bits(&log.frames[0], log.payload(&log.frames[0]))
    }

    #[test]
    fn checksum_matches_the_published_check_value() {
        let mut stuffer = Stuffer::new();
        for byte in b"123456789" {
            stuffer.push(u32::from(*byte), 8);
        }
        assert_eq!(stuffer.crc, 0x059E); // CRC-15/CAN
    }

    #[test]
    fn stuff_bits_count_towards_the_next_run() {
        let count = |value, width| {
            let mut s = Stuffer::new();
            s.push(value, width);
            s.stuff();
            s.count - width
        };
        assert_eq!(count(0b00001, 5), 0);
        assert_eq!(count(0b00000, 5), 1);
        // Stuffed 1 plus 1111 makes five ones, so a second stuff bit follows.
        assert_eq!(count(0b0_0000_1111, 9), 2);
    }

    #[test]
    fn frame_lengths_stay_within_the_standard_bounds() {
        // Unstuffed length, and the longest possible with stuff bits.
        for (line, shortest, longest) in [
            ("555#5555555555555555", 111, 135),
            ("000#0000000000000000", 111, 135),
            ("7FF#", 47, 55),
            ("15555555#5555555555555555", 131, 160),
        ] {
            let bits = bits(line);
            assert!(
                (shortest..=longest).contains(&bits.nominal),
                "{line}: {bits:?}"
            );
            assert_eq!(bits.data, 0);
        }
        assert_eq!(unstuffed_bits(false, false, 8).nominal, 111);
        assert_eq!(unstuffed_bits(true, false, 8).nominal, 131);
    }

    #[test]
    fn stuff_bits_depend_on_the_recorded_dlc() {
        // Same data, but these DLCs break up or extend runs of equal bits.
        assert_eq!(bits("1CF#R").nominal, 49);
        assert_eq!(bits("1CF#R2").nominal, 51);
        assert_eq!(bits("34B#F00FFFFF29990F0F").nominal, 116);
        assert_eq!(bits("34B#F00FFFFF29990F0F_D").nominal, 118);
    }

    #[test]
    fn fd_stuff_bits_depend_on_the_error_state() {
        // A set ESI bit ends the run of zeros around it.
        assert_eq!(bits("000##000").nominal, 74);
        assert_eq!(bits("000##200").nominal, 73);
    }

    #[test]
    fn fd_data_ending_in_a_run_gets_no_extra_stuff_bit() {
        // 0x5F ends in five ones, 0x55 does not.
        assert_eq!(bits("555##05F"), bits("555##055"));
    }

    #[test]
    fn fd_splits_nominal_and_data_phase() {
        // 0x555 and 0x55 alternate, which leaves few stuff bits.
        let switched = bits("555##15555555555555555");
        let same_rate = bits("555##05555555555555555");
        assert_eq!(same_rate.data, 0);
        let unstuffed = unstuffed_bits(false, true, 8);
        assert_eq!(
            unstuffed,
            Bits {
                nominal: 30,
                data: 96
            }
        );
        assert!((30..=33).contains(&switched.nominal), "{switched:?}");
        assert!((96..=99).contains(&switched.data), "{switched:?}");
        assert_eq!(fd_checksum_bits(16), 27);
        assert_eq!(fd_checksum_bits(20), 32);
    }

    #[test]
    fn measures_load() {
        // One frame per millisecond at 500 kbit/s.
        let text: String = (0..=1000)
            .map(|i| format!("({}.{:03}) can0 555#5555555555555555\n", i / 1000, i % 1000))
            .collect();
        let log = log::parse(text.as_bytes()).unwrap();
        let table = load(&log, None, BitRates::default(), 100).unwrap();
        let one = rates_ns(bits("555#5555555555555555"));
        let expected = 100.0 * one as f64 * 1001.0 / 1e9;
        assert_eq!(table.rows[0][5], format!("{expected:.2}"));
        assert_eq!(table.rows[0][3], "1001");
        assert!(table.summary[0].starts_with(&format!("can0: {expected:.1} % average")));
    }

    fn rates_ns(bits: Bits) -> i64 {
        BitRates::default().duration_ns(bits)
    }

    #[test]
    fn peak_finds_a_burst() {
        // 100 frames within 100 ms, then silence until 10 s.
        let mut text: String = (0..100)
            .map(|i| format!("(0.{i:03}) can0 555#5555555555555555\n"))
            .collect();
        text += "(10.0) can0 555#5555555555555555\n";
        let log = log::parse(text.as_bytes()).unwrap();
        let summary = load(&log, None, BitRates::default(), 100).unwrap().summary;
        let one = rates_ns(bits("555#5555555555555555")) as f64;
        let peak = 100.0 * one * 100.0 / 1e8;
        assert!(
            summary[0].ends_with(&format!("{peak:.1} % peak")),
            "{summary:?}"
        );
    }

    #[test]
    fn bad_settings_are_errors() {
        let log = log::parse(b"(1.0) can0 123#\n(2.0) can0 123#").unwrap();
        let zero = BitRates {
            nominal_kbps: 0,
            data_kbps: 1,
        };
        assert!(load(&log, None, zero, 100).is_err());
        assert!(load(&log, None, BitRates::default(), 0).is_err());
        let single = log::parse(b"(1.0) can0 123#").unwrap();
        assert!(load(&single, None, BitRates::default(), 100).is_err());
    }

    #[test]
    fn padding_follows_the_fd_sizes() {
        assert_eq!(
            [0, 8, 9, 12, 13, 33, 64].map(padded_len),
            [0, 8, 12, 12, 16, 48, 64]
        );
    }
}
