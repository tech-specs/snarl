// Signal definitions from DBC files, and decoding of payloads.
//
// The can-dbc crate reads the file; this module resolves what decoding needs
// (number formats, multiplexing) and extracts the values.

use std::collections::BTreeSet;

use can_dbc::{
    AttributeValue, ByteOrder, Dbc, MessageId, MultiplexIndicator, SignalExtendedValueType,
    ValueType,
};

use super::log::{CanId, FrameKind, FrameLog};
use crate::signal::Series;

#[derive(Clone, Debug, PartialEq)]
pub struct Database {
    /// Ordered by name.
    pub messages: Vec<Message>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Message {
    pub id: CanId,
    pub name: String,
    pub sender: Option<String>,
    pub signals: Vec<Signal>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Signal {
    pub name: String,
    pub unit: String,
    start: usize,
    size: usize,
    big_endian: bool,
    number: Number,
    factor: f64,
    offset: f64,
    mux: Option<Mux>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Number {
    Unsigned,
    Signed,
    Float32,
    Float64,
}

/// The signal is only present while the selector has one of these values.
#[derive(Clone, Debug, PartialEq)]
struct Mux {
    /// Index into [`Message::signals`]; `None` if the file names no such signal.
    selector: Option<usize>,
    values: Vec<(u64, u64)>,
}

impl Database {
    pub fn parse(bytes: &[u8]) -> Result<Self, String> {
        // DBC files are usually Windows-1252. For letters, degree and micro
        // signs that is the same as Latin-1, where each byte is the character.
        let text = match std::str::from_utf8(bytes) {
            Ok(text) => text.trim_start_matches('\u{feff}').to_owned(),
            Err(_) => bytes.iter().map(|b| char::from(*b)).collect(),
        };
        let dbc: Dbc = text
            .parse()
            .map_err(|e| format!("not a valid DBC file: {e}"))?;
        let mut messages: Vec<Message> = dbc
            .messages
            .iter()
            .filter_map(|message| resolve(&dbc, message))
            .collect();
        if messages.is_empty() {
            return Err("the DBC file defines no messages".to_owned());
        }
        messages.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(Self { messages })
    }

    pub fn message(&self, name: &str) -> Option<&Message> {
        self.messages.iter().find(|m| m.name == name)
    }

    pub fn by_id(&self, id: CanId) -> Option<&Message> {
        self.messages.iter().find(|m| m.id == id)
    }

    pub fn summary(&self) -> String {
        let signals: usize = self.messages.iter().map(|m| m.signals.len()).sum();
        format!("{} messages, {signals} signals", self.messages.len())
    }

    /// Values of one signal in every matching frame.
    pub fn decode(&self, log: &FrameLog, message: &str, signal: &str) -> Result<Series, String> {
        let message = self
            .message(message)
            .ok_or_else(|| format!("the DBC file has no message {message}"))?;
        let signal = message
            .signal(signal)
            .ok_or_else(|| format!("{} has no signal {signal}", message.name))?;
        signal.check()?;

        let mut points = Vec::new();
        let mut dropped = 0;
        let frames = || {
            log.frames
                .iter()
                .filter(|f| f.kind == FrameKind::Data && f.id == message.id)
        };
        // The same ID on two buses can be two different things.
        let channels: BTreeSet<u16> = frames().map(|f| f.channel).collect();
        if channels.len() > 1 {
            let names: Vec<&str> = channels
                .iter()
                .map(|c| log.channels[usize::from(*c)].as_str())
                .collect();
            return Err(format!(
                "{} is on several channels ({}); choose one with a Filter Frames node",
                message.name,
                names.join(", ")
            ));
        }
        for frame in frames() {
            let payload = log.payload(frame);
            let value = match message.is_present(signal, payload) {
                Some(true) => signal.value(payload),
                Some(false) => continue, // another multiplexed page
                None => None,
            };
            match value {
                Some(value) => points.push([frame.time_ns as f64 / 1e9, value]),
                None => dropped += 1,
            }
        }
        if points.is_empty() && dropped == 0 {
            return Err(if log.contains(message.id) {
                format!("{} never occurs in this log", signal.name)
            } else {
                format!("{} ({}) is not in this log", message.name, message.id)
            });
        }
        Ok(Series::new(
            signal.name.clone(),
            signal.unit.clone(),
            points,
            dropped,
        ))
    }
}

fn resolve(dbc: &Dbc, message: &can_dbc::Message) -> Option<Message> {
    let id = match message.id {
        MessageId::Standard(id) => CanId::new(id.into(), false),
        MessageId::Extended(id) => CanId::new(id, true),
        MessageId::IndependentSignals => None, // not on the bus
    }?;
    let position =
        |wanted: &dyn Fn(&can_dbc::Signal) -> bool| message.signals.iter().position(wanted);
    let switch = position(&|s| s.multiplexer_indicator == MultiplexIndicator::Multiplexor);
    let signals = message
        .signals
        .iter()
        .map(|signal| {
            // Extended multiplexing names the selector and allows ranges.
            let extended = dbc
                .extended_multiplex
                .iter()
                .find(|m| m.message_id == message.id && m.signal_name == signal.name);
            let mux = match (extended, signal.multiplexer_indicator) {
                (Some(extended), _) => Some(Mux {
                    selector: position(&|s| s.name == extended.multiplexor_signal_name),
                    values: extended
                        .mappings
                        .iter()
                        .map(|m| (m.min_value, m.max_value))
                        .collect(),
                }),
                (
                    None,
                    MultiplexIndicator::MultiplexedSignal(value)
                    | MultiplexIndicator::MultiplexorAndMultiplexedSignal(value),
                ) => Some(Mux {
                    selector: switch,
                    values: vec![(value, value)],
                }),
                (None, MultiplexIndicator::Plain | MultiplexIndicator::Multiplexor) => None,
            };
            let number = match dbc.extended_value_type_for_signal(message.id, &signal.name) {
                Some(SignalExtendedValueType::IEEEfloat32Bit) => Number::Float32,
                Some(SignalExtendedValueType::IEEEdouble64bit) => Number::Float64,
                Some(SignalExtendedValueType::SignedOrUnsignedInteger) | None => {
                    match signal.value_type {
                        ValueType::Signed => Number::Signed,
                        ValueType::Unsigned => Number::Unsigned,
                    }
                }
            };
            Signal {
                name: long_signal_name(dbc, message.id, &signal.name),
                unit: signal.unit.clone(),
                // Out-of-range numbers only make the signal undecodable.
                start: usize::try_from(signal.start_bit).unwrap_or(usize::MAX),
                size: usize::try_from(signal.size).unwrap_or(usize::MAX),
                big_endian: signal.byte_order == ByteOrder::BigEndian,
                number,
                factor: signal.factor,
                offset: signal.offset,
                mux,
            }
        })
        .collect();
    Some(Message {
        id,
        name: long_message_name(dbc, message),
        sender: message.transmitter.clone(),
        signals,
    })
}

// Names in definitions are limited to 32 characters. The full form of a longer
// name is in an attribute.

fn long_message_name(dbc: &Dbc, message: &can_dbc::Message) -> String {
    dbc.attribute_values_message
        .iter()
        .find(|a| a.name == "SystemMessageLongSymbol" && a.message_id == message.id)
        .and_then(|a| non_empty(&a.value))
        .unwrap_or_else(|| message.name.clone())
}

fn long_signal_name(dbc: &Dbc, message: MessageId, signal: &str) -> String {
    dbc.attribute_values_signal
        .iter()
        .find(|a| {
            a.name == "SystemSignalLongSymbol" && a.message_id == message && a.signal_name == signal
        })
        .and_then(|a| non_empty(&a.value))
        .unwrap_or_else(|| signal.to_owned())
}

fn non_empty(value: &AttributeValue) -> Option<String> {
    match value {
        AttributeValue::String(name) if !name.is_empty() => Some(name.clone()),
        _ => None,
    }
}

impl Message {
    pub fn signal(&self, name: &str) -> Option<&Signal> {
        self.signals.iter().find(|s| s.name == name)
    }

    /// Whether the payload carries `signal`, following nested multiplexing.
    /// `None` if the payload is too short to tell.
    fn is_present(&self, signal: &Signal, payload: &[u8]) -> Option<bool> {
        let mut signal = signal;
        // Each step goes to a selector; more steps than signals means a loop.
        for _ in 0..=self.signals.len() {
            let Some(mux) = &signal.mux else {
                return Some(true);
            };
            let selector = self.signals.get(mux.selector?)?;
            let value = selector.raw(payload)?;
            if !mux.values.iter().any(|(a, b)| (*a..=*b).contains(&value)) {
                return Some(false);
            }
            signal = selector;
        }
        None
    }

    /// Number of payload bits that some signal uses, in a payload of `len` bytes.
    pub fn used_bits(&self, len: usize) -> usize {
        (0..len * 8)
            .filter(|bit| self.signals.iter().any(|s| s.covers(*bit)))
            .count()
    }
}

impl Signal {
    fn check(&self) -> Result<(), String> {
        let fits = match self.number {
            Number::Float32 => self.size == 32,
            Number::Float64 => self.size == 64,
            Number::Signed | Number::Unsigned => (1..=64).contains(&self.size),
        };
        // 512 bits is the largest CAN FD payload.
        if fits && self.start < 512 {
            Ok(())
        } else {
            Err(format!("{} has an unsupported size or position", self.name))
        }
    }

    /// Payload bit numbers, most significant first. Bit `n` is bit `n % 8` of
    /// byte `n / 8`, counting from the least significant.
    fn bits(&self) -> impl Iterator<Item = usize> {
        // Little endian counts up from the least significant bit. Big endian
        // starts at the most significant bit, goes down within a byte and
        // continues at the top of the next byte.
        let (start, size, big_endian) = (self.start, self.size, self.big_endian);
        let first = start / 8 * 8 + (7 - start % 8);
        (0..size).map(move |i| {
            if big_endian {
                let position = first + i;
                position / 8 * 8 + (7 - position % 8)
            } else {
                start + size - 1 - i
            }
        })
    }

    /// Whether the signal uses a payload bit. Also for signals that are too wide
    /// to decode, because they still take up space.
    fn covers(&self, bit: usize) -> bool {
        // Big endian signals are contiguous if bytes are read from the top.
        let from_top = |bit: usize| bit / 8 * 8 + (7 - bit % 8);
        let (first, bit) = if self.big_endian {
            (from_top(self.start), from_top(bit))
        } else {
            (self.start, bit)
        };
        (first..first.saturating_add(self.size)).contains(&bit)
    }

    /// The unscaled bits, or `None` if the payload is too short.
    fn raw(&self, payload: &[u8]) -> Option<u64> {
        self.check().ok()?;
        self.bits().try_fold(0u64, |raw, bit| {
            let byte = payload.get(bit / 8)?;
            Some(raw << 1 | u64::from(byte >> (bit % 8) & 1))
        })
    }

    /// The physical value, or `None` if it is missing or not a finite number.
    fn value(&self, payload: &[u8]) -> Option<f64> {
        let raw = self.raw(payload)?;
        let number = match self.number {
            Number::Unsigned => raw as f64,
            Number::Signed => {
                let unused = 64 - self.size;
                ((raw << unused) as i64 >> unused) as f64
            }
            Number::Float32 => f64::from(f32::from_bits(raw as u32)),
            Number::Float64 => f64::from_bits(raw),
        };
        let value = number * self.factor + self.offset;
        value.is_finite().then_some(value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::can::log;

    const DBC: &str = r#"VERSION ""

NS_ :

BS_:

BU_: ECU1 ECU2

BO_ 256 Engine: 8 ECU1
 SG_ Speed : 0|16@1+ (0.1,-10) [0|0] "km/h" ECU2
 SG_ Temp : 23|8@0- (1,0) [0|0] "" ECU2
 SG_ Torque : 27|12@0+ (1,0) [0|0] "Nm" ECU2

BO_ 2566844672 Mixed: 8 ECU2
 SG_ Page M : 0|8@1+ (1,0) [0|0] "" ECU1
 SG_ A m1 : 8|8@1+ (1,0) [0|0] "" ECU1
 SG_ B m2 : 8|8@1+ (1,0) [0|0] "" ECU1
 SG_ Ratio : 32|32@1- (1,0) [0|0] "" ECU1

SIG_VALTYPE_ 2566844672 Ratio : 1;
"#;

    fn values(message: &str, signal: &str, log_text: &str) -> Result<(Vec<f64>, usize), String> {
        let log = log::parse(log_text.as_bytes()).unwrap();
        let series = Database::parse(DBC.as_bytes())
            .unwrap()
            .decode(&log, message, signal)?;
        Ok((series.points.iter().map(|p| p[1]).collect(), series.dropped))
    }

    #[test]
    fn decodes_both_byte_orders_and_signs() {
        // Speed 0x0102 little endian; Temp 0xFE; Torque 0xABC big endian.
        let log = "(1.0) can0 100#0201FE0ABC000000";
        let one = |signal| values("Engine", signal, log).unwrap().0[0];
        assert!((one("Speed") - 15.8).abs() < 1e-12);
        assert_eq!(one("Temp"), -2.0);
        assert_eq!(one("Torque"), f64::from(0xABC));
    }

    #[test]
    fn decodes_multiplexed_and_float_signals() {
        let log = "(1.0) can0 18FEF100#010A000000002040\n(2.0) can0 18FEF100#020B00000000C07F";
        assert_eq!(values("Mixed", "A", log), Ok((vec![10.0], 0)));
        assert_eq!(values("Mixed", "B", log), Ok((vec![11.0], 0)));
        // 2.5, then NaN.
        assert_eq!(values("Mixed", "Ratio", log), Ok((vec![2.5], 1)));
    }

    #[test]
    fn short_frames_and_missing_messages_are_reported() {
        let log = "(1.0) can0 100#01\n(2.0) can0 100#0201";
        assert_eq!(values("Engine", "Speed", log).unwrap().1, 1);
        assert!(values("Mixed", "A", log).unwrap_err().contains("not in"));
        assert!(values("Engine", "Nope", log).is_err());
        assert!(values("Nope", "Speed", log).is_err());
        // Same number, but a standard ID.
        assert!(values("Mixed", "A", "(1.0) can0 100#01").is_err());
    }

    #[test]
    fn channels_are_not_mixed_into_one_signal() {
        let log = "(1.0) can0 100#0201\n(2.0) can1 100#0301\n(3.0) can1 18FEF100#010A";
        let error = values("Engine", "Speed", log).unwrap_err();
        assert!(error.contains("can0, can1"), "{error}");
        // Other messages on a second channel do no harm.
        assert_eq!(values("Mixed", "A", log), Ok((vec![10.0], 0)));
    }

    #[test]
    fn long_names_replace_the_shortened_ones() {
        let text = format!(
            "{DBC}BA_DEF_ BO_ \"SystemMessageLongSymbol\" STRING ;\n\
             BA_DEF_ SG_ \"SystemSignalLongSymbol\" STRING ;\n\
             BA_ \"SystemMessageLongSymbol\" BO_ 2566844672 \"MixedLong\";\n\
             BA_ \"SystemSignalLongSymbol\" SG_ 2566844672 Page \"PageLong\";\n"
        );
        let database = Database::parse(text.as_bytes()).unwrap();
        let log = log::parse(b"(1.0) can0 18FEF100#010A").unwrap();
        // The selector was renamed too, and still selects.
        assert!(database.decode(&log, "MixedLong", "PageLong").is_ok());
        let a = database.decode(&log, "MixedLong", "A").unwrap();
        assert_eq!(a.points, [[0.0, 10.0]]);
        assert!(database.decode(&log, "MixedLong", "B").is_err());
    }

    #[test]
    fn counts_used_bits_once() {
        let database = Database::parse(DBC.as_bytes()).unwrap();
        assert_eq!(database.message("Engine").unwrap().used_bits(8), 36);
        // A and B share their bits.
        assert_eq!(database.message("Mixed").unwrap().used_bits(8), 48);
        assert_eq!(database.message("Mixed").unwrap().used_bits(1), 8);
    }

    #[test]
    fn counts_bits_of_signals_too_wide_to_decode() {
        let used = |signal: &str| {
            let text = DBC.replace("0|16@1+", signal);
            let database = Database::parse(text.as_bytes()).unwrap();
            database.message("Engine").unwrap().used_bits(64)
        };
        // Torque and Temp are before bit 40.
        assert_eq!(used("40|376@1+"), 20 + 376);
        assert_eq!(used("47|376@0+"), 20 + 376);
        assert_eq!(used("40|18446744073709551615@1+"), 20 + 512 - 40);
    }

    #[test]
    fn reads_latin1_and_rejects_other_files() {
        let latin1: Vec<u8> = DBC
            .replace("km/h", "\u{b0}C")
            .chars()
            .map(|c| c as u8)
            .collect();
        let database = Database::parse(&latin1).unwrap();
        let engine = database.message("Engine").unwrap();
        assert_eq!(engine.signal("Speed").unwrap().unit, "°C");
        assert!(Database::parse(b"hello").is_err());
        assert!(Database::parse(b"").is_err());
    }

    #[test]
    fn absurd_signal_sizes_do_not_panic() {
        let text = DBC
            .replace("0|16@1+", "18446744073709551615|64@1+")
            .replace("23|8@0-", "7|0@0-");
        let database = Database::parse(text.as_bytes()).unwrap();
        let log = log::parse(b"(1.0) can0 100#0201FE0ABC000000").unwrap();
        assert!(database.decode(&log, "Engine", "Speed").is_err());
        assert!(database.decode(&log, "Engine", "Temp").is_err());
        assert_eq!(database.message("Engine").unwrap().used_bits(8), 12);
    }
}
