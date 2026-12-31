// What was read from a waveform: the frames that passed every check, and what
// went wrong with the others.

use std::collections::BTreeMap;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use super::{scaled, Waveform};
use crate::can::log::{CanId, FrameLog};
use crate::can::receive;
use crate::table::Table;

/// The kind of bus. Bit rates are in bit/s. Variant names are part of the save
/// format.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum Interface {
    ClassicCan { bit_rate: u32 },
}

impl Default for Interface {
    fn default() -> Self {
        Interface::ClassicCan { bit_rate: 500_000 }
    }
}

impl Interface {
    /// Every interface with its usual bit rate.
    pub const ALL: [Interface; 1] = [Interface::ClassicCan { bit_rate: 500_000 }];

    pub fn title(self) -> &'static str {
        match self {
            Interface::ClassicCan { .. } => "Classic CAN",
        }
    }
}

/// How to read a waveform.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Reading {
    pub interface: Interface,
    /// Where in a bit its value is taken, in percent.
    pub sample_point: u32,
    /// Swaps the two wires.
    pub invert: bool,
}

impl Default for Reading {
    fn default() -> Self {
        Self {
            interface: Interface::default(),
            sample_point: 80,
            invert: false,
        }
    }
}

impl Reading {
    pub fn read(self, waveform: &Waveform) -> Result<Reception, String> {
        match self.interface {
            Interface::ClassicCan { bit_rate } => {
                receive::read(waveform, bit_rate, self.sample_point, self.invert)
            }
        }
    }
}

/// Why a frame could not be read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failure {
    /// An error flag overwrote the rest of the frame.
    CutOff,
    /// More equal bits in a row than allowed.
    Stuffing,
    /// A bit with a fixed value had the other one.
    Format,
    Crc,
    /// The capture ends within the frame.
    CaptureEnd,
    /// A CAN FD frame, which this interface does not read.
    CanFd,
}

/// Something on the bus that started like a frame.
#[derive(Clone, Debug, PartialEq)]
pub struct Attempt {
    /// In capture time.
    pub start_s: f64,
    /// As far as it could be read. Not backed by a checksum if the frame failed.
    pub id: Option<CanId>,
    /// `Ok` if the frame passed every check and is part of the frames.
    pub outcome: Result<(), Failure>,
    /// Known only for frames that passed.
    pub acknowledged: Option<bool>,
    /// A node on the bus rejected the frame.
    pub error_flag: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Reception {
    /// Such as `Classic CAN, 500 kbit/s`.
    pub title: String,
    /// Ordered by time.
    pub attempts: Vec<Attempt>,
    pub frames: Arc<FrameLog>,
    /// What to check if little could be read.
    pub hint: Option<String>,
}

#[derive(Default)]
struct Counts {
    seen: usize,
    intact: usize,
    cut_off: usize,
    stuffing: usize,
    format: usize,
    crc: usize,
    error_flag: usize,
    no_ack: usize,
    first_damage_s: Option<f64>,
}

impl Counts {
    fn add(&mut self, attempt: &Attempt) {
        self.seen += 1;
        match attempt.outcome {
            Ok(()) => self.intact += 1,
            Err(Failure::CutOff) => self.cut_off += 1,
            Err(Failure::Stuffing) => self.stuffing += 1,
            Err(Failure::Format) => self.format += 1,
            Err(Failure::Crc) => self.crc += 1,
            Err(Failure::CaptureEnd | Failure::CanFd) => {}
        }
        self.error_flag += usize::from(attempt.error_flag);
        self.no_ack += usize::from(attempt.acknowledged == Some(false));
        if attempt.outcome.is_err() {
            self.first_damage_s.get_or_insert(attempt.start_s);
        }
    }

    fn row(&self, id: String) -> Vec<String> {
        let first = self.first_damage_s.map(|s| format!("{:.4}", s * 1e3));
        let reasons = [
            self.cut_off,
            self.stuffing,
            self.format,
            self.crc,
            self.error_flag,
            self.no_ack,
        ];
        [id, self.seen.to_string(), self.intact.to_string()]
            .into_iter()
            .chain([first.unwrap_or_default()])
            .chain(reasons.iter().map(usize::to_string))
            .collect()
    }
}

impl Reception {
    fn count(&self, failure: Failure) -> usize {
        let failed = |a: &&Attempt| a.outcome == Err(failure);
        self.attempts.iter().filter(failed).count()
    }

    fn lines(&self) -> Vec<String> {
        let (fd, unfinished) = (self.count(Failure::CanFd), self.count(Failure::CaptureEnd));
        let intact = self.frames.frames.len();
        let damaged = self.attempts.len() - intact - fd - unfinished;
        let mut lines = vec![
            self.title.clone(),
            format!("Frames: {intact} intact, {damaged} damaged"),
        ];
        if unfinished > 0 {
            lines.push("The capture ends within a frame.".to_owned());
        }
        if fd > 0 {
            lines.push(format!(
                "{fd} frames look like CAN FD, which cannot be read yet"
            ));
        }
        lines.extend(self.hint.clone());
        lines
    }

    pub fn summary(&self) -> String {
        self.lines().join("\n")
    }

    /// Counts per ID of what was seen and what went wrong.
    pub fn report(&self) -> Table {
        let mut summary = self.lines();
        // An ID counts as real once a checksum has confirmed it.
        let mut rows: BTreeMap<(bool, CanId), Counts> = BTreeMap::new();
        let mut unread = Counts::default();
        for attempt in &self.attempts {
            if matches!(attempt.outcome, Err(Failure::CaptureEnd | Failure::CanFd)) {
                continue;
            }
            match attempt.id {
                Some(id) => {
                    let unconfirmed = !self.frames.contains(id);
                    rows.entry((unconfirmed, id)).or_default().add(attempt);
                }
                None => unread.add(attempt),
            }
        }
        if rows.keys().any(|(unconfirmed, _)| *unconfirmed) {
            summary.push("IDs marked ? come from damaged frames and can be wrong.".to_owned());
        }
        let mut rows: Vec<_> = rows
            .into_iter()
            .map(|((unconfirmed, id), counts)| {
                let mark = if unconfirmed { " ?" } else { "" };
                counts.row(format!("{id}{mark}"))
            })
            .collect();
        if unread.seen > 0 {
            rows.push(unread.row("not readable".to_owned()));
        }
        Table {
            summary,
            columns: vec![
                "ID",
                "Seen",
                "Intact",
                "First damage [ms]",
                "Cut off",
                "Stuffing",
                "Format",
                "CRC",
                "Error flag",
                "No ACK",
            ],
            rows,
        }
    }
}

pub fn rate_text(bit_rate: u32) -> String {
    scaled(f64::from(bit_rate), "bit/s")
}
