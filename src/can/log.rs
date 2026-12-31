// CAN logs: data model and parsers for `candump -l`/`-L` and Vector ASC files.
//
// Parsing is forgiving: lines that look like frames but cannot be read are
// counted and reported, so one damaged line does not hide the rest of a log.

use std::collections::BTreeSet;
use std::fmt;
use std::sync::Arc;

const EXTENDED_FLAG: u32 = 1 << 31;
const CANDUMP_ERROR_FLAG: u32 = 1 << 29;
const MAX_STANDARD: u32 = 0x7FF;
const MAX_EXTENDED: u32 = 0x1FFF_FFFF;
const MAX_CLASSIC_LEN: usize = 8;
const MAX_FD_LEN: usize = 64;

/// CAN identifier. Standard and extended IDs with the same number differ.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CanId(u32);

impl CanId {
    pub fn new(value: u32, extended: bool) -> Option<Self> {
        match extended {
            true if value <= MAX_EXTENDED => Some(Self(value | EXTENDED_FLAG)),
            false if value <= MAX_STANDARD => Some(Self(value)),
            _ => None,
        }
    }

    pub fn value(self) -> u32 {
        self.0 & !EXTENDED_FLAG
    }

    pub fn is_extended(self) -> bool {
        self.0 & EXTENDED_FLAG != 0
    }

    /// Parses the form that `Display` writes: `1A5`, or `18FEF100x` if extended.
    pub fn parse(text: &str) -> Option<Self> {
        Self::parse_radix(text, 16)
    }

    fn parse_radix(text: &str, radix: u32) -> Option<Self> {
        let digits = text.strip_suffix(['x', 'X']);
        let value = parse_digits(digits.unwrap_or(text), radix)?;
        Self::new(value, digits.is_some())
    }
}

impl fmt::Display for CanId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.is_extended() {
            write!(f, "{:08X}x", self.value())
        } else {
            write!(f, "{:03X}", self.value())
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrameKind {
    Data,
    Remote,
    Error,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    /// Time since the first frame of the log. Frames read from a waveform keep
    /// the time of the capture instead, which can start below 0.
    pub time_ns: i64,
    pub id: CanId,
    /// Index into [`FrameLog::channels`].
    pub channel: u16,
    pub kind: FrameKind,
    pub fd: bool,
    /// CAN FD bit rate switch.
    pub brs: bool,
    /// CAN FD error state indicator: the sender is error passive.
    pub esi: bool,
    /// Data length code as sent. Remote frames ask for a length but carry no
    /// data, and classic frames may use 9 to 15 for 8 bytes.
    pub dlc: u8,
    len: u8,
    offset: u32,
}

/// Content of a classic frame, for [`FrameLog::from_waveform`].
#[derive(Clone, Debug, PartialEq)]
pub struct ReadFrame {
    pub time_ns: i64,
    pub id: CanId,
    pub remote: bool,
    pub dlc: u8,
    pub data: Vec<u8>,
}

/// Lines that looked like frames but could not be read.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Skipped {
    pub count: usize,
    /// Number and text of the first such line.
    pub first: Option<(usize, String)>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct FrameLog {
    pub channels: Vec<String>,
    /// Ordered by time.
    pub frames: Vec<Frame>,
    /// Time from the first to the last frame of the whole log, or the length of
    /// the waveform that the frames were read from. Filtering keeps it, so rates and bus load stay correct for a subset.
    pub span_ns: i64,
    pub skipped: Skipped,
    ids: BTreeSet<CanId>,
    data: Arc<[u8]>,
}

impl FrameLog {
    /// Classic frames read from a waveform that lasts `span_ns`, ordered by
    /// time. There may be none.
    pub fn from_waveform(frames: Vec<ReadFrame>, span_ns: i64) -> Result<FrameLog, String> {
        let mut log = Builder::default();
        for frame in frames {
            log.push(RawFrame {
                time_ns: frame.time_ns,
                channel: "waveform".to_owned(),
                id: frame.id,
                kind: match frame.remote {
                    true => FrameKind::Remote,
                    false => FrameKind::Data,
                },
                fd: false,
                brs: false,
                esi: false,
                dlc: Some(frame.dlc),
                data: frame.data,
            })?;
        }
        Ok(log.into_log(span_ns))
    }

    pub fn payload(&self, frame: &Frame) -> &[u8] {
        let start = frame.offset as usize;
        &self.data[start..start + usize::from(frame.len)]
    }

    pub fn contains(&self, id: CanId) -> bool {
        self.ids.contains(&id)
    }

    /// Keeps the frames for which `keep` holds. Payloads stay shared.
    pub fn filtered(&self, keep: impl Fn(&Frame) -> bool) -> FrameLog {
        let frames: Vec<Frame> = self.frames.iter().copied().filter(|f| keep(f)).collect();
        FrameLog {
            channels: self.channels.clone(),
            span_ns: self.span_ns,
            skipped: self.skipped.clone(),
            ids: ids_of(&frames),
            data: Arc::clone(&self.data),
            frames,
        }
    }

    pub fn summary(&self) -> String {
        let mut text = format!(
            "{} frames, {} IDs, {:.3} s",
            self.frames.len(),
            self.ids.len(),
            self.span_ns as f64 / 1e9
        );
        if self.channels.len() > 1 {
            text += &format!(", channels {}", self.channels.join(" "));
        }
        if let Some((line, _)) = &self.skipped.first {
            text += &format!("\n{} unreadable lines, first: {line}", self.skipped.count);
        }
        text
    }
}

fn ids_of(frames: &[Frame]) -> BTreeSet<CanId> {
    frames
        .iter()
        .filter(|f| f.kind != FrameKind::Error)
        .map(|f| f.id)
        .collect()
}

/// Reads a log, detecting its format.
pub fn parse(bytes: &[u8]) -> Result<FrameLog, String> {
    let text = String::from_utf8_lossy(bytes);
    if text.trim().is_empty() {
        return Err("the file is empty".to_owned());
    }
    let mut log = Builder::default();
    if is_candump(&text) {
        parse_candump(&text, &mut log)?;
    } else {
        parse_asc(&text, &mut log)?;
    }
    log.finish()
}

/// Tells `candump` from ASC by the first line that is clearly one of them, so
/// that damaged lines before it do not matter.
fn is_candump(text: &str) -> bool {
    for line in text.lines() {
        if candump_frame(line).is_some() {
            return true;
        }
        let fields: Vec<&str> = line.split_ascii_whitespace().collect();
        let Some((first, rest)) = fields.split_first() else {
            continue;
        };
        let is_frame = |time| matches!(asc_event(time, rest, 16), Line::Frame(_));
        if first.eq_ignore_ascii_case("base") || parse_time(first).is_some_and(is_frame) {
            return false;
        }
    }
    // No line is readable. This decides which lines the error message counts.
    text.trim_start().starts_with('(')
}

/// What a line of a log turned out to be.
enum Line {
    Frame(RawFrame),
    /// Not a frame on the bus: comments, statistics, other events.
    Other,
    Unreadable,
}

struct RawFrame {
    time_ns: i64,
    channel: String,
    id: CanId,
    kind: FrameKind,
    fd: bool,
    brs: bool,
    esi: bool,
    /// `None` if it follows from the data.
    dlc: Option<u8>,
    data: Vec<u8>,
}

#[derive(Default)]
struct Builder {
    channels: Vec<String>,
    frames: Vec<Frame>,
    data: Vec<u8>,
    skipped: Skipped,
}

impl Builder {
    fn add(&mut self, number: usize, text: &str, line: Line) -> Result<(), String> {
        let raw = match line {
            Line::Frame(raw) => raw,
            Line::Other => return Ok(()),
            Line::Unreadable => {
                self.skipped.count += 1;
                self.skipped
                    .first
                    .get_or_insert_with(|| (number + 1, text.trim().to_owned()));
                return Ok(());
            }
        };
        self.push(raw)
    }

    fn push(&mut self, raw: RawFrame) -> Result<(), String> {
        let channel = match self.channels.iter().position(|c| *c == raw.channel) {
            Some(index) => index,
            None => {
                self.channels.push(raw.channel);
                self.channels.len() - 1
            }
        };
        self.frames.push(Frame {
            time_ns: raw.time_ns,
            id: raw.id,
            channel: u16::try_from(channel).map_err(|_| "too many channels")?,
            kind: raw.kind,
            fd: raw.fd,
            brs: raw.brs,
            esi: raw.esi,
            dlc: raw.dlc.unwrap_or(dlc_for(raw.data.len())),
            len: raw.data.len() as u8, // at most 64
            offset: u32::try_from(self.data.len()).map_err(|_| "the log is too large")?,
        });
        self.data.extend_from_slice(&raw.data);
        Ok(())
    }

    fn finish(mut self) -> Result<FrameLog, String> {
        if self.frames.is_empty() {
            let mut message = "no CAN frames found; expected `candump -l` or Vector ASC".to_owned();
            if let Some((line, text)) = self.skipped.first {
                message += &format!("\nline {line}: {text}");
            }
            return Err(message);
        }
        // Logs merged from several channels can be slightly out of order.
        if !self.frames.is_sorted_by_key(|f| f.time_ns) {
            self.frames.sort_by_key(|f| f.time_ns);
        }
        let start = self.frames[0].time_ns;
        let span_ns = self.frames[self.frames.len() - 1]
            .time_ns
            .checked_sub(start)
            .ok_or("the times in the log are too far apart")?;
        for frame in &mut self.frames {
            frame.time_ns -= start;
        }
        Ok(self.into_log(span_ns))
    }

    fn into_log(self, span_ns: i64) -> FrameLog {
        FrameLog {
            span_ns,
            ids: ids_of(&self.frames),
            channels: self.channels,
            frames: self.frames,
            data: self.data.into(),
            skipped: self.skipped,
        }
    }
}

/// `u32::from_str_radix`, but without accepting a sign.
fn parse_digits(text: &str, radix: u32) -> Option<u32> {
    if text.starts_with('+') {
        return None;
    }
    u32::from_str_radix(text, radix).ok()
}

/// Seconds with an optional fraction, as exact nanoseconds. Can be negative:
/// some ASC files count from a trigger in the middle of the recording.
fn parse_time(text: &str) -> Option<i64> {
    let (sign, text) = match text.strip_prefix('-') {
        Some(rest) => (-1, rest),
        None => (1, text),
    };
    let (seconds, fraction) = text.split_once('.').unwrap_or((text, ""));
    let digits = |s: &str| s.bytes().all(|b| b.is_ascii_digit());
    if seconds.is_empty() || !digits(seconds) || !digits(fraction) {
        return None;
    }
    let nanos: i64 = format!("{:0<9.9}", fraction).parse().ok()?;
    let seconds: i64 = seconds.parse().ok()?;
    let time = seconds.checked_mul(1_000_000_000)?.checked_add(nanos)?;
    Some(sign * time)
}

/// Payload lengths that a CAN FD DLC can express.
fn is_fd_len(len: usize) -> bool {
    len <= 8 || matches!(len, 12 | 16 | 20 | 24 | 32 | 48 | 64)
}

/// The DLC that stands for a payload length.
fn dlc_for(len: usize) -> u8 {
    match len {
        0..=8 => len as u8,
        9..=12 => 9,
        13..=16 => 10,
        17..=20 => 11,
        21..=24 => 12,
        25..=32 => 13,
        33..=48 => 14,
        _ => 15,
    }
}

/// A DLC between 0 and 15.
fn parse_dlc(text: &str, radix: u32) -> Option<u8> {
    let value = parse_digits(text, radix).or_else(|| parse_digits(text, 16))?;
    u8::try_from(value).ok().filter(|dlc| *dlc <= 15)
}

// candump: `(1436509052.249713) can0 044#2A366C2B`

const CANDUMP_FD_BRS: u32 = 1;
const CANDUMP_FD_ESI: u32 = 2;

fn parse_candump(text: &str, log: &mut Builder) -> Result<(), String> {
    for (number, line) in text.lines().enumerate() {
        let parsed = if line.trim().is_empty() {
            Line::Other
        } else {
            candump_frame(line).map_or(Line::Unreadable, Line::Frame)
        };
        log.add(number, line, parsed)?;
    }
    Ok(())
}

fn candump_frame(line: &str) -> Option<RawFrame> {
    let mut fields = line.split_ascii_whitespace();
    let time = fields.next()?.strip_prefix('(')?.strip_suffix(')')?;
    let channel = fields.next()?.to_owned();
    let (id, payload) = fields.next()?.split_once('#')?;

    // The number of digits tells standard from extended.
    let extended = match id.len() {
        3 => false,
        8 => true,
        _ => return None,
    };
    let raw_id = parse_digits(id, 16)?;
    let error = extended && raw_id & CANDUMP_ERROR_FLAG != 0;
    // Error frames carry the error class in the ID bits.
    let id = CanId::new(raw_id & !CANDUMP_ERROR_FLAG, extended)?;

    let mut frame = RawFrame {
        time_ns: parse_time(time)?,
        channel,
        id,
        kind: if error {
            FrameKind::Error
        } else {
            FrameKind::Data
        },
        fd: false,
        brs: false,
        esi: false,
        dlc: None,
        data: Vec::new(),
    };
    if error {
        return Some(frame);
    }
    if let Some(fd) = payload.strip_prefix('#') {
        // One hex digit of flags, then the data.
        let flags = fd.chars().next()?.to_digit(16)?;
        frame.fd = true;
        frame.brs = flags & CANDUMP_FD_BRS != 0;
        frame.esi = flags & CANDUMP_FD_ESI != 0;
        frame.data = hex_bytes(&fd[1..])?;
        return is_fd_len(frame.data.len()).then_some(frame);
    }
    // After length 8, `_` introduces the raw DLC if that is above 8.
    let (payload, raw_dlc) = payload.split_once('_').unwrap_or((payload, ""));
    let raw_dlc = parse_dlc(raw_dlc, 16).filter(|dlc| *dlc > 8);
    if let Some(length) = payload.strip_prefix(['R', 'r']) {
        frame.kind = FrameKind::Remote;
        let length = parse_dlc(length, 16).filter(|dlc| *dlc <= 8);
        frame.dlc = raw_dlc.filter(|_| length == Some(8)).or(length);
        return Some(frame);
    }
    frame.data = hex_bytes(payload)?;
    frame.dlc = raw_dlc.filter(|_| frame.data.len() == MAX_CLASSIC_LEN);
    (frame.data.len() <= MAX_CLASSIC_LEN).then_some(frame)
}

fn hex_bytes(text: &str) -> Option<Vec<u8>> {
    if text.len() > 2 * MAX_FD_LEN {
        return None;
    }
    hex::decode(text).ok()
}

// Vector ASC:
//   `0.015991 1  6F8  Rx  d 8 FF 00 0C FE 00 00 00 00`
//   `0.015991 CANFD 1 Rx 300 [name] 1 0 8 8 01 .. 08 102203 133 303000 ..`
//   `0.015991 CANFD 1 300 Rx 1 0 d 8 8 01 .. 08`      (CANoe 7)

const ASC_FLAG_REMOTE: u32 = 1 << 4;
const ASC_FLAG_FD: u32 = 1 << 12;

fn parse_asc(text: &str, log: &mut Builder) -> Result<(), String> {
    let mut radix = 16;
    let mut relative = false;
    let mut now = 0i64;
    for (number, line) in text.lines().enumerate() {
        let fields: Vec<&str> = line.split_ascii_whitespace().collect();
        let Some((first, rest)) = fields.split_first() else {
            continue;
        };
        if first.eq_ignore_ascii_case("base") {
            radix = match rest.first() {
                Some(base) if base.eq_ignore_ascii_case("dec") => 10,
                _ => 16,
            };
            relative = rest.iter().any(|f| f.eq_ignore_ascii_case("relative"));
            continue;
        }
        let Some(time) = parse_time(first) else {
            continue; // header, comment or trigger block
        };
        // Relative times count from the previous event, whatever its type.
        now = if relative {
            now.saturating_add(time)
        } else {
            time
        };
        log.add(number, line, asc_event(now, rest, radix))?;
    }
    Ok(())
}

fn asc_event(time_ns: i64, fields: &[&str], radix: u32) -> Line {
    let (fd_layout, fields) = match fields {
        ["CANFD", rest @ ..] => (true, rest),
        _ => (false, fields),
    };
    let [channel, fields @ ..] = fields else {
        return Line::Other;
    };
    if parse_digits(channel, 10).is_none() {
        return Line::Other;
    }
    let mut frame = RawFrame {
        time_ns,
        channel: (*channel).to_owned(),
        id: CanId(0),
        kind: FrameKind::Data,
        fd: false,
        brs: false,
        esi: false,
        dlc: None,
        data: Vec::new(),
    };
    if fields
        .iter()
        .take(2)
        .any(|f| f.eq_ignore_ascii_case("ErrorFrame"))
    {
        frame.kind = FrameKind::Error;
        return Line::Frame(frame);
    }

    let is_direction = |f: &str| matches!(f, "Rx" | "Tx" | "TxRq");
    let (id, direction, fields, id_first) = match fields {
        [id, direction, rest @ ..] if is_direction(direction) => (id, direction, rest, true),
        [direction, id, rest @ ..] if is_direction(direction) => (id, direction, rest, false),
        _ => return Line::Other,
    };
    // A request to send is followed by a Tx line once the frame is on the bus.
    if *direction == "TxRq" {
        return Line::Other;
    }
    let Some(id) = CanId::parse_radix(id, radix) else {
        return Line::Unreadable;
    };
    frame.id = id;
    let complete = if !fd_layout {
        asc_classic(&mut frame, fields, radix)
    } else if id_first {
        asc_fd_canoe7(&mut frame, fields, radix)
    } else {
        asc_fd(&mut frame, fields, radix)
    };
    match complete {
        Some(()) => Line::Frame(frame),
        None => Line::Unreadable,
    }
}

fn asc_classic(frame: &mut RawFrame, fields: &[&str], radix: u32) -> Option<()> {
    match fields {
        ["r" | "R", rest @ ..] => {
            frame.kind = FrameKind::Remote;
            // Some versions leave the DLC out.
            frame.dlc = rest.first().and_then(|dlc| parse_dlc(dlc, radix));
        }
        ["d" | "D", dlc, data @ ..] => {
            let dlc = parse_dlc(dlc, radix)?;
            frame.data = asc_bytes(data, usize::from(dlc).min(MAX_CLASSIC_LEN), radix)?;
            frame.dlc = Some(dlc);
        }
        _ => return None,
    }
    Some(())
}

fn asc_fd_canoe7(frame: &mut RawFrame, fields: &[&str], radix: u32) -> Option<()> {
    match fields {
        [_, _, "r" | "R", rest @ ..] => {
            frame.kind = FrameKind::Remote;
            frame.dlc = rest.first().and_then(|dlc| parse_dlc(dlc, radix));
        }
        [brs, esi, "d" | "D", _dlc, len, data @ ..] => {
            frame.fd = true;
            frame.brs = *brs == "1";
            frame.esi = *esi == "1";
            frame.data = asc_bytes(data, len.parse().ok()?, radix)?;
        }
        _ => return None,
    }
    Some(())
}

fn asc_fd(frame: &mut RawFrame, fields: &[&str], radix: u32) -> Option<()> {
    // An optional message name comes before the BRS digit.
    let fields = match fields {
        ["0" | "1", ..] => fields,
        [_name, rest @ ..] => rest,
        [] => return None,
    };
    let [brs, esi, dlc, len, data @ ..] = fields else {
        return None;
    };
    let len: usize = len.parse().ok()?;
    frame.data = asc_bytes(data, len, radix)?;
    // This layout can also hold classic frames. After the data come duration,
    // length and flags; without flags it is CAN FD.
    let flags = data.get(len + 2).and_then(|f| parse_digits(f, 16));
    frame.fd = len > MAX_CLASSIC_LEN || flags.is_none_or(|f| f & ASC_FLAG_FD != 0);
    frame.brs = frame.fd && *brs == "1";
    frame.esi = frame.fd && *esi == "1";
    if !frame.fd {
        frame.dlc = parse_dlc(dlc, radix);
    }
    if !frame.fd && flags.is_some_and(|f| f & ASC_FLAG_REMOTE != 0) {
        frame.kind = FrameKind::Remote;
        frame.data.clear();
    }
    Some(())
}

fn asc_bytes(fields: &[&str], len: usize, radix: u32) -> Option<Vec<u8>> {
    if !is_fd_len(len) {
        return None;
    }
    fields
        .get(..len)?
        .iter()
        .map(|f| parse_digits(f, radix).and_then(|v| u8::try_from(v).ok()))
        .collect()
}

/// Which frames to keep: IDs or ID ranges and a channel, both optional.
#[derive(Debug)]
pub struct FrameFilter {
    ids: Vec<(CanId, CanId)>,
    channel: String,
}

impl FrameFilter {
    /// `ids` is a list such as `1A5, 200-2FF, 18FEF100x`; empty means all.
    pub fn new(ids: &str, channel: &str) -> Result<Self, String> {
        let ids = ids
            .split([',', ' ', ';'])
            .filter(|item| !item.is_empty())
            .map(|item| {
                let (from, to) = item.split_once('-').unwrap_or((item, item));
                match (CanId::parse(from), CanId::parse(to)) {
                    (Some(a), Some(b)) if a <= b && a.is_extended() == b.is_extended() => {
                        Ok((a, b))
                    }
                    _ => Err(format!(
                        "\"{item}\" is not an ID or range; examples: 1A5, 200-2FF, 18FEF100x"
                    )),
                }
            })
            .collect::<Result<_, _>>()?;
        Ok(Self {
            ids,
            channel: channel.trim().to_owned(),
        })
    }

    pub fn apply(&self, log: &FrameLog) -> Result<FrameLog, String> {
        let channel = match self.channel.as_str() {
            "" => None,
            name => match log.channels.iter().position(|c| c == name) {
                Some(index) => Some(index),
                None => {
                    return Err(format!(
                        "no channel \"{name}\"; the log has {}",
                        log.channels.join(", ")
                    ))
                }
            },
        };
        Ok(log.filtered(|frame| {
            let id_matches = self.ids.is_empty()
                || (frame.kind != FrameKind::Error
                    && self.ids.iter().any(|(a, b)| (*a..=*b).contains(&frame.id)));
            id_matches && channel.is_none_or(|c| c == usize::from(frame.channel))
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frames(text: &str) -> Vec<(String, FrameKind, bool, bool, Vec<u8>)> {
        let log = parse(text.as_bytes()).unwrap();
        assert_eq!(log.skipped, Skipped::default());
        log.frames
            .iter()
            .map(|f| {
                let data = log.payload(f).to_vec();
                (f.id.to_string(), f.kind, f.fd, f.brs, data)
            })
            .collect()
    }

    #[test]
    fn reads_candump() {
        let log = "\
(1436509052.249713) can0 044#2A36
(1436509052.449713) can1 18FEF100#0102030405060708 R
(1436509052.449714) can0 123##1AABB
(1436509052.449715) can0 123#R4
(1436509052.449716) can0 20000088#0000000000000000
(1436509052.449717) can0 123#1122334455667788_E
";
        use FrameKind::*;
        assert_eq!(
            frames(log),
            [
                ("044".into(), Data, false, false, vec![0x2A, 0x36]),
                (
                    "18FEF100x".into(),
                    Data,
                    false,
                    false,
                    vec![1, 2, 3, 4, 5, 6, 7, 8]
                ),
                ("123".into(), Data, true, true, vec![0xAA, 0xBB]),
                ("123".into(), Remote, false, false, vec![]),
                ("00000088x".into(), Error, false, false, vec![]),
                (
                    "123".into(),
                    Data,
                    false,
                    false,
                    vec![0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88]
                ),
            ]
        );
        let log = parse(log.as_bytes()).unwrap();
        assert_eq!(log.channels, ["can0", "can1"]);
        assert_eq!(log.frames[1].time_ns, 200_000_000, "exact, from the start");
        assert_eq!(log.span_ns, 200_004_000);
    }

    #[test]
    fn reads_asc() {
        let log = "\
date Mon Sep 30 15:06:13.191 2017
base hex  timestamps absolute
internal events logged
Begin Triggerblock Mon Sep 30 15:06:13.191 2017
   0.000000 Start of measurement
   0.015991 CAN 1 Status:chip status error passive - TxErr: 132 RxErr: 0
   0.015992 1  Statistic: D 0 R 0 XD 0 XR 0 E 0 O 0 B 0.00%
   1.000000 1  6F8             Rx   d 3 FF 00 0C  Length = 239910 BitCount = 124 ID = 1784
   1.100000 1  6F9             TxRq d 1 01
   1.200000 2  18EBFF00x       Tx   d 1 A0
   1.300000 1  64              Rx   r
   1.400000 1  ErrorFrame
   2.000000 CANFD   1 Rx        300  Some_Name  1 0 8 8 01 02 03 04 05 06 07 08  102203 133 303000 e0006659
   2.100000 CANFD   1 Rx        301  0 0 1 1 07  102203 133 200000 e0006659
   2.200000 CANFD   1 302 Rx 1 0 d 9 12 01 02 03 04 05 06 07 08 09 0a 0b 0c
End TriggerBlock
";
        use FrameKind::*;
        assert_eq!(
            frames(log),
            [
                ("6F8".into(), Data, false, false, vec![0xFF, 0, 0x0C]),
                ("18EBFF00x".into(), Data, false, false, vec![0xA0]),
                ("064".into(), Remote, false, false, vec![]),
                ("000".into(), Error, false, false, vec![]),
                ("300".into(), Data, true, true, vec![1, 2, 3, 4, 5, 6, 7, 8]),
                ("301".into(), Data, false, false, vec![7]),
                ("302".into(), Data, true, true, (1..=12).collect()),
            ]
        );
    }

    #[test]
    fn keeps_the_recorded_dlc() {
        let dlcs = |text: &str| -> Vec<u8> {
            let log = parse(text.as_bytes()).unwrap();
            assert_eq!(log.skipped, Skipped::default());
            log.frames.iter().map(|f| f.dlc).collect()
        };
        let candump = "\
(1.0) can0 123#R
(1.1) can0 123#R4
(1.2) can0 123#R8_E
(1.3) can0 123#1122334455667788_F
(1.4) can0 123#1122
(1.5) can0 123##0112233445566778899AABBCC";
        assert_eq!(dlcs(candump), [0, 4, 14, 15, 2, 9]);
        let asc = "\
1.0 1 123 Rx r
1.1 1 123 Rx r 4 Length = 0 BitCount = 0
1.2 1 123 Rx d F 11 22 33 44 55 66 77 88
1.3 CANFD 1 Rx 123 0 0 5 0 0 0 10
1.4 CANFD 1 123 Rx 0 0 r 6
1.5 CANFD 1 Rx 123 1 0 a 16 1 2 3 4 5 6 7 8 9 a b c d e f 10";
        assert_eq!(dlcs(asc), [0, 4, 15, 5, 6, 10]);
    }

    #[test]
    fn a_damaged_first_line_does_not_hide_the_format() {
        let candump = "1.0) can0 123#01\n(2.0) can0 123#02";
        let log = parse(candump.as_bytes()).unwrap();
        assert_eq!((log.frames.len(), log.skipped.count), (1, 1));

        let cut_off = "2.0 can0 123#01\n(3.0) can0 123#02";
        let log = parse(cut_off.as_bytes()).unwrap();
        assert_eq!((log.frames.len(), log.skipped.count), (1, 1));

        let asc = "(damaged\n0.5 1 123 Rx d 1 01";
        assert_eq!(parse(asc.as_bytes()).unwrap().frames.len(), 1);
    }

    #[test]
    fn asc_times_can_be_negative() {
        let asc = "\
-1.25 1 123 Rx d 1 01
-0.5 1 123 Rx d 1 02
0.0 1 123 Rx d 1 03
1.0 1 123 Rx d 1 04";
        let log = parse(asc.as_bytes()).unwrap();
        let ms: Vec<i64> = log.frames.iter().map(|f| f.time_ns / 1_000_000).collect();
        assert_eq!(ms, [0, 750, 1250, 2250]);
        assert_eq!(log.span_ns, 2_250_000_000);

        let too_far = "-9000000000.0 1 123 Rx d 1 01\n9000000000.0 1 123 Rx d 1 02";
        assert!(parse(too_far.as_bytes()).is_err());
    }

    #[test]
    fn asc_decimal_base_and_relative_time() {
        let log = "base dec  timestamps relative\n\
                   0.5 1 100 Rx d 1 255\n\
                   0.5 Start of something\n\
                   0.5 1 256x Rx d 1 16\n";
        let log = parse(log.as_bytes()).unwrap();
        assert_eq!(log.frames[0].id, CanId::new(100, false).unwrap());
        assert_eq!(log.payload(&log.frames[0]), [255]);
        assert_eq!(log.frames[1].id, CanId::new(256, true).unwrap());
        assert_eq!(log.frames[1].time_ns, 1_000_000_000);
    }

    #[test]
    fn unreadable_lines_are_counted_not_fatal() {
        let log = "\
(1.0) can0 123#01
(1.1) can0 123#0
(1.2) can0 FFF#00
(1.3) can0 123##0112233445566778899
(x) can0 123#00
(1.5) can0 123#02";
        let log = parse(log.as_bytes()).unwrap();
        assert_eq!(log.frames.len(), 2);
        assert_eq!(log.skipped.count, 4);
        assert_eq!(log.skipped.first, Some((2, "(1.1) can0 123#0".into())));
    }

    #[test]
    fn hopeless_files_are_errors() {
        assert!(parse(b"").is_err());
        assert!(parse(b"just some text\n").is_err());
        assert!(parse(b"(1.0) can0 nonsense").is_err());
        assert!(parse(&[0xFF, 0x00, 0x80, b'\n']).is_err());
        assert!(parse("(1.0) can0 123##é".as_bytes()).is_err());
        assert!(parse(b"(99999999999999999999.0) can0 123#00").is_err());
    }

    #[test]
    fn out_of_order_frames_are_sorted() {
        let log = parse(b"(2.0) can0 001#01\n(1.0) can1 002#02").unwrap();
        assert_eq!(log.frames[0].time_ns, 0);
        assert_eq!(log.payload(&log.frames[0]), [2]);
        assert_eq!(log.span_ns, 1_000_000_000);
    }

    #[test]
    fn filters_ids_and_channels() {
        let log = parse(
            b"(1.0) can0 100#\n(2.0) can1 1FF#\n(3.0) can0 200#\n(4.0) can0 00000100#\n(5.0) can0 20000001#",
        )
        .unwrap();
        let count = |ids: &str, channel: &str| {
            let filtered = FrameFilter::new(ids, channel).unwrap().apply(&log).unwrap();
            assert_eq!(filtered.span_ns, log.span_ns);
            filtered.frames.len()
        };
        assert_eq!(count("", ""), 5);
        assert_eq!(count("100-1ff", ""), 2);
        assert_eq!(count("100, 200", ""), 2);
        assert_eq!(count("100x", ""), 1);
        assert_eq!(count("100-1FF", "can1"), 1);
        assert!(FrameFilter::new("1G", "").is_err());
        assert!(FrameFilter::new("200-100", "").is_err());
        assert!(FrameFilter::new("100-200x", "").is_err());
        let missing = FrameFilter::new("", "can9").unwrap();
        assert!(missing.apply(&log).unwrap_err().contains("can0, can1"));
    }
}
