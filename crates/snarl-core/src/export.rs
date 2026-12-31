// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: 2026 tech-specs
//
// Write checked frames so other tools can read Snarl output. Columns of the
// CSV table are documented and versioned.

use crate::can::log::{FrameKind, FrameLog};

/// Schema of the decoded-frame CSV. Bump when columns change.
pub const FRAME_CSV_SCHEMA: u32 = 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrameFormat {
    Csv,
    Candump,
    Asc,
    Json,
}

impl FrameFormat {
    pub fn parse(name: &str) -> Option<Self> {
        Some(match name {
            "csv" => Self::Csv,
            "candump" => Self::Candump,
            "asc" => Self::Asc,
            "json" => Self::Json,
            _ => return None,
        })
    }

    pub fn extension(self) -> &'static str {
        match self {
            Self::Csv => "csv",
            Self::Candump => "log",
            Self::Asc => "asc",
            Self::Json => "json",
        }
    }
}

pub fn frames(log: &FrameLog, format: FrameFormat) -> String {
    match format {
        FrameFormat::Csv => csv(log),
        FrameFormat::Candump => candump(log),
        FrameFormat::Asc => asc(log),
        FrameFormat::Json => json(log),
    }
}

fn csv(log: &FrameLog) -> String {
    let mut out = format!("# snarl-frames-csv {FRAME_CSV_SCHEMA}\n");
    out.push_str("time_s,channel,id,extended,kind,fd,brs,esi,dlc,data_hex\n");
    for frame in &log.frames {
        let kind = match frame.kind {
            FrameKind::Data => "data",
            FrameKind::Remote => "remote",
            FrameKind::Error => "error",
        };
        let channel = log
            .channels
            .get(usize::from(frame.channel))
            .map(String::as_str)
            .unwrap_or("");
        let data = hex::encode(log.payload(frame));
        out.push_str(&format!(
            "{},{},{},{},{},{},{},{},{},{}\n",
            frame.time_ns as f64 / 1e9,
            csv_escape(channel),
            frame.id,
            u8::from(frame.id.is_extended()),
            kind,
            u8::from(frame.fd),
            u8::from(frame.brs),
            u8::from(frame.esi),
            frame.dlc,
            data
        ));
    }
    out
}

fn csv_escape(field: &str) -> String {
    if field.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", field.replace('"', "\"\""))
    } else {
        field.to_owned()
    }
}

fn candump(log: &FrameLog) -> String {
    let mut out = String::new();
    for frame in &log.frames {
        if frame.kind == FrameKind::Error {
            continue;
        }
        let channel = log
            .channels
            .get(usize::from(frame.channel))
            .map(String::as_str)
            .unwrap_or("can0");
        let time = frame.time_ns as f64 / 1e9;
        let id = if frame.id.is_extended() {
            format!("{:08X}", frame.id.value())
        } else {
            format!("{:03X}", frame.id.value())
        };
        if frame.kind == FrameKind::Remote {
            out.push_str(&format!("({time:.6}) {channel} {id}#R\n"));
            continue;
        }
        let data = hex::encode_upper(log.payload(frame));
        if frame.fd {
            let flags = u8::from(frame.brs) | (u8::from(frame.esi) << 1);
            out.push_str(&format!("({time:.6}) {channel} {id}##{flags:X}{data}\n"));
            continue;
        }
        out.push_str(&format!("({time:.6}) {channel} {id}#{data}\n"));
    }
    out
}

fn asc(log: &FrameLog) -> String {
    let mut out =
        String::from("date Thu Jan 01 12:00:00.000 am 2026\nbase hex timestamps absolute\n");
    for frame in &log.frames {
        if frame.kind == FrameKind::Error {
            continue;
        }
        let channel = usize::from(frame.channel) + 1;
        let time = frame.time_ns as f64 / 1e9;
        let id = if frame.id.is_extended() {
            format!("{:08X}x", frame.id.value())
        } else {
            format!("{:X}", frame.id.value())
        };
        let dir = "Rx";
        if frame.kind == FrameKind::Remote {
            out.push_str(&format!(
                "{time:10.6} {channel} {id} {dir} r {:>2}\n",
                frame.dlc
            ));
            continue;
        }
        let payload = log.payload(frame);
        let bytes: String = payload.iter().map(|b| format!(" {b:02X}")).collect();
        if frame.fd {
            out.push_str(&format!(
                "{time:10.6} CANFD {channel} {id} {dir} {} {} d {:X} {}{bytes}\n",
                u8::from(frame.brs),
                u8::from(frame.esi),
                frame.dlc,
                payload.len()
            ));
            continue;
        }
        out.push_str(&format!(
            "{time:10.6} {channel} {id} {dir} d {:>2}{bytes}\n",
            payload.len()
        ));
    }
    out
}

fn json(log: &FrameLog) -> String {
    let mut out = String::from("{\n  \"schema\": 1,\n  \"frames\": [\n");
    for (i, frame) in log.frames.iter().enumerate() {
        let channel = log
            .channels
            .get(usize::from(frame.channel))
            .map(String::as_str)
            .unwrap_or("");
        let kind = match frame.kind {
            FrameKind::Data => "data",
            FrameKind::Remote => "remote",
            FrameKind::Error => "error",
        };
        if i > 0 {
            out.push_str(",\n");
        }
        out.push_str(&format!(
            "    {{\"time_s\": {}, \"channel\": \"{}\", \"id\": \"{}\", \"kind\": \"{kind}\", \"data_hex\": \"{}\"}}",
            frame.time_ns as f64 / 1e9,
            channel.replace('"', ""),
            frame.id,
            hex::encode(log.payload(frame))
        ));
    }
    out.push_str("\n  ]\n}\n");
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::can::log;

    #[test]
    fn candump_round_trips_a_classic_frame() {
        let log = log::parse(b"(1.5) can0 123#AABB\n").unwrap();
        let text = candump(&log);
        assert!(text.contains("123#AABB"), "{text}");
        let again = log::parse(text.as_bytes()).unwrap();
        assert_eq!(again.frames[0].id, log.frames[0].id);
        assert_eq!(again.payload(&again.frames[0]), [0xAA, 0xBB]);
    }

    #[test]
    fn csv_names_its_schema() {
        let log = log::parse(b"(0.0) can0 001#00\n").unwrap();
        let text = csv(&log);
        assert!(text.starts_with(&format!("# snarl-frames-csv {FRAME_CSV_SCHEMA}\n")));
        assert!(text.contains("time_s,channel,id"));
    }

    #[test]
    fn candump_round_trips_an_fd_frame() {
        // 12-byte payload: classic `ID#data` is rejected on reimport.
        let log = log::parse(b"(1.5) can0 123##1AABBCCDDEEFF001122334455\n").unwrap();
        let text = candump(&log);
        assert!(text.contains("123##1AABBCCDDEEFF001122334455"), "{text}");
        assert!(!text.contains("123#AABB"), "{text}");
        let again = log::parse(text.as_bytes()).unwrap();
        assert!(again.frames[0].fd);
        assert!(again.frames[0].brs);
        assert_eq!(again.payload(&again.frames[0]).len(), 12);
    }

    #[test]
    fn asc_fd_dlc_is_hex() {
        let log = log::parse(b"(0.0) can0 123##1AABBCCDDEEFF00112233445566778899\n").unwrap();
        let text = asc(&log);
        assert!(text.contains("base hex"), "{text}");
        assert!(text.contains(" d A "), "{text}");
    }
}
