// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: 2026 tech-specs
//
// sigrok .sr session files: a ZIP of metadata plus sample chunks. The
// container is read with the MIT `zip` crate. No libsigrok code is used.
// Format reference: https://sigrok.org/wiki/File_format:Sigrok

use std::collections::BTreeMap;
use std::io::{Cursor, Read, Write};

use zip::read::ZipReadOptions;
use zip::write::SimpleFileOptions;
use zip::{ZipArchive, ZipWriter};

use crate::wave::{Channel, Waveform, MAX_SAMPLES};

const MAX_ENTRIES: usize = 256;
const MAX_UNCOMPRESSED: u64 = 64 << 20;
const MAX_RATIO: u64 = 100;
const MAX_ENTRY_BYTES: u64 = 32 << 20;

pub fn looks_like(head: &[u8]) -> bool {
    head.len() >= 4 && &head[..4] == b"PK\x03\x04"
}

pub fn read(name: &str, bytes: &[u8]) -> Result<Waveform, String> {
    if !looks_like(bytes) {
        return Err(format!("{name} is not a ZIP/.sr archive"));
    }
    let mut archive = ZipArchive::new(Cursor::new(bytes)).map_err(|e| format!(".sr zip: {e}"))?;
    archive
        .validate_header_consistency()
        .map_err(|e| format!(".sr zip headers: {e}"))?;
    if archive.len() > MAX_ENTRIES {
        return Err(format!(
            "the archive has {} entries; at most {MAX_ENTRIES} are allowed",
            archive.len()
        ));
    }

    let mut files: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    let mut total = 0u64;
    let options = ZipReadOptions::new().enforce_header_consistency(true);
    for i in 0..archive.len() {
        let mut file = archive
            .by_index_with_options(i, options.clone())
            .map_err(|e| format!(".sr zip: {e}"))?;
        if file.is_symlink() {
            return Err("the archive contains a symlink, which is refused".to_owned());
        }
        if file.enclosed_name().is_none() {
            return Err("refusing archive path that is not enclosed".to_owned());
        }
        let name = file
            .name()
            .map_err(|e| format!(".sr zip: {e}"))?
            .replace('\\', "/");
        if name.starts_with('/') || name.contains("..") {
            return Err(format!("refusing archive path {name}"));
        }
        let uncompressed = file.size();
        let compressed = file.compressed_size().max(1);
        if uncompressed > MAX_ENTRY_BYTES {
            return Err(format!("archive entry {name} is larger than the limit"));
        }
        if uncompressed / compressed > MAX_RATIO {
            return Err(format!("archive entry {name} compresses too well; refused"));
        }
        total = total.saturating_add(uncompressed);
        if total > MAX_UNCOMPRESSED {
            return Err("the archive unpacks to more than 64 MiB; refused".to_owned());
        }
        if file.is_dir() {
            continue;
        }
        let mut data = Vec::new();
        file.by_ref()
            .take(MAX_ENTRY_BYTES.saturating_add(1))
            .read_to_end(&mut data)
            .map_err(|e| format!(".sr zip read: {e}"))?;
        let read = data.len() as u64;
        if read > MAX_ENTRY_BYTES {
            return Err(format!("archive entry {name} is larger than the limit"));
        }
        if read != uncompressed {
            return Err(format!(
                "archive entry {name} size does not match the header"
            ));
        }
        files.insert(name, data);
    }

    let metadata = files
        .get("metadata")
        .ok_or_else(|| "the .sr file has no metadata".to_owned())?;
    let meta = String::from_utf8_lossy(metadata);
    parse_session(&meta, &files)
}

fn parse_session(meta: &str, files: &BTreeMap<String, Vec<u8>>) -> Result<Waveform, String> {
    let mut samplerate_hz = 0.0f64;
    let mut analog: Vec<(String, String)> = Vec::new();
    let mut logic_file = None;
    let mut logic_probes = Vec::new();
    let mut unitsize = 1usize;
    let mut analog_index = 0usize;
    for line in meta.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('[') {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim();
        let value = value.trim();
        if key.eq_ignore_ascii_case("samplerate") {
            samplerate_hz = parse_rate(value)?;
        } else if key.eq_ignore_ascii_case("unitsize") {
            unitsize = value.parse().unwrap_or(1).max(1);
        } else if key.eq_ignore_ascii_case("capturefile") {
            logic_file = Some(value.to_owned());
        } else if let Some(rest) = key.strip_prefix("analog") {
            analog_index = rest.parse().unwrap_or(analog_index + 1);
            analog.push((value.to_owned(), format!("analog-1-{analog_index}")));
        } else if let Some(rest) = key.strip_prefix("probe") {
            let bit = rest.parse::<usize>().unwrap_or(1).saturating_sub(1).min(63);
            logic_probes.push((bit, value.to_owned()));
        }
    }
    if samplerate_hz <= 0.0 {
        return Err("the .sr metadata has no samplerate".to_owned());
    }
    let step_s = 1.0 / samplerate_hz;

    if !analog.is_empty() {
        let mut channels = Vec::new();
        for (name, stem) in &analog {
            let data = analog_bytes(files, stem)?;
            let volts = analog_volts(&data)?;
            channels.push(Channel::new(name.clone(), volts));
        }
        let mut iter = channels.into_iter();
        let first = iter.next().ok_or("no analog channel")?;
        let second = iter.next();
        let names = analog.iter().map(|(n, _)| n.clone()).collect();
        return Waveform::new(0.0, step_s, first, second, [names, Vec::new()]);
    }

    if let Some(stem) = logic_file {
        let data = concat_chunks(files, &stem)?;
        let (bit, name) = logic_probes
            .first()
            .cloned()
            .unwrap_or((0, "logic".to_owned()));
        let volts = logic_to_volts(&data, unitsize, bit)?;
        let channel = Channel::new(name, volts);
        return Waveform::new(0.0, step_s, channel, None, Default::default());
    }
    Err("the .sr file has neither analog nor logic samples".to_owned())
}

fn analog_bytes(files: &BTreeMap<String, Vec<u8>>, stem: &str) -> Result<Vec<u8>, String> {
    concat_chunks(files, stem)
}

fn concat_chunks(files: &BTreeMap<String, Vec<u8>>, stem: &str) -> Result<Vec<u8>, String> {
    let mut names: Vec<&String> = files.keys().filter(|n| chunk_belongs(n, stem)).collect();
    names.sort_by_key(|n| chunk_index(n, stem));
    if names.is_empty() {
        return Err(format!("no sample chunks named {stem}"));
    }
    let mut out = Vec::new();
    for name in names {
        if let Some(bytes) = files.get(name) {
            out.extend_from_slice(bytes);
        }
    }
    Ok(out)
}

fn chunk_belongs(name: &str, stem: &str) -> bool {
    name == stem || name.starts_with(&format!("{stem}-"))
}

fn chunk_index(name: &str, stem: &str) -> u32 {
    name.strip_prefix(stem)
        .and_then(|rest| rest.strip_prefix('-'))
        .and_then(|rest| rest.split('-').next())
        .and_then(|n| n.parse().ok())
        .unwrap_or(0)
}

fn analog_volts(data: &[u8]) -> Result<Vec<f32>, String> {
    if data.len() / 4 > MAX_SAMPLES {
        return Err(format!(
            "the capture has {} samples; at most {MAX_SAMPLES} are allowed",
            data.len() / 4
        ));
    }
    if data.len().is_multiple_of(4) && data.len() >= 8 {
        let mut volts = Vec::with_capacity(data.len() / 4);
        for chunk in data.chunks_exact(4) {
            let bits = u32::from_le_bytes(chunk.try_into().unwrap());
            let value = f32::from_bits(bits);
            if value.is_finite() {
                volts.push(value);
            } else {
                return Err("analog samples are not finite".to_owned());
            }
        }
        return Ok(volts);
    }
    Err("analog chunk size is not a multiple of 4 bytes".to_owned())
}

fn logic_to_volts(data: &[u8], unitsize: usize, bit: usize) -> Result<Vec<f32>, String> {
    let samples = data.len() / unitsize.max(1);
    if samples > MAX_SAMPLES {
        return Err(format!(
            "the capture has {samples} samples; at most {MAX_SAMPLES} are allowed"
        ));
    }
    let mut volts = Vec::new();
    for sample in data.chunks(unitsize) {
        let mut word = 0u64;
        for (i, b) in sample.iter().take(8).enumerate() {
            word |= u64::from(*b) << (8 * i);
        }
        let high = if bit < 64 { (word >> bit) & 1 } else { 0 };
        volts.push(if high == 1 { 3.3 } else { 0.0 });
    }
    if volts.len() < 2 {
        return Err("the logic capture is too short".to_owned());
    }
    Ok(volts)
}

fn parse_rate(text: &str) -> Result<f64, String> {
    let text = text.trim().replace(['_', ' '], "");
    let lower = text.to_ascii_lowercase();
    let (number, factor) = if let Some(rest) = lower.strip_suffix("mhz") {
        (rest, 1e6)
    } else if let Some(rest) = lower.strip_suffix("khz") {
        (rest, 1e3)
    } else if let Some(rest) = lower.strip_suffix("hz") {
        (rest, 1.0)
    } else {
        (lower.as_str(), 1.0)
    };
    number
        .parse::<f64>()
        .ok()
        .filter(|v| v.is_finite() && *v > 0.0)
        .map(|v| v * factor)
        .ok_or_else(|| format!("bad samplerate {text}"))
}

/// A tiny analog session for tests and the bundled demo.
pub fn synthetic_demo() -> Vec<u8> {
    let mut samples = Vec::new();
    for i in 0..64 {
        let v = if i % 8 < 4 { 0.0f32 } else { 3.3 };
        samples.extend_from_slice(&v.to_le_bytes());
    }
    archive(&[
        (
            "metadata",
            b"[device 1]\nsamplerate=1 MHz\nanalog1=CH1\nanalog2=CH2\n",
        ),
        ("analog-1-1-1", samples.as_slice()),
        ("analog-1-2-1", samples.as_slice()),
    ])
}

fn archive(files: &[(&str, &[u8])]) -> Vec<u8> {
    archive_with(files, zip::CompressionMethod::Stored)
}

#[cfg(test)]
fn archive_deflated(files: &[(&str, &[u8])]) -> Vec<u8> {
    archive_with(files, zip::CompressionMethod::Deflated)
}

fn archive_with(files: &[(&str, &[u8])], method: zip::CompressionMethod) -> Vec<u8> {
    let mut cursor = Cursor::new(Vec::new());
    {
        let mut zip = ZipWriter::new(&mut cursor);
        let options = SimpleFileOptions::default().compression_method(method);
        for (name, data) in files {
            zip.start_file(*name, options).unwrap();
            zip.write_all(data).unwrap();
        }
        zip.finish().unwrap();
    }
    cursor.into_inner()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn analog_session_becomes_a_waveform() {
        let mut samples = Vec::new();
        for v in [0.0f32, 1.0, 2.0, 3.0] {
            samples.extend_from_slice(&v.to_le_bytes());
        }
        let meta = b"[device 1]\nsamplerate=1 MHz\nanalog1=CH1\n";
        let bytes = archive(&[
            ("metadata", meta.as_slice()),
            ("analog-1-1-1", samples.as_slice()),
        ]);
        let wave = read("demo.sr", &bytes).unwrap();
        assert!((wave.step_s - 1e-6).abs() < 1e-12);
        assert_eq!(wave.samples(), 4);
    }

    #[test]
    fn path_traversal_is_refused() {
        let bytes = archive(&[("../etc/passwd", b"nope")]);
        assert!(read("x.sr", &bytes).is_err());
    }

    #[test]
    fn inconsistent_local_and_central_headers_are_refused() {
        let mut good = archive(&[("metadata", b"[device 1]\nsamplerate=1 Hz\nanalog1=CH1\n")]);
        // Local file header name sits 30 bytes after the PK\x03\x04 signature.
        // Flip one byte so it disagrees with the central directory.
        let lfh_name = 30;
        if good.len() > lfh_name {
            good[lfh_name] ^= 0x01;
        }
        let error = read("cloak.sr", &good).unwrap_err();
        assert!(
            error.contains("headers") || error.contains("zip"),
            "{error}"
        );
    }

    #[test]
    fn synthetic_demo_opens() {
        let wave = read("demo.sr", &synthetic_demo()).unwrap();
        assert!(wave.samples() >= 2);
    }

    #[test]
    fn bundled_demo_sr_opens() {
        let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../examples/sigrok-demo/demo.sr");
        let bytes = std::fs::read(&path).expect("examples/sigrok-demo/demo.sr");
        let wave = read("demo.sr", &bytes).unwrap();
        assert!(wave.samples() >= 2);
    }

    #[test]
    fn zip_limits_match_the_documented_caps() {
        assert_eq!(MAX_ENTRIES, 256);
        assert_eq!(MAX_UNCOMPRESSED, 64 << 20);
        assert_eq!(MAX_RATIO, 100);
        assert_eq!(MAX_ENTRY_BYTES, 32 << 20);
    }

    #[test]
    fn entry_count_limit_is_256() {
        let mut samples = Vec::new();
        for v in [0.0f32, 1.0] {
            samples.extend_from_slice(&v.to_le_bytes());
        }
        let names: Vec<String> = (0..254).map(|i| format!("pad-{i}")).collect();
        let mut files: Vec<(&str, &[u8])> = vec![
            ("metadata", b"[device 1]\nsamplerate=1 Hz\nanalog1=CH1\n"),
            ("analog-1-1-1", samples.as_slice()),
        ];
        for name in &names {
            files.push((name.as_str(), b"x".as_slice()));
        }
        assert_eq!(files.len(), MAX_ENTRIES);
        let wave = read("max.sr", &archive(&files)).unwrap();
        assert!(wave.samples() >= 2);
    }

    #[test]
    fn more_than_256_entries_are_refused() {
        let names: Vec<String> = (0..(MAX_ENTRIES + 1)).map(|i| format!("e-{i}")).collect();
        let files: Vec<(&str, &[u8])> = names
            .iter()
            .map(|name| (name.as_str(), b"x".as_slice()))
            .collect();
        let error = read("too-many.sr", &archive(&files)).unwrap_err();
        assert!(error.contains("256"), "{error}");
    }

    #[test]
    fn entry_over_32_mib_is_refused() {
        let big = vec![0u8; (MAX_ENTRY_BYTES as usize) + 1];
        let error = read("big.sr", &archive(&[("blob", big.as_slice())])).unwrap_err();
        assert!(error.contains("larger than the limit"), "{error}");
    }

    #[test]
    fn total_over_64_mib_is_refused() {
        let chunk = vec![0u8; 22 << 20];
        let error = read(
            "huge.sr",
            &archive(&[
                ("a", chunk.as_slice()),
                ("b", chunk.as_slice()),
                ("c", chunk.as_slice()),
            ]),
        )
        .unwrap_err();
        assert!(error.contains("64 MiB"), "{error}");
    }

    #[test]
    fn compression_ratio_over_100_is_refused() {
        let zeros = vec![0u8; 200_000];
        let error = read("bomb.sr", &archive_deflated(&[("blob", zeros.as_slice())])).unwrap_err();
        assert!(error.contains("compresses too well"), "{error}");
    }

    #[test]
    fn lying_uncompressed_size_is_refused() {
        let payload = vec![0u8; 64];
        let mut bytes = archive(&[("blob", payload.as_slice())]);
        set_declared_uncompressed_size(&mut bytes, 8);
        let error = read("lie.sr", &bytes).unwrap_err();
        assert!(
            error.contains("does not match the header")
                || error.contains("larger than the limit")
                || error.contains("declared uncompressed size"),
            "{error}"
        );
    }

    fn set_declared_uncompressed_size(zip: &mut [u8], size: u32) {
        let le = size.to_le_bytes();
        let mut i = 0;
        while i + 26 <= zip.len() {
            if &zip[i..i + 4] == b"PK\x03\x04" {
                zip[i + 22..i + 26].copy_from_slice(&le);
                i += 30;
                continue;
            }
            if i + 28 <= zip.len() && &zip[i..i + 4] == b"PK\x01\x02" {
                zip[i + 24..i + 28].copy_from_slice(&le);
                i += 46;
                continue;
            }
            i += 1;
        }
    }

    #[test]
    fn chunks_join_in_numeric_order() {
        let mut s2 = Vec::new();
        let mut s10 = Vec::new();
        for v in [0.0f32, 1.0] {
            s2.extend_from_slice(&v.to_le_bytes());
        }
        for v in [2.0f32, 3.0] {
            s10.extend_from_slice(&v.to_le_bytes());
        }
        let bytes = archive(&[
            ("metadata", b"[device 1]\nsamplerate=1 Hz\nanalog1=CH1\n"),
            ("analog-1-1-10", s10.as_slice()),
            ("analog-1-1-2", s2.as_slice()),
        ]);
        let wave = read("order.sr", &bytes).unwrap();
        assert_eq!(wave.samples(), 4);
        assert!((wave.difference(0) - 0.0).abs() < f32::EPSILON);
        assert!((wave.difference(2) - 2.0).abs() < f32::EPSILON);
    }

    #[test]
    fn analog_channel_stems_do_not_share_a_prefix() {
        let mut ch1 = Vec::new();
        let mut ch10 = Vec::new();
        for v in [1.0f32, 1.0] {
            ch1.extend_from_slice(&v.to_le_bytes());
        }
        for v in [9.0f32, 9.0] {
            ch10.extend_from_slice(&v.to_le_bytes());
        }
        let bytes = archive(&[
            ("metadata", b"[device 1]\nsamplerate=1 Hz\nanalog1=CH1\n"),
            ("analog-1-1-1", ch1.as_slice()),
            ("analog-1-10-1", ch10.as_slice()),
        ]);
        let wave = read("prefix.sr", &bytes).unwrap();
        assert_eq!(wave.samples(), 2);
        assert!((wave.difference(0) - 1.0).abs() < f32::EPSILON);
    }

    #[test]
    fn logic_reads_the_listed_probe_bit() {
        let samples = [0b10u8, 0b10];
        let bytes = archive(&[
            (
                "metadata",
                b"[device 1]\nsamplerate=1 Hz\nunitsize=1\ncapturefile=logic-1\nprobe2=D1\n",
            ),
            ("logic-1-1", &samples),
        ]);
        let wave = read("logic.sr", &bytes).unwrap();
        assert!((wave.difference(0) - 3.3).abs() < 0.01);
    }
}
