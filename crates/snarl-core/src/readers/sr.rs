// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: 2026 tech-specs
//
// sigrok .sr session files: a ZIP of metadata plus sample chunks. The
// container is read with the MIT `zip` crate. No libsigrok code is used.
// Format reference: https://sigrok.org/wiki/File_format:Sigrok

use std::collections::BTreeMap;
use std::io::{Cursor, Read, Write};

use zip::write::SimpleFileOptions;
use zip::{ZipArchive, ZipWriter};

use crate::wave::{Channel, Waveform};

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
    if archive.len() > MAX_ENTRIES {
        return Err(format!(
            "the archive has {} entries; at most {MAX_ENTRIES} are allowed",
            archive.len()
        ));
    }

    let mut files: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    let mut total = 0u64;
    for i in 0..archive.len() {
        let mut file = archive.by_index(i).map_err(|e| format!(".sr zip: {e}"))?;
        if file.is_symlink() {
            return Err("the archive contains a symlink, which is refused".to_owned());
        }
        let name = file.name().replace('\\', "/");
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
        file.read_to_end(&mut data)
            .map_err(|e| format!(".sr zip read: {e}"))?;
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
            let _ = rest;
            logic_probes.push(value.to_owned());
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
        let volts = logic_to_volts(&data, unitsize, logic_probes.len().max(1))?;
        let name = logic_probes
            .first()
            .cloned()
            .unwrap_or_else(|| "logic".to_owned());
        let channel = Channel::new(name, volts);
        return Waveform::new(0.0, step_s, channel, None, Default::default());
    }
    Err("the .sr file has neither analog nor logic samples".to_owned())
}

fn analog_bytes(files: &BTreeMap<String, Vec<u8>>, stem: &str) -> Result<Vec<u8>, String> {
    concat_chunks(files, stem)
}

fn concat_chunks(files: &BTreeMap<String, Vec<u8>>, stem: &str) -> Result<Vec<u8>, String> {
    let mut names: Vec<&String> = files
        .keys()
        .filter(|n| n == &stem || n.starts_with(&format!("{stem}-")) || n.starts_with(stem))
        .collect();
    names.sort();
    if names.is_empty() {
        // analog-1-1-1 style
        names = files.keys().filter(|n| n.contains(stem)).collect();
        names.sort();
    }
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

fn analog_volts(data: &[u8]) -> Result<Vec<f32>, String> {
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

fn logic_to_volts(data: &[u8], unitsize: usize, probes: usize) -> Result<Vec<f32>, String> {
    let mut volts = Vec::new();
    for sample in data.chunks(unitsize) {
        let mut word = 0u64;
        for (i, b) in sample.iter().take(8).enumerate() {
            word |= u64::from(*b) << (8 * i);
        }
        let bit = word & 1;
        let _ = probes;
        volts.push(if bit == 1 { 3.3 } else { 0.0 });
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
    let mut cursor = Cursor::new(Vec::new());
    {
        let mut zip = ZipWriter::new(&mut cursor);
        let options =
            SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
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
    fn synthetic_demo_opens() {
        let wave = read("demo.sr", &synthetic_demo()).unwrap();
        assert!(wave.samples() >= 2);
    }
}
