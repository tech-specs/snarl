// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: 2026 tech-specs
//
// Graph files name input files. Relative paths are resolved against the folder
// that holds the graph, so examples work from any working directory.

use std::path::{Component, Path, PathBuf};

use crate::node::NodeKind;
use crate::wave::csv::Capture;

/// Resolves relative file settings against `base` (the graph file's folder).
/// Absolute paths are left alone. Empty paths stay empty.
pub fn resolve_kind(kind: &mut NodeKind, base: &Path) {
    match kind {
        NodeKind::CanLog { path } | NodeKind::DbcFile { path } => {
            *path = resolve_path(path, base);
        }
        NodeKind::WaveformFile { capture } => {
            resolve_capture(capture, base);
        }
        _ => {}
    }
}

/// Writes paths relative to `base` when they sit inside that folder.
pub fn relativize_kind(kind: &mut NodeKind, base: &Path) {
    match kind {
        NodeKind::CanLog { path } | NodeKind::DbcFile { path } => {
            *path = relativize_path(path, base);
        }
        NodeKind::WaveformFile { capture } => {
            capture.path = relativize_path(&capture.path, base);
            capture.second_path = relativize_path(&capture.second_path, base);
        }
        _ => {}
    }
}

fn resolve_capture(capture: &mut Capture, base: &Path) {
    capture.path = resolve_path(&capture.path, base);
    capture.second_path = resolve_path(&capture.second_path, base);
}

pub fn resolve_path(path: &Path, base: &Path) -> PathBuf {
    if path.as_os_str().is_empty() || path.is_absolute() {
        return path.to_path_buf();
    }
    if escapes_parent(path) {
        return path.to_path_buf();
    }
    base.join(path)
}

fn relativize_path(path: &Path, base: &Path) -> PathBuf {
    if path.as_os_str().is_empty() {
        return path.to_path_buf();
    }
    if let Ok(relative) = path.strip_prefix(base) {
        if !relative.as_os_str().is_empty() && !escapes_parent(relative) {
            return relative.to_path_buf();
        }
    }
    if path.is_absolute() {
        return path.to_path_buf();
    }
    path.to_path_buf()
}

/// Whether a relative path walks above its start with `..`.
fn escapes_parent(path: &Path) -> bool {
    let mut depth = 0i32;
    for component in path.components() {
        match component {
            Component::ParentDir => depth -= 1,
            Component::Normal(_) => depth += 1,
            Component::CurDir => {}
            Component::RootDir | Component::Prefix(_) => return true,
        }
        if depth < 0 {
            return true;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relative_paths_join_the_graph_folder() {
        let base = Path::new("/graphs");
        assert_eq!(
            resolve_path(Path::new("demo.log"), base),
            PathBuf::from("/graphs/demo.log")
        );
        assert_eq!(
            resolve_path(Path::new("/abs/demo.log"), base),
            PathBuf::from("/abs/demo.log")
        );
        assert_eq!(resolve_path(Path::new(""), base), PathBuf::from(""));
    }

    #[test]
    fn parent_traversal_is_left_unresolved() {
        let base = Path::new("/graphs");
        assert_eq!(
            resolve_path(Path::new("../secret.log"), base),
            PathBuf::from("../secret.log")
        );
    }

    #[test]
    fn paths_inside_the_folder_become_relative() {
        let base = Path::new("/graphs");
        assert_eq!(
            relativize_path(Path::new("/graphs/demo.log"), base),
            PathBuf::from("demo.log")
        );
        assert_eq!(
            relativize_path(Path::new("/elsewhere/demo.log"), base),
            PathBuf::from("/elsewhere/demo.log")
        );
    }

    #[test]
    fn already_relative_paths_inside_the_folder_are_stripped() {
        let base = Path::new("examples/can-demo");
        assert_eq!(
            relativize_path(Path::new("examples/can-demo/demo.log"), base),
            PathBuf::from("demo.log")
        );
    }

    #[test]
    fn load_save_load_does_not_double_relative_paths() {
        let base = Path::new("examples/can-demo");
        let stored = Path::new("demo.log");
        let resolved = resolve_path(stored, base);
        assert_eq!(resolved, PathBuf::from("examples/can-demo/demo.log"));
        let saved = relativize_path(&resolved, base);
        assert_eq!(saved, PathBuf::from("demo.log"));
        assert_eq!(resolve_path(&saved, base), resolved);
    }
}
