// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: 2026 tech-specs

use std::fs;
use std::path::PathBuf;

fn corpus_dirs() -> Vec<PathBuf> {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    vec![root.join("fuzz/corpus"), root.join("examples")]
}

#[test]
fn corpus_does_not_panic() {
    for dir in corpus_dirs() {
        if !dir.exists() {
            continue;
        }
        walk(&dir);
    }
}

fn walk(dir: &PathBuf) {
    let entries = fs::read_dir(dir).unwrap();
    for entry in entries {
        let path = entry.unwrap().path();
        if path.is_dir() {
            walk(&path);
            continue;
        }
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if name.ends_with(".md") || name == "LICENSE" || name.ends_with(".ron") {
            // Graphs are loaded separately; skip huge README walks of licenses.
            if name.ends_with(".md") || name == "LICENSE" {
                continue;
            }
        }
        let bytes = fs::read(&path).unwrap();
        snarl_core::fuzz::consume(&bytes);
        if name.ends_with(".ron") {
            snarl_core::storage::load(&path).expect(name);
        }
    }
}

#[test]
fn vendor_csvs_parse() {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples/vendor-csv");
    for name in [
        "rigol_ds1054z.csv",
        "siglent_sds.csv",
        "keysight_infiniiVision.csv",
        "saleae_logic.csv",
    ] {
        let bytes = fs::read(dir.join(name)).unwrap();
        snarl_core::wave::csv::Capture::default()
            .parse(&bytes, None)
            .unwrap_or_else(|e| panic!("{name}: {e}"));
    }
}
