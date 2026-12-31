// Reads classic CAN frames from a waveform, as a receiver on the bus would.
//
// Each bit is sampled once. Nothing is repaired here: a frame passes only if its
// format and its checksum are right. See docs/adr/0003-waveform-repair.md.

use std::collections::BTreeSet;
use std::sync::Arc;

use super::bits::{Crc15, STUFF_AFTER};
use super::log::{CanId, FrameLog, ReadFrame};
use crate::wave::levels::{Edge, Levels};
use crate::wave::reception::{rate_text, Attempt, Failure, Interface, Reception};
use crate::wave::Waveform;

/// Common bit rates in bit/s.
pub const BIT_RATES: [u32; 5] = [125_000, 250_000, 500_000, 800_000, 1_000_000];
pub const MAX_BIT_RATE: u32 = 1_000_000;

/// Difference between CANH and CANL above which the bus is dominant, in volts.
/// ISO 11898-2 leaves 0.5 to 0.9 V open.
const THRESHOLD: f32 = 0.7;
const MIN_SAMPLES_PER_BIT: f64 = 10.0;

// Lengths in bits.

/// Shorter pulses are ringing or noise.
const SHORTEST_LEVEL: f64 = 0.25;
/// At least 10 recessive bits separate two frames: ACK delimiter, end of frame
/// and two bits of the pause. A late end of the bit before can shorten them.
/// Within a frame there are never more than 8, after an error flag.
const IDLE: f64 = 9.0;
/// The fast part of a CAN FD frame has pulses that are too short to count as
/// levels. Unlike on a noisy idle bus, they are dominant for longer than this
/// share of the time.
const FAST_DATA: f64 = 0.15;
/// Six dominant bits in a row. Slow edges can change the length a little.
const ERROR_FLAG: f64 = 5.5;
/// A frame never has more than 6 equal bits in a row before its end. After more
/// recessive ones, a dominant bit starts a frame or an overload flag, which only
/// asks for a pause.
const LONGEST_RUN: f64 = 6.5;
/// Largest deviation from the bit rate, as a fraction. Nodes stay within 1.6 %.
const MAX_CLOCK_ERROR: f64 = 0.03;

const DELIMITER_AND_END_OF_FRAME: u32 = 1 + 7;

pub fn read(
    waveform: &Waveform,
    bit_rate: u32,
    sample_point: u32,
    invert: bool,
) -> Result<Reception, String> {
    if !(1..=MAX_BIT_RATE).contains(&bit_rate) {
        return Err(format!(
            "the bit rate must be above 0 and at most {}",
            rate_text(MAX_BIT_RATE)
        ));
    }
    if !(50..=95).contains(&sample_point) {
        return Err("the sample point must be between 50 and 95 %".to_owned());
    }
    let sample_point = f64::from(sample_point) / 100.0;
    let samples_per_bit = |rate: u32| 1.0 / (f64::from(rate) * waveform.step_s);
    // A little slack, so rounding does not reject exactly 10.
    let enough = |rate| samples_per_bit(rate) >= MIN_SAMPLES_PER_BIT * (1.0 - 1e-6);
    if !enough(bit_rate) {
        return Err(format!(
            "the capture has {:.1} samples per bit; at least {MIN_SAMPLES_PER_BIT} are needed",
            samples_per_bit(bit_rate)
        ));
    }

    let levels = Levels::new(waveform, THRESHOLD, invert);
    let (attempts, frames) = decode(waveform, &levels, samples_per_bit(bit_rate), sample_point);
    let hint = if !frames.is_empty() {
        None
    } else if levels.range.1 <= THRESHOLD {
        Some(match levels.range.0 < -THRESHOLD {
            true => "The voltage is negative. Try swapping the wires.".to_owned(),
            false => format!("No bus traffic: the voltage never rises above {THRESHOLD} V."),
        })
    } else if levels.range.0 > THRESHOLD {
        Some(format!(
            "The voltage never falls below {THRESHOLD} V. Reading needs CANH and CANL, or their difference."
        ))
    } else {
        // Frames that pass at another rate prove more than any measurement.
        let other = BIT_RATES.into_iter().find(|rate| {
            *rate != bit_rate && enough(*rate) && {
                let bit = samples_per_bit(*rate);
                !decode(waveform, &levels, bit, sample_point).1.is_empty()
            }
        });
        let can_fd = attempts.iter().any(|a| a.outcome == Err(Failure::CanFd));
        match other {
            Some(rate) => Some(format!(
                "Frames can be read at {}. Check the bit rate.",
                rate_text(rate)
            )),
            None if can_fd => None, // their number says it all
            None => Some("No frame could be read at this or any common bit rate.".to_owned()),
        }
    };
    let span_ns = nanoseconds(waveform.end_s() - waveform.start_s);
    Ok(Reception {
        title: format!(
            "{}, {}",
            Interface::ClassicCan { bit_rate }.title(),
            rate_text(bit_rate)
        ),
        attempts,
        frames: Arc::new(FrameLog::from_waveform(frames, span_ns)?),
        hint,
    })
}

fn nanoseconds(seconds: f64) -> i64 {
    (seconds * 1e9).round() as i64
}

/// `bit` is the length of a bit in samples.
fn decode(
    waveform: &Waveform,
    levels: &Levels,
    bit: f64,
    sample_point: f64,
) -> (Vec<Attempt>, Vec<ReadFrame>) {
    let mut attempts = Vec::new();
    let mut frames = Vec::new();
    for burst in bursts(levels, bit, sample_point) {
        let start_s = waveform.start_s + burst.edges[0] * waveform.step_s;
        let clock = Clock::fit(&burst.edges, bit);
        let flag = burst.flag.map(|at| (at - clock.start) / clock.bit);
        let mut id = None;
        let mut result = Reader::new(levels, clock, sample_point).frame(flag, &mut id);
        if result.is_err() {
            if let Some(fd_id) = can_fd_id(levels, &burst.edges, bit, sample_point) {
                id = Some(fd_id);
                result = Err(Failure::CanFd);
            }
        }
        if burst.began_before && result.is_err() {
            continue; // the rest of a frame, not a damaged one
        }
        let attempt = |outcome, acknowledged, error_flag| Attempt {
            start_s,
            id,
            outcome,
            acknowledged,
            error_flag,
        };
        attempts.push(match result {
            Ok(received) => {
                frames.push(ReadFrame {
                    time_ns: nanoseconds(start_s),
                    ..received.frame
                });
                attempt(Ok(()), Some(received.acknowledged), received.error_flag)
            }
            Err(failure) => attempt(Err(failure), None, flag.is_some()),
        });
    }
    // An ID normally stands for one kind of frame, so this one is damaged.
    let classic: BTreeSet<CanId> = frames.iter().map(|f| f.id).collect();
    for attempt in &mut attempts {
        let known = attempt.id.is_some_and(|id| classic.contains(&id));
        if attempt.outcome == Err(Failure::CanFd) && known {
            attempt.outcome = Err(Failure::Format);
        }
    }
    (attempts, frames)
}

/// The ID of a frame whose start marks it as CAN FD. The faster bits after that
/// would mislead the clock, so it only follows the edges before them.
fn can_fd_id(levels: &Levels, edges: &[f64], bit: f64, sample_point: f64) -> Option<CanId> {
    // Where the mark is at the latest, for standard and extended IDs.
    [17.0, 41.0].into_iter().find_map(|end| {
        let count = edges.partition_point(|e| *e < edges[0] + end * bit);
        let clock = Clock::fit(&edges[..count], bit);
        let mut id = None;
        let result = Reader::new(levels, clock, sample_point).content(&mut id);
        id.filter(|_| result.err() == Some(Failure::CanFd))
    })
}

/// Bus activity between two idle periods: one frame, with the error flag that
/// may follow it. Positions are in samples.
struct Burst {
    /// Recessive-to-dominant edges. The first one is the start of the frame.
    edges: Vec<f64>,
    /// Start of the error flag, if there is one.
    flag: Option<f64>,
    /// Too little of the bus was seen before, so the start may be missing.
    began_before: bool,
}

fn bursts(levels: &Levels, bit: f64, sample_point: f64) -> Vec<Burst> {
    let (starts_dominant, edges) = levels.edges(SHORTEST_LEVEL * bit);
    let mut bursts: Vec<Burst> = Vec::new();
    // Start of the current recessive level.
    let mut recessive_from = (!starts_dominant).then_some(0.0);
    for (i, Edge { at, high }) in edges.iter().copied().enumerate() {
        if !high {
            if recessive_from.is_some() {
                continue; // the end of a pulse that was no start bit
            }
            if let (Some(burst), Some(before)) = (bursts.last_mut(), i.checked_sub(1)) {
                let start = edges[before].at;
                let first = burst.edges.len() == 1;
                let is_long = at - start >= ERROR_FLAG * bit;
                let pause = before.checked_sub(1).map_or(0.0, |p| start - edges[p].at);
                if first || pause < LONGEST_RUN * bit {
                    // Keeps the first of several flags. Bits right after one
                    // mean that it was none.
                    burst.flag = is_long.then(|| burst.flag.unwrap_or(start));
                }
                if first && is_long && start < IDLE * bit {
                    burst.began_before = true; // a flag, not a frame
                }
            }
            recessive_from = Some(at);
            continue;
        }
        let quiet_from = recessive_from.unwrap_or(at);
        let idle = at - quiet_from >= IDLE * bit
            && !(levels.high_share(at - IDLE * bit, at) > FAST_DATA
                && bursts
                    .last()
                    .is_some_and(|b| can_fd_id(levels, &b.edges, bit, sample_point).is_some()));
        if idle && !levels.is_high(at + sample_point * bit) {
            // Too short for a start bit. The bus stays idle.
            continue;
        }
        recessive_from = None;
        match bursts.last_mut() {
            Some(burst) if !idle => {
                burst.edges.push(at);
            }
            _ if idle || !starts_dominant => bursts.push(Burst {
                edges: vec![at],
                flag: None,
                began_before: at - quiet_from < LONGEST_RUN * bit,
            }),
            _ => {}
        }
    }
    bursts
}

/// Position of the bits, from a line through the edges that a sender drives.
#[derive(Clone, Copy)]
struct Clock {
    start: f64,
    bit: f64,
}

impl Clock {
    fn fit(edges: &[f64], nominal: f64) -> Self {
        let mut clock = Self {
            start: edges[0],
            bit: nominal,
        };
        // Follow the edges first, because over a whole frame even a small clock
        // error adds up to more than a bit.
        let mut line = Line::default();
        let mut numbered = Vec::with_capacity(edges.len());
        for edge in edges {
            let number = clock.nearest_bit(*edge);
            numbered.push((number, *edge));
            line.add(number, *edge - edges[0], nominal);
            clock = line.clock(edges[0], nominal);
        }
        // The acknowledging nodes drive their edge a little late, and noise can
        // move others.
        let mut line = Line::default();
        for (number, edge) in numbered {
            let expected = clock.start + number * clock.bit;
            if (edge - expected).abs() <= 0.15 * nominal {
                line.add(number, edge - edges[0], nominal);
            }
        }
        match line.count > 0.0 {
            true => line.clock(edges[0], nominal),
            false => clock,
        }
    }

    fn nearest_bit(self, position: f64) -> f64 {
        ((position - self.start) / self.bit).round()
    }
}

/// Sums for a least-squares line through edge positions, relative to the
/// nominal ones.
#[derive(Default)]
struct Line {
    count: f64,
    x: f64,
    y: f64,
    xx: f64,
    xy: f64,
}

impl Line {
    fn add(&mut self, number: f64, position: f64, nominal: f64) {
        let offset = position - number * nominal;
        self.count += 1.0;
        self.x += number;
        self.y += offset;
        self.xx += number * number;
        self.xy += number * offset;
    }

    fn clock(&self, origin: f64, nominal: f64) -> Clock {
        // Holds the nominal rate until edges span about ten bits.
        const PRIOR: f64 = 100.0;
        let spread = self.xx - self.x * self.x / self.count;
        let slope = (self.xy - self.x * self.y / self.count) / (spread + PRIOR);
        let limit = MAX_CLOCK_ERROR * nominal;
        let slope = slope.clamp(-limit, limit);
        Clock {
            start: origin + (self.y - slope * self.x) / self.count,
            bit: nominal + slope,
        }
    }
}

struct Received {
    /// Without its time.
    frame: ReadFrame,
    acknowledged: bool,
    error_flag: bool,
}

struct Reader<'a> {
    levels: &'a Levels,
    clock: Clock,
    sample_point: f64,
    /// Number of the next bit on the wire, counted from the start of frame.
    next: u32,
    last: bool,
    run: u32,
    crc: Crc15,
}

impl<'a> Reader<'a> {
    fn new(levels: &'a Levels, clock: Clock, sample_point: f64) -> Self {
        Self {
            levels,
            clock,
            sample_point,
            next: 0,
            last: true, // the idle bus is recessive
            run: 0,
            crc: Crc15::default(),
        }
    }

    /// Reads the frame. `flag` is where an error flag starts, in bits. `id` is
    /// set as soon as it was read, also if the frame then fails.
    fn frame(&mut self, flag: Option<f64>, id: &mut Option<CanId>) -> Result<Received, Failure> {
        let content = self.content(id).map_err(|failure| {
            // The node that found the error raises its flag at the next bit.
            let overwritten = flag.is_some_and(|flag| flag < f64::from(self.next) + 0.5);
            match failure {
                Failure::Stuffing | Failure::Format | Failure::Crc if overwritten => {
                    Failure::CutOff
                }
                other => other,
            }
        })?;
        // From here on, all of the frame has arrived. A flag means that a node
        // rejected it, or that the sender saw no acknowledgment.
        let acknowledged = !self.wire_bit()?;
        let after = f64::from(self.next);
        let mut error_flag = false;
        for i in 0..DELIMITER_AND_END_OF_FRAME {
            // Receivers accept a frame before its last bit, and a dominant level
            // there only asks for a pause.
            let is_last = i + 1 == DELIMITER_AND_END_OF_FRAME;
            if self.wire_bit()? || is_last {
                continue;
            }
            // The dominant bit has to be part of the flag.
            let sampled = f64::from(self.next - 1) + self.sample_point;
            if !flag.is_some_and(|flag| flag >= after - 1.5 && flag <= sampled) {
                return Err(Failure::Format);
            }
            error_flag = true;
            break;
        }
        Ok(Received {
            frame: content,
            acknowledged,
            error_flag,
        })
    }

    /// Everything from the start of the frame to the CRC delimiter.
    fn content(&mut self, id: &mut Option<CanId>) -> Result<ReadFrame, Failure> {
        if self.bit()? {
            return Err(Failure::Format);
        }
        let base = self.number(11)?;
        // Extended frames have the SRR bit here, which receivers ignore.
        let mut remote = self.bit()?;
        let extended = self.bit()?;
        let value = match extended {
            true => base << 18 | self.number(18)?,
            false => base,
        };
        let frame_id = CanId::new(value, extended).expect("the ID has 11 or 29 bits");
        if extended {
            remote = self.bit()?;
        }
        *id = Some(frame_id);
        // Reserved in classic CAN. CAN FD marks its frames with it.
        if self.bit()? {
            return Err(Failure::CanFd);
        }
        if extended {
            self.bit()?; // reserved, either value is accepted
        }
        let dlc = self.number(4)? as u8;
        let len = if remote { 0 } else { dlc.min(8) };
        let data = (0..len)
            .map(|_| Ok(self.number(8)? as u8))
            .collect::<Result<_, _>>()?;
        let expected = u32::from(self.crc.value());
        let crc = self.number(15)?;
        self.stuff_bit()?;
        if crc != expected {
            return Err(Failure::Crc);
        }
        if !self.wire_bit()? {
            return Err(Failure::Format);
        }
        Ok(ReadFrame {
            time_ns: 0,
            id: frame_id,
            remote,
            dlc,
            data,
        })
    }

    fn number(&mut self, bits: u32) -> Result<u32, Failure> {
        (0..bits).try_fold(0, |value, _| Ok(value << 1 | u32::from(self.bit()?)))
    }

    /// The next bit of the frame, without stuff bits. Recessive is `true`.
    fn bit(&mut self) -> Result<bool, Failure> {
        self.stuff_bit()?;
        let bit = self.wire_bit()?;
        self.run = if self.run > 0 && bit == self.last {
            self.run + 1
        } else {
            1
        };
        self.last = bit;
        self.crc.push(bit);
        Ok(bit)
    }

    /// Checks and skips the stuff bit, if one is due.
    fn stuff_bit(&mut self) -> Result<(), Failure> {
        if self.run == STUFF_AFTER {
            if self.wire_bit()? == self.last {
                return Err(Failure::Stuffing);
            }
            self.last = !self.last;
            self.run = 1;
        }
        Ok(())
    }

    fn wire_bit(&mut self) -> Result<bool, Failure> {
        let position =
            self.clock.start + (f64::from(self.next) + self.sample_point) * self.clock.bit;
        if position > self.levels.end {
            return Err(Failure::CaptureEnd);
        }
        self.next += 1;
        Ok(!self.levels.is_high(position))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wave::synthetic::{Bus, Random};

    const IDLE_BUS: &str = "11111111111111";
    const PAUSE: &str = "111";

    struct Sent {
        id: CanId,
        remote: bool,
        dlc: u8,
        data: Vec<u8>,
        bits: String,
    }

    impl Sent {
        fn matches(&self, frame: &ReadFrame) -> bool {
            (self.id, self.remote, self.dlc) == (frame.id, frame.remote, frame.dlc)
                && self.data == frame.data
        }

        /// Bits up to the end of the CRC with its stuff bit.
        fn content(&self) -> &str {
            &self.bits[..self.bits.len() - 10]
        }
    }

    /// Frames whose bits come from another program, so that a mistake here
    /// cannot hide in the test as well.
    fn sent() -> Vec<Sent> {
        include_str!("testdata/frames.txt")
            .lines()
            .filter(|line| !line.starts_with('#'))
            .map(|line| {
                let fields: Vec<&str> = line.split(' ').collect();
                Sent {
                    id: CanId::parse(fields[0]).unwrap(),
                    remote: fields[1] == "R",
                    dlc: fields[2].parse().unwrap(),
                    data: hex::decode(fields[3].trim_matches('-')).unwrap(),
                    bits: fields[4].to_owned(),
                }
            })
            .collect()
    }

    fn read_frames(waveform: &Waveform, bit_rate: u32) -> (Vec<Attempt>, Vec<ReadFrame>) {
        let bit = 1.0 / (f64::from(bit_rate) * waveform.step_s);
        decode(waveform, &Levels::new(waveform, THRESHOLD, false), bit, 0.8)
    }

    /// The only attempt in a clean capture of these bits.
    fn single(bits: &str) -> Attempt {
        let bits = format!("{IDLE_BUS}{bits}{IDLE_BUS}");
        let (attempts, _) = read_frames(&Bus::default().bits(&bits, 1.0, 1), 500_000);
        assert_eq!(attempts.len(), 1, "{attempts:?}");
        attempts[0].clone()
    }

    #[test]
    fn clean_frames_are_all_read() {
        let sent = sent();
        for (bit_rate, samples_per_bit, actual, pause) in [
            (500_000, 20.0, 1.0, "111"),
            (500_000, 10.0, 1.005, "11"),
            (1_000_000, 10.0, 0.995, "111"),
            (125_000, 40.0, 1.015, "111"),
            (33_333, 13.7, 0.985, "11"),
        ] {
            let bus = Bus {
                bit_rate: bit_rate.into(),
                samples_per_bit,
                ..Bus::default()
            };
            let mut bits = IDLE_BUS.to_owned();
            for frame in &sent {
                bits += &frame.bits;
                bits += pause;
            }
            bits += IDLE_BUS;
            let (attempts, frames) = read_frames(&bus.bits(&bits, actual, 1), bit_rate);
            assert_eq!(attempts.len(), sent.len(), "{bit_rate}");
            assert_eq!(frames.len(), sent.len(), "{bit_rate}");
            assert!(frames.iter().zip(&sent).all(|(f, s)| s.matches(f)));
            for attempt in attempts {
                assert_eq!(attempt.acknowledged, Some(true));
                assert!(!attempt.error_flag);
            }
        }
    }

    #[test]
    fn a_wrong_bit_never_gives_a_wrong_frame() {
        for frame in sent() {
            for wrong in 0..frame.bits.len() {
                let mut bits = frame.bits.clone().into_bytes();
                bits[wrong] ^= 1; // `0` and `1`
                let bits = String::from_utf8(bits).unwrap();
                let bits = format!("{IDLE_BUS}{bits}{IDLE_BUS}");
                let wave = Bus::default().bits(&bits, 1.0, 1);
                let (attempts, frames) = read_frames(&wave, 500_000);
                assert!(!attempts.is_empty());
                assert!(frames.iter().all(|f| frame.matches(f)));
                // Only the ACK slot and the last bit do not matter.
                let harmless = [frame.content().len() + 1, frame.bits.len() - 1];
                assert_eq!(frames.len(), usize::from(harmless.contains(&wrong)));
            }
        }
    }

    #[test]
    fn error_flags_cut_frames_off() {
        let flag = "00000011111111";
        for frame in sent() {
            // After every bit of the content, as for a bit error.
            for end in 12..frame.content().len() {
                let attempt = single(&format!("{}{flag}", &frame.bits[..end]));
                assert_eq!(attempt.outcome, Err(Failure::CutOff), "{end}");
                assert!(attempt.error_flag);
                // Other nodes answer with their own flags.
                let longer = single(&format!("{}000000{flag}", &frame.bits[..end]));
                assert_eq!(longer.outcome, Err(Failure::CutOff), "{end}");
            }
        }
    }

    #[test]
    fn frames_rejected_after_their_end_still_count() {
        let flag = "00000011111111";
        for frame in sent() {
            let content = frame.content();
            // A receiver found a CRC error. This capture does not have it.
            let attempt = single(&format!("{content}101{flag}"));
            assert_eq!((attempt.outcome, attempt.error_flag), (Ok(()), true));
            assert_eq!(attempt.acknowledged, Some(true));
            // The sender missed the acknowledgment.
            let attempt = single(&format!("{content}11{flag}"));
            assert_eq!((attempt.outcome, attempt.error_flag), (Ok(()), true));
            assert_eq!(attempt.acknowledged, Some(false));
            // An overload flag only asks for a pause.
            let attempt = single(&format!("{}{flag}", frame.bits));
            assert_eq!((attempt.outcome, attempt.error_flag), (Ok(()), false));
            // Further flags do not hide that a node rejected the frame.
            for later in ["1110000001", "11111111000000"] {
                let attempt = single(&format!("{content}101000000{later}11111111"));
                assert_eq!((attempt.outcome, attempt.error_flag), (Ok(()), true));
            }
            // An overload flag does not excuse a wrong bit before it, or reject the frame.
            for end in ["1001111111", "1011011111"] {
                let attempt = single(&format!("{content}{end}11{flag}"));
                let expected = (Err(Failure::Format), false);
                assert_eq!((attempt.outcome, attempt.error_flag), expected, "{end}");
            }
        }
    }

    #[test]
    fn failures_name_what_was_wrong() {
        // 0x55 with no data: 0 00001 010101 ...
        let frame = &sent()[6];
        let content = frame.content();
        let end = "1011111111";
        assert_eq!(single(&frame.bits).outcome, Ok(()));
        // The CRC delimiter, then a dominant bit in the end of the frame.
        assert_eq!(
            single(&format!("{content}0011111111")).outcome,
            Err(Failure::Format)
        );
        assert_eq!(
            single(&format!("{content}1011101111")).outcome,
            Err(Failure::Format)
        );
        // Two bits of the ID swapped: the stuffing stays right.
        let swapped = content.replacen("0101", "0110", 1);
        let attempt = single(&format!("{swapped}{end}"));
        assert_eq!(attempt.outcome, Err(Failure::Crc));
        assert!(attempt.id.is_some() && attempt.id != Some(frame.id));
        // The sender stops.
        assert_eq!(single(&content[..14]).outcome, Err(Failure::Stuffing));
    }

    #[test]
    fn frames_at_the_ends_of_the_capture() {
        let sent = sent();
        let (first, second) = (&sent[9], &sent[10]);
        // Noise at the first sample does not matter.
        let levels: Vec<_> = [(false, 0.1), (true, 3.0)]
            .into_iter()
            .chain(first.bits.bytes().map(|b| (b == b'1', 1.0)))
            .chain([(true, 5.0)])
            .collect();
        let wave = Bus::default().capture(&levels, 1.0, 1);
        assert_eq!(read_frames(&wave, 500_000).1.len(), 1);
        // Neither does a flag that ends something before the capture.
        let bits = format!("11111110000001{IDLE_BUS}{}{PAUSE}", first.bits);
        let (attempts, _) = read_frames(&Bus::default().bits(&bits, 1.0, 1), 500_000);
        assert_eq!(attempts.len(), 1);
        // A capture that a frame triggered may start just before it.
        let bits = format!("111{}{PAUSE}{}{PAUSE}", first.bits, second.bits);
        let wave = Bus::default().bits(&bits, 1.0, 1);
        assert_eq!(read_frames(&wave, 500_000).1.len(), 2);
        // The rest of a frame is not a damaged one.
        for cut in 1..first.bits.len() {
            let wave = Bus::default().bits(&bits[3 + cut..], 1.0, 1);
            let (attempts, frames) = read_frames(&wave, 500_000);
            assert_eq!((attempts.len(), frames.len()), (1, 1), "{cut}");
            assert!(second.matches(&frames[0]));
        }
        for cut in 1..second.bits.len() - 1 {
            let bits = &bits[..bits.len() - PAUSE.len() - second.bits.len() + cut];
            let (attempts, _) = read_frames(&Bus::default().bits(bits, 1.0, 1), 500_000);
            assert_eq!(attempts.len(), 2, "{cut}");
            assert_eq!(attempts[1].outcome, Err(Failure::CaptureEnd), "{cut}");
        }
    }

    #[test]
    fn damaged_signals_never_give_a_wrong_frame() {
        let sent = sent();
        let mut random = Random::new(3);
        for (bus, at_least) in [
            (
                Bus {
                    noise: 0.1,
                    ..Bus::default()
                },
                1.0,
            ),
            (
                Bus {
                    noise: 0.5,
                    ..Bus::default()
                },
                0.0,
            ),
            (
                Bus {
                    noise: 1.5,
                    ..Bus::default()
                },
                0.0,
            ),
            (
                Bus {
                    ringing: 1.5,
                    ..Bus::default()
                },
                0.95,
            ),
            (
                Bus {
                    release: 0.4,
                    ..Bus::default()
                },
                0.95,
            ),
            (
                Bus {
                    release: 1.0,
                    noise: 0.2,
                    ..Bus::default()
                },
                0.0,
            ),
        ] {
            let mut bits = IDLE_BUS.to_owned();
            let mut order = Vec::new();
            for _ in 0..1000 {
                let frame = &sent[random.below(sent.len())];
                bits += &frame.bits;
                bits += PAUSE;
                order.push(frame);
            }
            let start = |i: usize| {
                let before = order[..i].iter().map(|f| f.bits.len() + PAUSE.len());
                (IDLE_BUS.len() + before.sum::<usize>()) as f64 / bus.bit_rate
            };
            let starts: Vec<f64> = (0..order.len()).map(start).collect();
            let (_, frames) = read_frames(&bus.bits(&bits, 1.0, 4), 500_000);
            for frame in &frames {
                let time = frame.time_ns as f64 / 1e9;
                let i = starts.partition_point(|s| *s < time + 1.0 / bus.bit_rate) - 1;
                assert!(order[i].matches(frame), "{frame:?}");
            }
            let share = frames.len() as f64 / order.len() as f64;
            assert!(share >= at_least, "{share}");
        }
    }

    #[test]
    fn noise_alone_is_no_frame() {
        let bus = Bus {
            noise: 1.0,
            ..Bus::default()
        };
        let wave = bus.capture(&[(true, 50_000.0)], 1.0, 5);
        assert_eq!(read_frames(&wave, 500_000).1, []);
    }

    #[test]
    fn can_fd_frames_are_recognized() {
        let mut random = Random::new(6);
        for fast in [1.0, 0.25, 0.0625] {
            // ID 0x155, then the marks of CAN FD with a faster data part.
            let mut levels: Vec<_> = format!("{IDLE_BUS}0001010101010010")
                .bytes()
                .map(|b| (b == b'1', 1.0))
                .collect();
            levels.push((true, 0.8 + 0.2 * fast));
            let mut last = false;
            for _ in 0..200 {
                last = !last;
                levels.push((last, fast * (1 + random.below(5)) as f64));
            }
            levels.extend([(true, 1.0), (false, 1.0), (true, 30.0)]);
            let bus = Bus {
                samples_per_bit: 80.0,
                ..Bus::default()
            };
            let (attempts, _) = read_frames(&bus.capture(&levels, 1.0, 1), 500_000);
            assert_eq!(attempts.len(), 1, "{fast}");
            assert_eq!(attempts[0].outcome, Err(Failure::CanFd));
            assert_eq!(attempts[0].id, CanId::new(0x155, false));
            // Also shortly after the start of the capture. The frame count then
            // needs no hint.
            let wave = bus.capture(&levels[IDLE_BUS.len() - 7..], 1.0, 1);
            let reception = read(&wave, 500_000, 80, false).unwrap();
            assert_eq!(reception.attempts[0].outcome, Err(Failure::CanFd));
            assert_eq!(reception.hint, None);
        }
    }

    #[test]
    fn hints_say_what_to_check() {
        let bits = format!("{IDLE_BUS}{}{IDLE_BUS}", sent()[9].bits);
        let wave = Bus::default().bits(&bits, 1.0, 1);
        let hint = |rate, invert| read(&wave, rate, 80, invert).unwrap().hint;
        assert_eq!(hint(500_000, false), None);
        for rate in [250_000, 1_000_000, 400_000] {
            let hint = hint(rate, false).unwrap();
            assert!(hint.contains("500 kbit/s"), "{hint}");
        }
        assert!(hint(500_000, true).unwrap().contains("swapping"));

        let flat = Bus::default().bits(IDLE_BUS, 1.0, 1);
        let hint = read(&flat, 500_000, 80, false).unwrap().hint.unwrap();
        assert!(hint.contains("never rises"), "{hint}");
        let noise = Bus {
            noise: 1.0,
            ..Bus::default()
        };
        let noise = noise.bits(IDLE_BUS, 1.0, 1);
        let hint = read(&noise, 500_000, 80, false).unwrap().hint.unwrap();
        assert!(hint.contains("No frame"), "{hint}");
    }

    #[test]
    fn unusable_settings_are_rejected() {
        let wave = Bus::default().bits(IDLE_BUS, 1.0, 1); // 10 MS/s
        assert!(read(&wave, 1_000_000, 80, false).is_ok());
        for (rate, sample_point) in [(0, 80), (1_000_001, 80), (500_000, 0), (500_000, 100)] {
            assert!(read(&wave, rate, sample_point, false).is_err(), "{rate}");
        }
        let coarse = Bus {
            samples_per_bit: 9.0,
            ..Bus::default()
        };
        let error = read(&coarse.bits(IDLE_BUS, 1.0, 1), 500_000, 80, false).unwrap_err();
        assert!(error.contains("9.0 samples per bit"), "{error}");
    }

    #[test]
    fn the_report_counts_by_id() {
        let sent = sent();
        let content = sent[6].content();
        let swapped = content.replacen("0101", "0110", 1);
        let parts = [
            sent[6].bits.clone(),
            format!("{}00000011111111", &sent[6].bits[..20]),
            format!("{content}1111111111"),
            format!("{swapped}1011111111"),
            format!("{}00000011111111", &sent[6].bits[..5]),
        ];
        let bits = format!("{IDLE_BUS}{}{IDLE_BUS}", parts.join(PAUSE));
        let wave = Bus::default().bits(&bits, 1.0, 1);
        let reception = read(&wave, 500_000, 80, false).unwrap();
        let report = reception.report();
        let rows: Vec<String> = report.rows.iter().map(|r| r.join(" ")).collect();
        // Seen, intact, first damage, cut off, stuffing, format, CRC, error
        // flag, no ACK. A bit lasts 2 µs, and the first damaged frame starts after 63.
        let expected = [
            "055 3 2 0.1260 1 0 0 0 1 1",
            "059 ? 1 0 0.2980 0 0 0 1 0 0",
            "not readable 1 0 0.3959 1 0 0 0 1 0",
        ];
        assert_eq!(rows, expected);
        assert_eq!(report.summary[1], "Frames: 2 intact, 3 damaged");
        assert_eq!(reception.frames.frames.len(), 2);
    }

    #[test]
    fn the_demo_capture_shows_one_good_and_two_damaged_frames() {
        let csv = include_bytes!("../../../../examples/waveform-demo/capture.csv");
        let wave = crate::wave::csv::Capture::default()
            .parse(csv, None)
            .unwrap();
        let reception = read(&wave, 500_000, 80, false).unwrap();
        let frames = &reception.frames;
        assert_eq!((frames.frames.len(), reception.attempts.len()), (1, 3));
        assert_eq!(frames.frames[0].id, CanId::new(0x123, false).unwrap());
        assert_eq!(frames.payload(&frames.frames[0]), [0x11, 0x22, 0x33, 0x44]);
    }
}
