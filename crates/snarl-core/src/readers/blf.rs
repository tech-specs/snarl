// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: 2026 tech-specs
//
// Vector BLF reader. The on-disk layout is Vector's published binary log
// format (LOGG file header, LOBJ objects). Written as format interop; no
// Vector software is included. The `blf_asc` crate is listed in ATTRIBUTION
// as the dependency we evaluated for this work.

use crate::can::log::{self, FrameLog};

const CAN_MESSAGE: u32 = 1;
const CAN_MESSAGE2: u32 = 86;
const CAN_FD_MESSAGE: u32 = 101;
const CAN_FD_MESSAGE64: u32 = 109;
const MAX_OBJECTS: usize = 2_000_000;

/// BLF files begin with the FourCC "LOGG".
pub fn looks_like(head: &[u8]) -> bool {
    head.len() >= 4 && &head[..4] == b"LOGG"
}

pub fn read(name: &str, bytes: &[u8]) -> Result<FrameLog, String> {
    if !looks_like(bytes) {
        return Err(format!("{name} is not a Vector BLF file"));
    }
    let frames = parse(bytes)?;
    if frames.is_empty() {
        return Err("the BLF file has no CAN frames".to_owned());
    }
    let mut text = String::new();
    for frame in frames {
        let id = if frame.extended {
            format!("{:08X}", frame.id)
        } else {
            format!("{:03X}", frame.id)
        };
        let payload = hex::encode_upper(&frame.data);
        text.push_str(&format!(
            "({:.6}) {} {id}#{payload}\n",
            frame.time_s, frame.channel
        ));
    }
    log::parse(text.as_bytes())
}

struct BlfFrame {
    time_s: f64,
    channel: String,
    id: u32,
    extended: bool,
    data: Vec<u8>,
}

fn parse(bytes: &[u8]) -> Result<Vec<BlfFrame>, String> {
    if bytes.len() < 8 {
        return Err("BLF header is truncated".to_owned());
    }
    let stats_size = u32::from_le_bytes(bytes[4..8].try_into().unwrap()) as usize;
    if stats_size < 8 || stats_size > bytes.len() {
        return Err("BLF header size is invalid".to_owned());
    }
    let mut offset = stats_size;
    let mut frames = Vec::new();
    let mut objects = 0usize;
    while offset + 16 <= bytes.len() {
        objects += 1;
        if objects > MAX_OBJECTS {
            return Err("the BLF file has too many objects".to_owned());
        }
        if &bytes[offset..offset + 4] != b"LOBJ" {
            // Padding between objects is allowed; skip a byte.
            offset += 1;
            continue;
        }
        let header_size =
            u16::from_le_bytes(bytes[offset + 4..offset + 6].try_into().unwrap()) as usize;
        let object_size =
            u32::from_le_bytes(bytes[offset + 8..offset + 12].try_into().unwrap()) as usize;
        let object_type = u32::from_le_bytes(bytes[offset + 12..offset + 16].try_into().unwrap());
        if header_size < 16 || object_size < header_size || offset + object_size > bytes.len() {
            return Err("a BLF object header is truncated or inconsistent".to_owned());
        }
        let object = &bytes[offset..offset + object_size];
        if matches!(
            object_type,
            CAN_MESSAGE | CAN_MESSAGE2 | CAN_FD_MESSAGE | CAN_FD_MESSAGE64
        ) {
            if let Some(frame) = can_object(object, header_size, object_type) {
                frames.push(frame);
            }
        }
        let aligned = object_size.next_multiple_of(4);
        offset += aligned.max(16);
    }
    Ok(frames)
}

fn can_object(object: &[u8], header_size: usize, object_type: u32) -> Option<BlfFrame> {
    let time_s = object_time(object, header_size);
    let body = object.get(header_size..)?;
    match object_type {
        CAN_MESSAGE | CAN_MESSAGE2 => {
            if body.len() < 14 {
                return None;
            }
            let channel = u16::from_le_bytes(body[0..2].try_into().ok()?);
            let dlc = body[3].min(8) as usize;
            let id_raw = u32::from_le_bytes(body[4..8].try_into().ok()?);
            let extended = id_raw & 0x8000_0000 != 0;
            let id = id_raw & 0x1FFF_FFFF;
            let data = body.get(8..8 + dlc)?.to_vec();
            Some(BlfFrame {
                time_s,
                channel: format!("can{channel}"),
                id,
                extended,
                data,
            })
        }
        CAN_FD_MESSAGE => {
            if body.len() < 12 {
                return None;
            }
            let channel = u16::from_le_bytes(body[0..2].try_into().ok()?);
            let dlc = body.get(3).copied().unwrap_or(0) as usize;
            let id_raw = u32::from_le_bytes(body[4..8].try_into().ok()?);
            let extended = id_raw & 0x8000_0000 != 0;
            let id = id_raw & 0x1FFF_FFFF;
            let len = fd_len(dlc).min(body.len().saturating_sub(12));
            let data = body.get(12..12 + len)?.to_vec();
            Some(BlfFrame {
                time_s,
                channel: format!("can{channel}"),
                id,
                extended,
                data,
            })
        }
        _ => None,
    }
}

fn fd_len(dlc: usize) -> usize {
    match dlc {
        0..=8 => dlc,
        9 => 12,
        10 => 16,
        11 => 20,
        12 => 24,
        13 => 32,
        14 => 48,
        _ => 64,
    }
}

fn object_time(object: &[u8], header_size: usize) -> f64 {
    // Header version 1 stores a 64-bit timestamp in nanoseconds at offset 16
    // when the header is 32 bytes. Fall back to 0 if the field is missing.
    if header_size >= 24 && object.len() >= 24 {
        let ns = u64::from_le_bytes(object[16..24].try_into().unwrap_or([0; 8]));
        return ns as f64 / 1e9;
    }
    0.0
}

/// Builds a tiny BLF with one classic CAN frame, for tests and the demo.
pub fn synthetic_demo() -> Vec<u8> {
    let mut out = Vec::new();
    // FileStatistics, 144 bytes is common; we only need signature + size.
    const STATS: u32 = 144;
    out.extend_from_slice(b"LOGG");
    out.extend_from_slice(&STATS.to_le_bytes());
    out.resize(STATS as usize, 0);
    // LOBJ + CAN_MESSAGE. Header 32 bytes, body 16 bytes.
    let header_size: u16 = 32;
    let object_size: u32 = 48;
    let mut object = Vec::new();
    object.extend_from_slice(b"LOBJ");
    object.extend_from_slice(&header_size.to_le_bytes());
    object.extend_from_slice(&1u16.to_le_bytes()); // headerVersion
    object.extend_from_slice(&object_size.to_le_bytes());
    object.extend_from_slice(&CAN_MESSAGE.to_le_bytes());
    object.extend_from_slice(&1_000_000u64.to_le_bytes()); // 1 ms
    object.extend_from_slice(&0u64.to_le_bytes());
    object.extend_from_slice(&1u16.to_le_bytes()); // channel
    object.push(0); // flags
    object.push(2); // dlc
    object.extend_from_slice(&0x18FEF100u32.to_le_bytes()); // EEC1-style, extended
    object.extend_from_slice(&[0x11, 0x22, 0, 0, 0, 0, 0, 0]);
    object.resize(object_size as usize, 0);
    out.extend_from_slice(&object);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn synthetic_file_reads_the_extended_frame() {
        let bytes = synthetic_demo();
        assert!(looks_like(&bytes));
        let log = read("demo.blf", &bytes).unwrap();
        assert_eq!(log.frames.len(), 1);
        assert!(log.frames[0].id.is_extended());
        assert_eq!(log.frames[0].id.value(), 0x18FEF100);
        assert_eq!(log.payload(&log.frames[0]), [0x11, 0x22]);
    }

    #[test]
    fn rejects_non_blf() {
        assert!(read("x.blf", b"not blf").is_err());
    }
}
