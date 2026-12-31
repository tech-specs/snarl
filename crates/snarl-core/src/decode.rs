// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: 2026 tech-specs
//
// Headless decode of a capture file. Built-in only; no plugins.

use crate::can::receive;
use crate::export::{self, FrameFormat};
use crate::io::{read_file, MAX_DATA_FILE_BYTES};
use crate::readers;
use crate::uart::{self, UartOptions};
use crate::wave::csv::Capture;
use crate::wave::reception::Reading;
use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Protocol {
    Can,
    Uart,
}

impl Protocol {
    pub fn parse(name: &str) -> Option<Self> {
        Some(match name {
            "can" => Self::Can,
            "uart" => Self::Uart,
            _ => return None,
        })
    }
}

pub fn capture_file(
    path: &Path,
    protocol: Protocol,
    bitrate: Option<u32>,
    format: FrameFormat,
) -> Result<String, String> {
    let bytes = read_file(path, MAX_DATA_FILE_BYTES)?;
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("capture");
    match protocol {
        Protocol::Can => {
            let loaded = readers::load_any(name, &bytes)?;
            match loaded {
                readers::Loaded::Frames(log) => Ok(export::frames(&log, format)),
                readers::Loaded::Waveform(wave) => {
                    let bit_rate = bitrate.unwrap_or(500_000);
                    let reading = Reading {
                        interface: crate::wave::reception::Interface::ClassicCan { bit_rate },
                        sample_point: 80,
                        invert: false,
                    };
                    let reception = reading.read(&wave)?;
                    Ok(export::frames(&reception.frames, format))
                }
            }
        }
        Protocol::Uart => {
            let loaded = readers::load_any(name, &bytes)?;
            let wave = match loaded {
                readers::Loaded::Waveform(wave) => wave,
                readers::Loaded::Frames(_) => {
                    return Err("UART decode needs a waveform, not a CAN log".to_owned())
                }
            };
            let options = UartOptions {
                baud: bitrate,
                invert: false,
            };
            let decoded = uart::decode(&wave, options)?;
            Ok(decoded.report().to_csv())
        }
    }
}

/// Used by Repair Frames when the input is already a waveform.
#[allow(dead_code)]
pub fn classic_can(waveform: &crate::wave::Waveform, bit_rate: u32) -> Result<String, String> {
    let reception = receive::read(waveform, bit_rate, 80, false)?;
    Ok(reception.summary())
}

/// CSV helper so `snarl inspect` can mention the capture layout.
pub fn probe_csv(bytes: &[u8]) -> Result<String, String> {
    let wave = Capture::default().parse(bytes, None)?;
    Ok(wave.summary())
}
