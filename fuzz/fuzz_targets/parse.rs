#![no_main]
// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: 2026 tech-specs

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    snarl_core::fuzz::consume(data);
});
