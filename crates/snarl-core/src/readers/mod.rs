// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: 2026 tech-specs
//
// Format probing and dispatch. Content is preferred over the file name.

pub mod blf;
pub mod sr;

use std::sync::Arc;

use sha2::{Digest, Sha256};

use crate::can::log::{self, FrameLog};
use crate::wave::csv::Capture;
use crate::wave::Waveform;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Confidence {
    None,
    Low,
    High,
}

#[derive(Clone, Debug)]
pub enum Loaded {
    Frames(Arc<FrameLog>),
    Waveform(Arc<Waveform>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Probe {
    pub format_id: &'static str,
    pub confidence: Confidence,
    pub detail: String,
}

/// Looks at the first bytes and the name. Content wins.
pub fn probe(head: &[u8], name: &str) -> Probe {
    let lower = name.to_ascii_lowercase();
    if blf::looks_like(head) {
        return Probe {
            format_id: "vector-blf",
            confidence: Confidence::High,
            detail: "Vector BLF container".to_owned(),
        };
    }
    if sr::looks_like(head) {
        return Probe {
            format_id: "sigrok-sr",
            confidence: Confidence::High,
            detail: "sigrok session archive".to_owned(),
        };
    }
    if looks_like_candump(head) {
        return Probe {
            format_id: "candump",
            confidence: Confidence::High,
            detail: "candump -l / -L log".to_owned(),
        };
    }
    if looks_like_asc(head) {
        return Probe {
            format_id: "vector-asc",
            confidence: Confidence::High,
            detail: "Vector ASCII log".to_owned(),
        };
    }
    if looks_like_dbc(head) || lower.ends_with(".dbc") {
        return Probe {
            format_id: "dbc",
            confidence: if looks_like_dbc(head) {
                Confidence::High
            } else {
                Confidence::Low
            },
            detail: "CAN database".to_owned(),
        };
    }
    if looks_like_csv(head) {
        return Probe {
            format_id: "scope-csv",
            confidence: Confidence::High,
            detail: "oscilloscope CSV".to_owned(),
        };
    }
    if lower.ends_with(".blf") {
        return Probe {
            format_id: "vector-blf",
            confidence: Confidence::Low,
            detail: "name suggests Vector BLF".to_owned(),
        };
    }
    if lower.ends_with(".sr") {
        return Probe {
            format_id: "sigrok-sr",
            confidence: Confidence::Low,
            detail: "name suggests a sigrok archive".to_owned(),
        };
    }
    Probe {
        format_id: "unknown",
        confidence: Confidence::None,
        detail: "unrecognised".to_owned(),
    }
}

pub fn load_any(name: &str, bytes: &[u8]) -> Result<Loaded, String> {
    match probe(bytes, name).format_id {
        "vector-blf" => blf::read(name, bytes).map(|log| Loaded::Frames(Arc::new(log))),
        "sigrok-sr" => sr::read(name, bytes).map(|wave| Loaded::Waveform(Arc::new(wave))),
        "candump" | "vector-asc" => log::parse(bytes).map(|log| Loaded::Frames(Arc::new(log))),
        "scope-csv" => Capture::default()
            .parse(bytes, None)
            .map(|wave| Loaded::Waveform(Arc::new(wave))),
        other => Err(format!("cannot load {other} as frames or a waveform")),
    }
}

fn looks_like_candump(head: &[u8]) -> bool {
    let text = String::from_utf8_lossy(&head[..head.len().min(2048)]);
    text.lines().any(|line| {
        let line = line.trim();
        line.starts_with('(') && line.contains('#')
    })
}

fn looks_like_asc(head: &[u8]) -> bool {
    let text = String::from_utf8_lossy(&head[..head.len().min(2048)]).to_ascii_lowercase();
    text.contains("base hex") || text.contains("base dec") || text.contains("// version")
}

fn looks_like_csv(head: &[u8]) -> bool {
    let text = String::from_utf8_lossy(&head[..head.len().min(4096)]);
    text.lines().take(40).any(|line| {
        let commas = line.bytes().filter(|b| *b == b',').count();
        commas >= 1 && line.bytes().any(|b| b.is_ascii_digit())
    })
}

fn looks_like_dbc(head: &[u8]) -> bool {
    let text = String::from_utf8_lossy(&head[..head.len().min(2048)]);
    text.contains("BO_ ") || text.contains("VERSION ")
}

/// Human summary for `snarl inspect`.
pub fn inspect(name: &str, bytes: &[u8]) -> Result<String, String> {
    let found = probe(bytes, name);
    let mut lines = vec![
        format!("file: {name}"),
        format!("bytes: {}", bytes.len()),
        format!("format: {} ({})", found.format_id, found.detail),
        format!("sha256: {}", hex::encode(Sha256::digest(bytes))),
    ];
    match found.format_id {
        "unknown" => lines.push("no parser claimed this file".to_owned()),
        "dbc" => {
            let db = crate::can::dbc::Database::parse(bytes)?;
            lines.push(db.summary());
        }
        _ => match load_any(name, bytes) {
            Ok(Loaded::Frames(log)) => lines.push(log.summary()),
            Ok(Loaded::Waveform(wave)) => lines.push(wave.summary()),
            Err(error) => lines.push(format!("load: {error}")),
        },
    }
    Ok(lines.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn candump_beats_the_file_name() {
        let probe = probe(b"(0.0) can0 123#00\n", "notes.txt");
        assert_eq!(probe.format_id, "candump");
    }

    #[test]
    fn zip_magic_is_sigrok() {
        let probe = probe(b"PK\x03\x04rest", "capture.sr");
        assert_eq!(probe.format_id, "sigrok-sr");
    }

    #[test]
    fn dbc_beats_the_csv_heuristic() {
        let bytes = b"VERSION \"\"\n\nBO_ 256 EEC1: 8 Vector__XXX\n SG_ EngSpeed : 24|16@1+ (0.125,0) [0|8031.875] \"rpm\" Vector__XXX\n";
        let found = probe(bytes, "demo.dbc");
        assert_eq!(found.format_id, "dbc");
    }
}
