// Versioned save format (RON).
//
// Files hold only application-owned types, so egui-snarl can change its
// internals without breaking saved graphs.

use std::fmt;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use egui::Pos2;
use serde::{Deserialize, Serialize};

use crate::command::{Command, PlacedNode};
use crate::document::{CommandError, GraphDocument};
use crate::node::{NodeKey, NodeKind, Wire};

/// Bump on any incompatible change, and migrate older versions in [`parse`].
/// Version 2 added the CAN nodes, version 3 the waveform nodes, version 4
/// those that read frames from waveforms, and version 5 J1939 PGN and UART
/// decode. Files of earlier versions are valid as they are.
const VERSION: u32 = 5;
const OLDEST_VERSION: u32 = 1;

#[derive(Debug)]
pub enum StorageError {
    Io(io::Error),
    Format(String),
    UnsupportedVersion(u32),
    InvalidGraph(CommandError),
}

impl fmt::Display for StorageError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            StorageError::Io(error) => error.fmt(f),
            StorageError::Format(message) => write!(f, "not a valid graph file: {message}"),
            StorageError::UnsupportedVersion(version) => write!(
                f,
                "file version {version} is not supported (expected {OLDEST_VERSION} to {VERSION})"
            ),
            StorageError::InvalidGraph(error) => write!(f, "invalid graph: {error}"),
        }
    }
}

impl std::error::Error for StorageError {}

impl From<io::Error> for StorageError {
    fn from(error: io::Error) -> Self {
        StorageError::Io(error)
    }
}

#[derive(Deserialize)]
struct Header {
    version: u32,
}

#[derive(Serialize, Deserialize)]
struct GraphFile {
    version: u32,
    nodes: Vec<SavedNode>,
    wires: Vec<Wire>,
}

#[derive(Serialize, Deserialize)]
struct SavedNode {
    key: NodeKey,
    kind: NodeKind,
    pos: (f32, f32),
    open: bool,
}

pub fn save(doc: &GraphDocument, path: &Path) -> Result<(), StorageError> {
    Ok(write_atomic(
        path,
        serialize(doc, path.parent())?.as_bytes(),
    )?)
}

/// Writes next to the target and renames, so a failure keeps the old file.
pub fn write_atomic(path: &Path, content: &[u8]) -> io::Result<()> {
    let mut temp_name = path.as_os_str().to_owned();
    temp_name.push(format!(".{}.tmp", std::process::id()));
    let temp = PathBuf::from(temp_name);
    let written = fs::File::create_new(&temp).and_then(|mut file| {
        file.write_all(content)?;
        file.sync_all()
    });
    match written.and_then(|()| fs::rename(&temp, path)) {
        Ok(()) => Ok(()),
        Err(error) => {
            if error.kind() != io::ErrorKind::AlreadyExists {
                let _ = fs::remove_file(&temp);
            }
            Err(error)
        }
    }
}

pub fn load(path: &Path) -> Result<GraphDocument, StorageError> {
    let bytes =
        crate::io::read_file(path, crate::io::MAX_GRAPH_BYTES).map_err(StorageError::Format)?;
    let text = String::from_utf8(bytes).map_err(|e| StorageError::Format(e.to_string()))?;
    parse_at(&text, path.parent())
}

fn serialize(doc: &GraphDocument, base: Option<&Path>) -> Result<String, StorageError> {
    let file = GraphFile {
        version: VERSION,
        nodes: doc
            .nodes()
            .into_iter()
            .map(|mut node| {
                if let Some(base) = base {
                    crate::paths::relativize_kind(&mut node.kind, base);
                }
                SavedNode {
                    key: node.key,
                    kind: node.kind,
                    pos: node.pos.into(),
                    open: node.open,
                }
            })
            .collect(),
        wires: doc.wires(),
    };
    ron::ser::to_string_pretty(&file, ron::ser::PrettyConfig::default())
        .map_err(|e| StorageError::Format(e.to_string()))
}

pub(crate) fn parse(text: &str) -> Result<GraphDocument, StorageError> {
    parse_at(text, None)
}

fn parse_at(text: &str, base: Option<&Path>) -> Result<GraphDocument, StorageError> {
    let format_error = |e: ron::error::SpannedError| StorageError::Format(e.to_string());
    // Read the version first: other versions may not match `GraphFile`.
    let header: Header = ron::from_str(text).map_err(format_error)?;
    if !(OLDEST_VERSION..=VERSION).contains(&header.version) {
        return Err(StorageError::UnsupportedVersion(header.version));
    }
    let file: GraphFile = ron::from_str(text).map_err(format_error)?;

    let mut doc = GraphDocument::default();
    for node in file.nodes {
        let pos = Pos2::from(node.pos);
        if !pos.is_finite() {
            return Err(StorageError::Format("node position is not finite".into()));
        }
        let mut kind = node.kind;
        if let Some(base) = base {
            crate::paths::resolve_kind(&mut kind, base);
        }
        doc.execute(Command::AddNode(PlacedNode {
            key: node.key,
            kind,
            pos,
            open: node.open,
        }))
        .map_err(StorageError::InvalidGraph)?;
    }
    let wire_count = file.wires.len();
    for wire in file.wires {
        doc.execute(Command::Connect(wire))
            .map_err(StorageError::InvalidGraph)?;
    }
    // Connecting replaces, so a shortfall means two wires shared an input.
    if doc.wires().len() != wire_count {
        return Err(StorageError::Format(
            "an input has more than one wire".into(),
        ));
    }
    doc.clear_history();
    Ok(doc)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"(
        version: 1,
        nodes: [
            (key: (3), kind: TextInput(value: "hi"), pos: (1.0, 2.0), open: true),
            (key: (7), kind: Sha256, pos: (3.0, 4.0), open: false),
        ],
        wires: [(from: (3), output: 0, to: (7), input: 0)],
    )"#;

    #[test]
    fn round_trips() {
        let mut doc = parse(SAMPLE).unwrap();
        assert!(!doc.can_undo());
        assert_eq!(doc.new_key(), NodeKey(8));
        let text = serialize(&doc, None).unwrap();
        assert_eq!(serialize(&parse(&text).unwrap(), None).unwrap(), text);
        assert!(!doc.nodes()[1].open);
    }

    #[test]
    fn every_kind_round_trips() {
        let mut doc = GraphDocument::default();
        for kind in NodeKind::library().into_iter().flat_map(|(_, kinds)| kinds) {
            let key = doc.new_key();
            doc.execute(Command::AddNode(PlacedNode {
                key,
                kind,
                pos: Pos2::ZERO,
                open: true,
            }))
            .unwrap();
        }
        let text = serialize(&doc, None).unwrap();
        assert!(text.contains("version: 5"));
        let kinds = |doc: &GraphDocument| -> Vec<NodeKind> {
            doc.nodes().into_iter().map(|n| n.kind).collect()
        };
        assert_eq!(kinds(&parse(&text).unwrap()), kinds(&doc));
    }

    #[test]
    fn rejects_bad_files() {
        let error = |from: &str, to: &str| {
            assert!(SAMPLE.contains(from));
            parse(&SAMPLE.replace(from, to)).err().unwrap()
        };
        assert!(matches!(
            parse("(version: 6, something_new: [1])").err().unwrap(),
            StorageError::UnsupportedVersion(6)
        ));
        assert!(matches!(
            error("key: (7)", "key: (3)"),
            StorageError::InvalidGraph(CommandError::DuplicateNode(_))
        ));
        assert!(matches!(
            error("to: (7)", "to: (9)"),
            StorageError::InvalidGraph(CommandError::UnknownNode(_))
        ));
        assert!(matches!(error("1.0", "NaN"), StorageError::Format(_)));
        assert!(matches!(
            error(
                "input: 0)]",
                "input: 0), (from: (3), output: 0, to: (7), input: 0)]"
            ),
            StorageError::Format(_)
        ));
        assert!(parse("not a graph").is_err());
    }

    #[test]
    fn each_format_version_fixture_loads() {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
        for version in OLDEST_VERSION..=VERSION {
            let path = dir.join(format!("graph-v{version}.ron"));
            let text = fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path:?}: {e}"));
            let header: Header = ron::from_str(&text).unwrap_or_else(|e| panic!("{path:?}: {e}"));
            assert_eq!(header.version, version, "{path:?}");
            let doc = load(&path).unwrap_or_else(|e| panic!("{path:?}: {e}"));
            assert!(
                !doc.nodes().is_empty(),
                "fixture {path:?} must contain at least one node"
            );
        }
    }

    #[test]
    fn saves_over_existing_file_without_leftovers() {
        let dir = std::env::temp_dir().join(format!("snarl-test-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("graph.ron");
        let doc = parse(SAMPLE).unwrap();
        save(&GraphDocument::default(), &path).unwrap();
        save(&doc, &path).unwrap();
        assert_eq!(load(&path).unwrap().nodes().len(), 2);
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
        fs::remove_dir_all(&dir).unwrap();
    }
}
