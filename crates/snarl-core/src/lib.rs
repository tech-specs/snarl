// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: 2026 tech-specs
//
// Snarl core: graph, model, storage, readers, decoders and analysis.
// GraphDocument still uses egui-snarl as its in-memory graph (ADR-0001).
// Nothing here opens a window or talks on a bus.

pub mod can;
pub mod command;
pub mod decode;
pub mod document;
pub mod eval;
pub mod export;
pub mod fuzz;
pub mod io;
pub mod j1939;
pub mod node;
pub mod paths;
pub mod readers;
pub mod signal;
pub mod storage;
pub mod table;
pub mod uart;
pub mod wave;

pub use command::{Command, PlacedNode};
pub use document::GraphDocument;
pub use eval::{EvalError, Evaluator, Results};
pub use io::{read_file, FileSource, PathSource, ReadError, MAX_DATA_FILE_BYTES, MAX_GRAPH_BYTES};
pub use node::{NodeInstance, NodeKey, NodeKind, PortType, Value, Wire};
pub use storage::StorageError;

use std::path::PathBuf;

/// Folder of bundled examples, next to the binary in a release archive, or
/// the repository `examples/` when running from a checkout.
pub fn bundled_examples() -> PathBuf {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let next = dir.join("examples");
            if next.is_dir() {
                return next;
            }
        }
    }
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join("examples")
}
