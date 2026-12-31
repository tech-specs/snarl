// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: 2026 tech-specs
//
// Entry point for fuzz targets and the malformed corpus test. Never panics
// on input; every parser returns Result.

use crate::can::{dbc, log};
use crate::readers;
use crate::storage;
use crate::wave::csv::Capture;

/// Upper bound so a fuzzer cannot spend forever on one blob.
const MAX_FUZZ_BYTES: usize = 4 * 1024 * 1024;

/// Feeds `bytes` to every file parser. The return value is ignored; the
/// contract is that this function does not panic.
pub fn consume(bytes: &[u8]) {
    if bytes.len() > MAX_FUZZ_BYTES {
        return;
    }
    let name = "fuzz.bin";
    let _ = readers::inspect(name, bytes);
    let _ = readers::probe(bytes, name);
    let _ = readers::load_any(name, bytes);
    let _ = log::parse(bytes);
    let _ = dbc::Database::parse(bytes);
    let _ = Capture::default().parse(bytes, None);
    let _ = readers::blf::read(name, bytes);
    let _ = readers::sr::read(name, bytes);
    if let Ok(text) = std::str::from_utf8(bytes) {
        let _ = storage::parse(text);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_and_junk_do_not_panic() {
        for sample in [
            &b""[..],
            b"\0\0\0\0",
            b"PK\x03\x04",
            b"LOGG",
            b"(0.0) can0 1#00\n",
            b"version: 1",
            b"BO_ 1 x: 8 Vector__",
            b"Time,CH1\n0,1\n",
        ] {
            consume(sample);
        }
    }
}
