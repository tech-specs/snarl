// Core node and value model.
//
// Hashing via sha2 (RustCrypto). Base64 via the base64 crate.
// Serialization derives from serde.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use base64::{engine::general_purpose::STANDARD, Engine};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::can::bus::{self, BitRates};
use crate::can::dbc::Database;
use crate::can::log::{self, FrameFilter, FrameLog};
use crate::can::packing;
use crate::io::{self, MAX_DATA_FILE_BYTES};
use crate::j1939;
use crate::signal::{Series, Smoothing};
use crate::table::{series_csv, Table};
use crate::uart::{self, UartOptions};
use crate::wave::csv::Capture;
use crate::wave::reception::{Reading, Reception};
use crate::wave::{Trace, Waveform};

/// Stable node identity, owned by the application.
///
/// `egui_snarl::NodeId` is a slot index that gets reused after removal, so it
/// must never be stored in history, results or files.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct NodeKey(pub u64);

/// Connection from an output port to an input port.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct Wire {
    pub from: NodeKey,
    pub output: usize,
    pub to: NodeKey,
    pub input: usize,
}

/// Result of a node. Large data is shared, so passing it on costs nothing.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Text(String),
    Bytes(Vec<u8>),
    Hash(String), // hex-encoded
    Frames(Arc<FrameLog>),
    Dbc(Arc<Database>),
    Signal(Arc<Series>),
    Waveform(Arc<Waveform>),
    Reception(Arc<Reception>),
    // Shown on the node; no port carries these.
    Table(Arc<Table>),
    /// One entry per input, so a signal keeps its color when others come and go.
    Plot(Vec<Option<Arc<Series>>>),
}

impl Value {
    /// Text view; must stay in step with [`PortType::accepts`].
    pub fn as_text(&self) -> Option<&str> {
        match self {
            Value::Text(s) | Value::Hash(s) => Some(s),
            _ => None,
        }
    }

    /// Byte view; must stay in step with [`PortType::accepts`].
    pub fn as_bytes(&self) -> Option<&[u8]> {
        match self {
            Value::Bytes(b) => Some(b),
            Value::Text(s) => Some(s.as_bytes()),
            _ => None,
        }
    }

    /// CSV form, for results that have one.
    pub fn to_csv(&self) -> Option<String> {
        match self {
            Value::Signal(series) => Some(series_csv(series)),
            Value::Table(table) => Some(table.to_csv()),
            _ => None,
        }
    }

    /// Bounded display form, so large values stay cheap to draw. Bytes are hex.
    pub fn preview(&self, max_chars: usize) -> String {
        let clip = |s: &str| {
            (
                s.chars().take(max_chars).collect::<String>(),
                s.chars().nth(max_chars).is_some(),
            )
        };
        let (mut out, truncated) = match self {
            Value::Text(s) | Value::Hash(s) => clip(s),
            // Already short, and cutting them would hide warnings.
            Value::Frames(log) => (log.summary(), false),
            Value::Dbc(database) => (database.summary(), false),
            Value::Signal(series) => (series.summary(), false),
            Value::Waveform(waveform) => (waveform.summary(), false),
            Value::Reception(reception) => (reception.summary(), false),
            Value::Table(table) => (table.summary.join("\n"), false),
            Value::Plot(signals) => (
                format!("{} signals", signals.iter().flatten().count()),
                false,
            ),
            Value::Bytes(b) => {
                let shown = b.len().min(max_chars / 2);
                (hex::encode(&b[..shown]), shown < b.len())
            }
        };
        if truncated {
            out.push('…');
        }
        out
    }
}

/// Port type for connection validation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PortType {
    Text,
    Bytes,
    Hash,
    Frames,
    Dbc,
    Signal,
    Waveform,
    Reception,
    /// Input-only: accepts every type.
    Any,
}

impl PortType {
    pub fn label(self) -> &'static str {
        match self {
            PortType::Text => "Text",
            PortType::Bytes => "Bytes",
            PortType::Hash => "Hash",
            PortType::Frames => "Frames",
            PortType::Dbc => "DBC",
            PortType::Signal => "Signal",
            PortType::Waveform => "Waveform",
            PortType::Reception => "Reception",
            PortType::Any => "Any",
        }
    }

    /// Whether an input of this type can take a value from `output`.
    ///
    /// Only lossless conversions are implicit: text to its UTF-8 bytes, and a
    /// hash to its hex text. Bytes to text needs a `Utf8Decode` node.
    pub fn accepts(self, output: PortType) -> bool {
        self == output
            || matches!(
                (self, output),
                (PortType::Any, _)
                    | (PortType::Bytes, PortType::Text)
                    | (PortType::Text, PortType::Hash)
            )
    }
}

/// Concrete node kinds. Variant names are part of the save format.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum NodeKind {
    TextInput {
        value: String,
    },
    Uppercase,
    Lowercase,
    Base64Encode,
    Base64Decode,
    Utf8Decode,
    Sha256,
    Preview,
    CanLog {
        path: PathBuf,
    },
    DbcFile {
        path: PathBuf,
    },
    FilterFrames {
        ids: String,
        channel: String,
    },
    DecodeSignal {
        message: String,
        signal: String,
    },
    SmoothSignal {
        smoothing: Smoothing,
    },
    Plot,
    BusLoad {
        rates: BitRates,
        window_ms: u32,
    },
    PackingPlanner {
        rates: BitRates,
        /// Merge into CAN FD frames instead of classic ones.
        fd: bool,
        tolerance_percent: u32,
    },
    WaveformFile {
        capture: Capture,
    },
    WaveformSlice {
        trace: Trace,
        /// From and to in milliseconds of capture time; `None` takes all.
        range_ms: Option<(f64, f64)>,
    },
    RepairFrames {
        reading: Reading,
    },
    CheckedFrames,
    RepairReport,
    J1939Pgn,
    UartDecode {
        options: UartOptions,
    },
}

impl NodeKind {
    /// Every kind with its default settings, in library order.
    pub fn library() -> [(&'static str, Vec<NodeKind>); 3] {
        let text = vec![
            NodeKind::TextInput {
                value: String::new(),
            },
            NodeKind::Uppercase,
            NodeKind::Lowercase,
            NodeKind::Base64Encode,
            NodeKind::Base64Decode,
            NodeKind::Utf8Decode,
            NodeKind::Sha256,
            NodeKind::Preview,
        ];
        let can = vec![
            NodeKind::CanLog {
                path: PathBuf::new(),
            },
            NodeKind::DbcFile {
                path: PathBuf::new(),
            },
            NodeKind::FilterFrames {
                ids: String::new(),
                channel: String::new(),
            },
            NodeKind::DecodeSignal {
                message: String::new(),
                signal: String::new(),
            },
            NodeKind::SmoothSignal {
                smoothing: Smoothing::default(),
            },
            NodeKind::Plot,
            NodeKind::BusLoad {
                rates: BitRates::default(),
                window_ms: 100,
            },
            NodeKind::PackingPlanner {
                rates: BitRates::default(),
                fd: false,
                tolerance_percent: 20,
            },
            NodeKind::J1939Pgn,
        ];
        let waveforms = vec![
            NodeKind::WaveformFile {
                capture: Capture::default(),
            },
            NodeKind::WaveformSlice {
                trace: Trace::default(),
                range_ms: None,
            },
            NodeKind::RepairFrames {
                reading: Reading::default(),
            },
            NodeKind::CheckedFrames,
            NodeKind::RepairReport,
            NodeKind::UartDecode {
                options: UartOptions::default(),
            },
        ];
        [
            ("Text and encoding", text),
            ("CAN bus", can),
            ("Waveforms", waveforms),
        ]
    }

    pub fn title(&self) -> &'static str {
        match self {
            NodeKind::TextInput { .. } => "Text Input",
            NodeKind::Uppercase => "Uppercase",
            NodeKind::Lowercase => "Lowercase",
            NodeKind::Base64Encode => "Base64 Encode",
            NodeKind::Base64Decode => "Base64 Decode",
            NodeKind::Utf8Decode => "UTF-8 Decode",
            NodeKind::Sha256 => "SHA-256",
            NodeKind::Preview => "Preview",
            NodeKind::CanLog { .. } => "CAN Log",
            NodeKind::DbcFile { .. } => "DBC File",
            NodeKind::FilterFrames { .. } => "Filter Frames",
            NodeKind::DecodeSignal { .. } => "Decode Signal",
            NodeKind::SmoothSignal { .. } => "Smooth Signal",
            NodeKind::Plot => "Plot",
            NodeKind::BusLoad { .. } => "Bus Load",
            NodeKind::PackingPlanner { .. } => "Packing Planner",
            NodeKind::WaveformFile { .. } => "Waveform File",
            NodeKind::WaveformSlice { .. } => "Waveform Slice",
            NodeKind::RepairFrames { .. } => "Repair Frames",
            NodeKind::CheckedFrames => "Checked Frames",
            NodeKind::RepairReport => "Repair Report",
            NodeKind::J1939Pgn => "J1939 PGN",
            NodeKind::UartDecode { .. } => "UART Decode",
        }
    }

    pub fn input_types(&self) -> &'static [PortType] {
        match self {
            NodeKind::TextInput { .. }
            | NodeKind::CanLog { .. }
            | NodeKind::DbcFile { .. }
            | NodeKind::WaveformFile { .. } => &[],
            NodeKind::Uppercase | NodeKind::Lowercase | NodeKind::Base64Decode => &[PortType::Text],
            NodeKind::Base64Encode | NodeKind::Utf8Decode | NodeKind::Sha256 => &[PortType::Bytes],
            NodeKind::Preview => &[PortType::Any],
            NodeKind::FilterFrames { .. } => &[PortType::Frames],
            NodeKind::DecodeSignal { .. }
            | NodeKind::BusLoad { .. }
            | NodeKind::PackingPlanner { .. } => &[PortType::Frames, PortType::Dbc],
            NodeKind::SmoothSignal { .. } => &[PortType::Signal],
            NodeKind::Plot => &[PortType::Signal; 4],
            NodeKind::WaveformSlice { .. }
            | NodeKind::RepairFrames { .. }
            | NodeKind::UartDecode { .. } => &[PortType::Waveform],
            NodeKind::CheckedFrames | NodeKind::RepairReport => &[PortType::Reception],
            NodeKind::J1939Pgn => &[PortType::Frames],
        }
    }

    /// Whether the node also works without a wire on this input.
    pub fn is_optional(&self, input: usize) -> bool {
        match self {
            NodeKind::Plot => true,
            // The DBC file only adds message names.
            NodeKind::BusLoad { .. } => input == 1,
            _ => false,
        }
    }

    /// What still has to be chosen before the node can work.
    pub fn missing_setting(&self) -> Option<&'static str> {
        match self {
            NodeKind::CanLog { path } | NodeKind::DbcFile { path }
                if path.as_os_str().is_empty() =>
            {
                Some("choose a file")
            }
            NodeKind::WaveformFile { capture } if capture.path.as_os_str().is_empty() => {
                Some("choose a file")
            }
            NodeKind::DecodeSignal { message, .. } if message.is_empty() => {
                Some("choose a message")
            }
            NodeKind::DecodeSignal { signal, .. } if signal.is_empty() => Some("choose a signal"),
            _ => None,
        }
    }

    /// Output ports. The evaluator stores one value per node, so at most one.
    pub fn output_types(&self) -> &'static [PortType] {
        match self {
            NodeKind::TextInput { .. }
            | NodeKind::Uppercase
            | NodeKind::Lowercase
            | NodeKind::Base64Encode
            | NodeKind::Utf8Decode => &[PortType::Text],
            NodeKind::Base64Decode => &[PortType::Bytes],
            NodeKind::Sha256 => &[PortType::Hash],
            NodeKind::CanLog { .. } | NodeKind::FilterFrames { .. } | NodeKind::CheckedFrames => {
                &[PortType::Frames]
            }
            NodeKind::DbcFile { .. } => &[PortType::Dbc],
            NodeKind::DecodeSignal { .. }
            | NodeKind::SmoothSignal { .. }
            | NodeKind::WaveformSlice { .. } => &[PortType::Signal],
            NodeKind::WaveformFile { .. } => &[PortType::Waveform],
            NodeKind::RepairFrames { .. } => &[PortType::Reception],
            NodeKind::Preview
            | NodeKind::Plot
            | NodeKind::BusLoad { .. }
            | NodeKind::PackingPlanner { .. }
            | NodeKind::RepairReport
            | NodeKind::J1939Pgn
            | NodeKind::UartDecode { .. } => &[],
        }
    }

    /// Computes the result from the settings and `inputs`, one per input port.
    /// Apart from the file nodes, which read their file, this is pure.
    pub fn evaluate(&self, inputs: &[Option<&Value>]) -> Result<Value, String> {
        let input = |port: usize| inputs.get(port).copied().flatten();
        let text = || input(0).and_then(Value::as_text).ok_or("expected text");
        let bytes = || input(0).and_then(Value::as_bytes).ok_or("expected bytes");
        let frames = || match input(0) {
            Some(Value::Frames(log)) => Ok(log),
            _ => Err("expected CAN frames"),
        };
        let waveform = || match input(0) {
            Some(Value::Waveform(waveform)) => Ok(waveform),
            _ => Err("expected a waveform"),
        };
        let reception = || match input(0) {
            Some(Value::Reception(reception)) => Ok(reception),
            _ => Err("expected a reception"),
        };
        let database = || match input(1) {
            Some(Value::Dbc(database)) => Ok(database),
            _ => Err("expected a DBC file"),
        };
        Ok(match self {
            NodeKind::TextInput { value } => Value::Text(value.clone()),
            NodeKind::Uppercase => Value::Text(text()?.to_uppercase()),
            NodeKind::Lowercase => Value::Text(text()?.to_lowercase()),
            NodeKind::Base64Encode => Value::Text(STANDARD.encode(bytes()?)),
            NodeKind::Base64Decode => {
                Value::Bytes(STANDARD.decode(text()?).map_err(|e| e.to_string())?)
            }
            NodeKind::Utf8Decode => Value::Text(
                std::str::from_utf8(bytes()?)
                    .map_err(|e| e.to_string())?
                    .to_owned(),
            ),
            NodeKind::Sha256 => Value::Hash(hex::encode(Sha256::digest(bytes()?))),
            NodeKind::Preview => input(0).ok_or("missing input")?.clone(),
            NodeKind::CanLog { path } => {
                let bytes = read_file(path)?;
                let name = path.display().to_string();
                if crate::readers::blf::looks_like(&bytes) {
                    Value::Frames(Arc::new(crate::readers::blf::read(&name, &bytes)?))
                } else {
                    Value::Frames(Arc::new(log::parse(&bytes)?))
                }
            }
            NodeKind::DbcFile { path } => Value::Dbc(Arc::new(Database::parse(&read_file(path)?)?)),
            NodeKind::FilterFrames { ids, channel } => {
                let filter = FrameFilter::new(ids, channel)?;
                Value::Frames(Arc::new(filter.apply(frames()?)?))
            }
            NodeKind::DecodeSignal { message, signal } => {
                Value::Signal(Arc::new(database()?.decode(frames()?, message, signal)?))
            }
            NodeKind::SmoothSignal { smoothing } => match input(0) {
                Some(Value::Signal(series)) => Value::Signal(Arc::new(smoothing.apply(series)?)),
                _ => return Err("expected a signal".to_owned()),
            },
            NodeKind::Plot => Value::Plot(
                inputs
                    .iter()
                    .map(|value| match value {
                        Some(Value::Signal(series)) => Some(Arc::clone(series)),
                        _ => None,
                    })
                    .collect(),
            ),
            NodeKind::BusLoad { rates, window_ms } => {
                let names = database().ok().map(Arc::as_ref);
                Value::Table(Arc::new(bus::load(frames()?, names, *rates, *window_ms)?))
            }
            NodeKind::PackingPlanner {
                rates,
                fd,
                tolerance_percent,
            } => Value::Table(Arc::new(packing::plan(
                frames()?,
                database()?,
                *rates,
                *fd,
                *tolerance_percent,
            )?)),
            NodeKind::WaveformFile { capture } => {
                let first = read_file(&capture.path)?;
                if crate::readers::sr::looks_like(&first) {
                    let name = capture.path.display().to_string();
                    Value::Waveform(Arc::new(crate::readers::sr::read(&name, &first)?))
                } else {
                    let second = match capture.second_path.as_os_str().is_empty() {
                        true => None,
                        false => Some(read_file(&capture.second_path)?),
                    };
                    Value::Waveform(Arc::new(capture.parse(&first, second.as_deref())?))
                }
            }
            NodeKind::WaveformSlice { trace, range_ms } => {
                Value::Signal(Arc::new(waveform()?.slice(*trace, *range_ms)?))
            }
            NodeKind::RepairFrames { reading } => {
                Value::Reception(Arc::new(reading.read(waveform()?)?))
            }
            NodeKind::CheckedFrames => Value::Frames(Arc::clone(&reception()?.frames)),
            NodeKind::RepairReport => Value::Table(Arc::new(reception()?.report())),
            NodeKind::J1939Pgn => Value::Table(Arc::new(j1939::report(frames()?))),
            NodeKind::UartDecode { options } => {
                Value::Table(Arc::new(uart::decode(waveform()?, *options)?.report()))
            }
        })
    }
}

fn read_file(path: &Path) -> Result<Vec<u8>, String> {
    io::read_file(path, MAX_DATA_FILE_BYTES)
}

/// A node instance placed on the graph.
#[derive(Clone, Debug)]
pub struct NodeInstance {
    pub key: NodeKey,
    pub kind: NodeKind,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn binary_base64_round_trips() {
        let decoded = NodeKind::Base64Decode
            .evaluate(&[Some(&Value::Text("//79".into()))])
            .unwrap();
        assert_eq!(decoded, Value::Bytes(vec![0xff, 0xfe, 0xfd]));
        assert_eq!(
            NodeKind::Base64Encode.evaluate(&[Some(&decoded)]),
            Ok(Value::Text("//79".into()))
        );
        assert!(NodeKind::Utf8Decode.evaluate(&[Some(&decoded)]).is_err());
    }

    #[test]
    fn sha256_matches_known_vector() {
        assert_eq!(
            NodeKind::Sha256.evaluate(&[Some(&Value::Text("abc".into()))]),
            Ok(Value::Hash(
                "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad".into()
            ))
        );
    }

    #[test]
    fn accepted_port_types_match_value_views() {
        for (ty, value) in [
            (PortType::Text, Value::Text("a".into())),
            (PortType::Bytes, Value::Bytes(vec![0xff])),
            (PortType::Hash, Value::Hash("00".into())),
        ] {
            assert_eq!(PortType::Text.accepts(ty), value.as_text().is_some());
            assert_eq!(PortType::Bytes.accepts(ty), value.as_bytes().is_some());
            assert!(PortType::Any.accepts(ty));
        }
    }

    #[test]
    fn devices_and_folders_are_not_read() {
        for path in ["/dev/zero", "/", "does/not/exist"] {
            let kind = NodeKind::CanLog { path: path.into() };
            assert!(kind.evaluate(&[]).is_err(), "{path}");
        }
    }

    #[test]
    fn preview_is_bounded_and_char_safe() {
        assert_eq!(Value::Text("ééé".into()).preview(2), "éé…");
        assert_eq!(Value::Bytes(vec![1, 2, 3]).preview(4), "0102…");
        assert_eq!(Value::Text("ab".into()).preview(2), "ab");
    }
}
