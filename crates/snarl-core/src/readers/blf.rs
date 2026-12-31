// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: 2026 tech-specs
//
// Vector BLF reader. The on-disk layout is Vector's published binary log
// format (LOGG file header, LOBJ objects, LOG_CONTAINER payloads). Written
// as format interop; no Vector software is included. The `blf_asc` crate is
// listed in ATTRIBUTION as the dependency we evaluated for this work.

use std::io::{Read, Write};

use flate2::read::ZlibDecoder;

use crate::can::log::{self, FrameLog};

const CAN_MESSAGE: u32 = 1;
const LOG_CONTAINER: u32 = 10;
const CAN_MESSAGE2: u32 = 86;
const CAN_FD_MESSAGE: u32 = 100;
const CAN_FD_MESSAGE64: u32 = 101;
const MAX_OBJECTS: usize = 2_000_000;
const MAX_CONTAINER: usize = 16 << 20;
const REMOTE_FLAG: u8 = 0x80;
const TIME_TEN_MICS: u32 = 1;
const TIME_ONE_NANS: u32 = 2;
const NO_COMPRESSION: u16 = 0;
const ZLIB_DEFLATE: u16 = 2;
const CAN_ID_EXT: u32 = 0x8000_0000;
const FD_EDL: u8 = 0x1;
const FD_BRS: u8 = 0x2;
const FD_ESI: u8 = 0x4;
const FD64_REMOTE: u32 = 0x0010;
const FD64_EDL: u32 = 0x1000;
const FD64_BRS: u32 = 0x2000;
const FD64_ESI: u32 = 0x4000;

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
        text.push_str(&frame.to_candump());
    }
    log::parse(text.as_bytes())
}

struct BlfFrame {
    time_s: f64,
    channel: String,
    id: u32,
    extended: bool,
    data: Vec<u8>,
    remote: bool,
    dlc: u8,
    fd: bool,
    brs: bool,
    esi: bool,
}

impl BlfFrame {
    fn to_candump(&self) -> String {
        let id = if self.extended {
            format!("{:08X}", self.id)
        } else {
            format!("{:03X}", self.id)
        };
        if self.remote {
            let dlc = self.dlc.min(15);
            return if dlc > 8 {
                format!("({:.6}) {} {id}#R8_{dlc:X}\n", self.time_s, self.channel)
            } else {
                format!("({:.6}) {} {id}#R{dlc:X}\n", self.time_s, self.channel)
            };
        }
        let payload = hex::encode_upper(&self.data);
        if self.fd {
            let flags = u8::from(self.brs) | (u8::from(self.esi) << 1);
            format!(
                "({:.6}) {} {id}##{flags:X}{payload}\n",
                self.time_s, self.channel
            )
        } else {
            format!("({:.6}) {} {id}#{payload}\n", self.time_s, self.channel)
        }
    }
}

fn parse(bytes: &[u8]) -> Result<Vec<BlfFrame>, String> {
    if bytes.len() < 8 {
        return Err("BLF header is truncated".to_owned());
    }
    let stats_size = u32::from_le_bytes(bytes[4..8].try_into().unwrap()) as usize;
    if stats_size < 8 || stats_size > bytes.len() {
        return Err("BLF header size is invalid".to_owned());
    }
    let mut frames = Vec::new();
    let mut objects = 0usize;
    walk(bytes, stats_size, &mut frames, &mut objects, true)?;
    Ok(frames)
}

fn walk(
    bytes: &[u8],
    mut offset: usize,
    frames: &mut Vec<BlfFrame>,
    objects: &mut usize,
    allow_containers: bool,
) -> Result<(), String> {
    while offset + 16 <= bytes.len() {
        *objects += 1;
        if *objects > MAX_OBJECTS {
            return Err("the BLF file has too many objects".to_owned());
        }
        if &bytes[offset..offset + 4] != b"LOBJ" {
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
        match object_type {
            LOG_CONTAINER if allow_containers => {
                let inner = unpack_container(object)?;
                walk(&inner, 0, frames, objects, false)?;
            }
            CAN_MESSAGE | CAN_MESSAGE2 | CAN_FD_MESSAGE | CAN_FD_MESSAGE64 => {
                if let Some(frame) = can_object(object, header_size, object_type) {
                    frames.push(frame);
                }
            }
            _ => {}
        }
        offset += object_size.max(16);
    }
    Ok(())
}

fn unpack_container(object: &[u8]) -> Result<Vec<u8>, String> {
    // After the 16-byte LOBJ base: compression method, padding, uncompressed size.
    if object.len() < 32 {
        return Err("a BLF log container is truncated".to_owned());
    }
    let method = u16::from_le_bytes(object[16..18].try_into().unwrap());
    let uncompressed = u32::from_le_bytes(object[24..28].try_into().unwrap()) as usize;
    let payload = &object[32..];
    let limit = if uncompressed == 0 {
        MAX_CONTAINER
    } else {
        uncompressed.min(MAX_CONTAINER)
    };
    match method {
        NO_COMPRESSION => {
            if payload.len() > MAX_CONTAINER {
                return Err("a BLF log container is larger than the limit".to_owned());
            }
            Ok(payload.to_vec())
        }
        ZLIB_DEFLATE => inflate(payload, limit),
        _ => Err(format!("unknown BLF container compression {method}")),
    }
}

fn inflate(bytes: &[u8], limit: usize) -> Result<Vec<u8>, String> {
    let mut decoder = ZlibDecoder::new(bytes);
    let mut out = Vec::new();
    let mut buf = [0u8; 8192];
    loop {
        let n = decoder
            .read(&mut buf)
            .map_err(|e| format!("BLF zlib: {e}"))?;
        if n == 0 {
            break;
        }
        if out.len().saturating_add(n) > limit {
            return Err("a BLF container unpacks past the size limit".to_owned());
        }
        out.extend_from_slice(&buf[..n]);
    }
    Ok(out)
}

fn can_object(object: &[u8], header_size: usize, object_type: u32) -> Option<BlfFrame> {
    let time_s = object_time(object);
    let body = object.get(header_size..)?;
    match object_type {
        CAN_MESSAGE | CAN_MESSAGE2 => classic_message(time_s, body),
        CAN_FD_MESSAGE => fd_message(time_s, body),
        CAN_FD_MESSAGE64 => fd_message_64(time_s, body),
        _ => None,
    }
}

fn classic_message(time_s: f64, body: &[u8]) -> Option<BlfFrame> {
    if body.len() < 8 {
        return None;
    }
    let channel = u16::from_le_bytes(body[0..2].try_into().ok()?);
    let flags = body[2];
    let recorded = body[3];
    let take = (recorded as usize).min(8);
    let id_raw = u32::from_le_bytes(body[4..8].try_into().ok()?);
    let remote = flags & REMOTE_FLAG != 0;
    let data = if remote {
        Vec::new()
    } else {
        body.get(8..8 + take)?.to_vec()
    };
    Some(BlfFrame {
        time_s,
        channel: format!("can{channel}"),
        id: id_raw & 0x1FFF_FFFF,
        extended: id_raw & CAN_ID_EXT != 0,
        data,
        remote,
        dlc: if remote { recorded.min(15) } else { take as u8 },
        fd: false,
        brs: false,
        esi: false,
    })
}

fn fd_message(time_s: f64, body: &[u8]) -> Option<BlfFrame> {
    // channel, flags, dlc, id, frameLength, bitCount, fdFlags, validDataBytes
    if body.len() < 20 {
        return None;
    }
    let channel = u16::from_le_bytes(body[0..2].try_into().ok()?);
    let flags = body[2];
    let dlc = body[3];
    let id_raw = u32::from_le_bytes(body[4..8].try_into().ok()?);
    let fd_flags = body[13];
    let valid = body[14] as usize;
    let data_off = 20;
    let take = valid.min(body.len().saturating_sub(data_off)).min(64);
    let data = body.get(data_off..data_off + take)?.to_vec();
    let fd = fd_flags & FD_EDL != 0 || data.len() > 8;
    Some(BlfFrame {
        time_s,
        channel: format!("can{channel}"),
        id: id_raw & 0x1FFF_FFFF,
        extended: id_raw & CAN_ID_EXT != 0,
        data,
        remote: flags & REMOTE_FLAG != 0,
        dlc,
        fd,
        brs: fd && fd_flags & FD_BRS != 0,
        esi: fd && fd_flags & FD_ESI != 0,
    })
}

fn fd_message_64(time_s: f64, body: &[u8]) -> Option<BlfFrame> {
    if body.len() < 40 {
        return None;
    }
    let channel = body[0];
    let dlc = body[1];
    let valid = body[2] as usize;
    let id_raw = u32::from_le_bytes(body[4..8].try_into().ok()?);
    let fd_flags = u32::from_le_bytes(body[12..16].try_into().ok()?);
    let take = valid.min(body.len().saturating_sub(40)).min(64);
    let data = body.get(40..40 + take)?.to_vec();
    let fd = fd_flags & FD64_EDL != 0 || data.len() > 8;
    Some(BlfFrame {
        time_s,
        channel: format!("can{channel}"),
        id: id_raw & 0x1FFF_FFFF,
        extended: id_raw & CAN_ID_EXT != 0,
        data,
        remote: fd_flags & FD64_REMOTE != 0,
        dlc,
        fd,
        brs: fd && fd_flags & FD64_BRS != 0,
        esi: fd && fd_flags & FD64_ESI != 0,
    })
}

fn object_time(object: &[u8]) -> f64 {
    if object.len() < 32 {
        return 0.0;
    }
    let header_version = u16::from_le_bytes(object[6..8].try_into().unwrap_or([0, 0]));
    match header_version {
        1 | 2 => {
            let flags = u32::from_le_bytes(object[16..20].try_into().unwrap_or([0; 4]));
            let timestamp = u64::from_le_bytes(object[24..32].try_into().unwrap_or([0; 8]));
            if flags == TIME_TEN_MICS {
                timestamp as f64 * 1e-5
            } else {
                timestamp as f64 * 1e-9
            }
        }
        _ => 0.0,
    }
}

fn lobj_base(header_size: u16, object_size: u32, object_type: u32) -> Vec<u8> {
    let mut object = Vec::new();
    object.extend_from_slice(b"LOBJ");
    object.extend_from_slice(&header_size.to_le_bytes());
    object.extend_from_slice(&1u16.to_le_bytes());
    object.extend_from_slice(&object_size.to_le_bytes());
    object.extend_from_slice(&object_type.to_le_bytes());
    object
}

fn lobj_v1_rest(timestamp_ns: u64) -> Vec<u8> {
    let mut rest = Vec::new();
    rest.extend_from_slice(&TIME_ONE_NANS.to_le_bytes());
    rest.extend_from_slice(&0u16.to_le_bytes());
    rest.extend_from_slice(&0u16.to_le_bytes());
    rest.extend_from_slice(&timestamp_ns.to_le_bytes());
    rest
}

fn pad4(buf: &mut Vec<u8>) {
    while !buf.len().is_multiple_of(4) {
        buf.push(0);
    }
}

fn wrap_container(inner: &[u8], zlib: bool) -> Vec<u8> {
    let payload = if zlib {
        let mut encoder =
            flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
        encoder.write_all(inner).unwrap();
        encoder.finish().unwrap()
    } else {
        inner.to_vec()
    };
    let header_size: u16 = 16;
    let object_size: u32 = 32 + payload.len() as u32;
    let mut object = lobj_base(header_size, object_size, LOG_CONTAINER);
    let method = if zlib { ZLIB_DEFLATE } else { NO_COMPRESSION };
    object.extend_from_slice(&method.to_le_bytes());
    object.extend_from_slice(&[0u8; 6]);
    object.extend_from_slice(&(inner.len() as u32).to_le_bytes());
    object.extend_from_slice(&[0u8; 4]);
    object.extend_from_slice(&payload);
    pad4(&mut object);
    object
}

fn classic_object(timestamp_ns: u64, remote: bool, data: &[u8]) -> Vec<u8> {
    let header_size: u16 = 32;
    let object_size: u32 = 48;
    let mut object = lobj_base(header_size, object_size, CAN_MESSAGE);
    object.extend_from_slice(&lobj_v1_rest(timestamp_ns));
    object.extend_from_slice(&1u16.to_le_bytes());
    object.push(if remote { REMOTE_FLAG } else { 0 });
    object.push(data.len() as u8);
    object.extend_from_slice(&0x18FEF100u32.to_le_bytes());
    let mut payload = [0u8; 8];
    payload[..data.len().min(8)].copy_from_slice(&data[..data.len().min(8)]);
    object.extend_from_slice(&payload);
    object.resize(object_size as usize, 0);
    object
}

fn file_with(objects: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    const STATS: u32 = 144;
    out.extend_from_slice(b"LOGG");
    out.extend_from_slice(&STATS.to_le_bytes());
    out.resize(STATS as usize, 0);
    out.extend_from_slice(objects);
    out
}

/// Builds a tiny BLF with one classic CAN frame, for tests and the demo.
pub fn synthetic_demo() -> Vec<u8> {
    let inner = classic_object(1_000_000, false, &[0x11, 0x22]);
    file_with(&wrap_container(&inner, false))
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
        assert_eq!(log.frames[0].time_ns, 0);
    }

    #[test]
    fn timestamps_come_from_offset_24() {
        let first = classic_object(1_000_000, false, &[0x11]);
        let second = classic_object(2_000_000, false, &[0x22]);
        let mut inner = first;
        inner.extend_from_slice(&second);
        let log = read("t.blf", &file_with(&wrap_container(&inner, false))).unwrap();
        assert_eq!(log.frames.len(), 2);
        assert_eq!(log.frames[1].time_ns, 1_000_000);
    }

    #[test]
    fn zlib_containers_unpack() {
        let inner = classic_object(1_000_000, false, &[0x11, 0x22]);
        let log = read("z.blf", &file_with(&wrap_container(&inner, true))).unwrap();
        assert_eq!(log.payload(&log.frames[0]), [0x11, 0x22]);
    }

    #[test]
    fn remote_flag_is_kept() {
        let inner = classic_object(1_000_000, true, &[0x11, 0x22]);
        let log = read("r.blf", &file_with(&wrap_container(&inner, false))).unwrap();
        assert_eq!(log.frames[0].kind, crate::can::log::FrameKind::Remote);
        assert!(log.payload(&log.frames[0]).is_empty());
        assert_eq!(log.frames[0].dlc, 2);
    }

    #[test]
    fn classic_remote_dlc_above_eight_is_kept() {
        let mut inner = classic_object(1_000_000, true, &[]);
        inner[35] = 15;
        let log = read("r15.blf", &file_with(&wrap_container(&inner, false))).unwrap();
        assert_eq!(log.frames[0].kind, crate::can::log::FrameKind::Remote);
        assert_eq!(log.frames[0].dlc, 15);
    }

    #[test]
    fn fd_remote_dlc_above_eight_is_kept() {
        let header_size: u16 = 32;
        let mut body = vec![0u8; 84];
        body[0] = 1;
        body[2] = REMOTE_FLAG;
        body[3] = 10;
        body[4..8].copy_from_slice(&0x123u32.to_le_bytes());
        body[13] = FD_EDL;
        let object_size = 32 + body.len() as u32;
        let mut object = lobj_base(header_size, object_size, CAN_FD_MESSAGE);
        object.extend_from_slice(&lobj_v1_rest(1_000_000));
        object.extend_from_slice(&body);
        let log = read("fd-r.blf", &file_with(&object)).unwrap();
        assert_eq!(log.frames[0].kind, crate::can::log::FrameKind::Remote);
        assert_eq!(log.frames[0].dlc, 10);
    }

    #[test]
    fn unpadded_objects_do_not_skip_the_next_frame() {
        let mut first = lobj_base(16, 17, 999);
        first.push(0);
        first.extend_from_slice(&classic_object(1_000_000, false, &[0x11, 0x22]));
        let log = read("pad.blf", &file_with(&first)).unwrap();
        assert_eq!(log.frames.len(), 1);
        assert_eq!(log.payload(&log.frames[0]), [0x11, 0x22]);
    }

    #[test]
    fn can_fd_message_uses_type_100() {
        let header_size: u16 = 32;
        let mut body = vec![0u8; 84];
        body[0] = 1;
        body[3] = 8;
        body[4..8].copy_from_slice(&0x123u32.to_le_bytes());
        body[13] = FD_EDL | FD_BRS;
        body[14] = 8;
        body[20..28].copy_from_slice(&[1, 2, 3, 4, 5, 6, 7, 8]);
        let object_size = 32 + body.len() as u32;
        let mut object = lobj_base(header_size, object_size, CAN_FD_MESSAGE);
        object.extend_from_slice(&lobj_v1_rest(1_000_000));
        object.extend_from_slice(&body);
        let log = read("fd.blf", &file_with(&object)).unwrap();
        assert!(log.frames[0].fd);
        assert!(log.frames[0].brs);
        assert_eq!(log.payload(&log.frames[0]), [1, 2, 3, 4, 5, 6, 7, 8]);
    }

    #[test]
    fn rejects_non_blf() {
        assert!(read("x.blf", b"not blf").is_err());
    }

    #[test]
    fn bundled_demo_opens() {
        let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../examples/blf-demo/demo.blf");
        let bytes = std::fs::read(path).unwrap();
        let log = read("demo.blf", &bytes).unwrap();
        assert_eq!(log.frames[0].id.value(), 0x18FEF100);
        assert_eq!(log.payload(&log.frames[0]), [0x11, 0x22]);
    }
}
