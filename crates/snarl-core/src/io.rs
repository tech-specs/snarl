// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: 2026 tech-specs
//
// Read-only access to untrusted files. Size is checked before the bytes are
// allocated.

use std::fmt;
use std::io;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

/// Larger data files would not fit in memory comfortably once parsed.
pub const MAX_DATA_FILE_BYTES: u64 = 2 << 30;
/// Graph files are text. A 16 MiB cap is well above any honest save.
pub const MAX_GRAPH_BYTES: u64 = 16 << 20;

#[derive(Debug)]
pub enum ReadError {
    Io { path: PathBuf, source: io::Error },
    NotAFile(PathBuf),
    TooLarge { path: PathBuf, size: u64, max: u64 },
}

impl fmt::Display for ReadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ReadError::Io { path, source } => write!(f, "{}: {source}", path.display()),
            ReadError::NotAFile(path) => write!(f, "{} is not a file", path.display()),
            ReadError::TooLarge { path, size, max } => {
                write!(
                    f,
                    "{} is {size} bytes, which is over the {} byte limit",
                    path.display(),
                    max
                )
            }
        }
    }
}

impl std::error::Error for ReadError {}

/// Read-only access to an input. Implementations enforce size limits before
/// reading.
pub trait FileSource {
    fn name(&self) -> &str;
    fn len(&self) -> u64;
    fn is_empty(&self) -> bool {
        self.len() == 0
    }
    fn read_all(&self, max_bytes: u64) -> Result<Vec<u8>, ReadError>;
}

/// A regular file on disk.
pub struct PathSource {
    path: PathBuf,
    len: u64,
}

impl PathSource {
    pub fn open(path: impl Into<PathBuf>) -> Result<Self, ReadError> {
        let path = path.into();
        let info = std::fs::metadata(&path).map_err(|source| ReadError::Io {
            path: path.clone(),
            source,
        })?;
        if !info.is_file() {
            return Err(ReadError::NotAFile(path));
        }
        Ok(Self {
            len: info.len(),
            path,
        })
    }
}

impl FileSource for PathSource {
    fn name(&self) -> &str {
        self.path.to_str().unwrap_or("file")
    }

    fn len(&self) -> u64 {
        self.len
    }

    fn read_all(&self, max_bytes: u64) -> Result<Vec<u8>, ReadError> {
        if self.len > max_bytes {
            return Err(ReadError::TooLarge {
                path: self.path.clone(),
                size: self.len,
                max: max_bytes,
            });
        }
        std::fs::read(&self.path).map_err(|source| ReadError::Io {
            path: self.path.clone(),
            source,
        })
    }
}

/// Bytes already in memory, for tests and for archive entries.
pub struct MemorySource {
    name: String,
    bytes: Vec<u8>,
}

impl MemorySource {
    pub fn new(name: impl Into<String>, bytes: Vec<u8>) -> Self {
        Self {
            name: name.into(),
            bytes,
        }
    }
}

impl FileSource for MemorySource {
    fn name(&self) -> &str {
        &self.name
    }

    fn len(&self) -> u64 {
        self.bytes.len() as u64
    }

    fn read_all(&self, max_bytes: u64) -> Result<Vec<u8>, ReadError> {
        if self.len() > max_bytes {
            return Err(ReadError::TooLarge {
                path: PathBuf::from(&self.name),
                size: self.len(),
                max: max_bytes,
            });
        }
        Ok(self.bytes.clone())
    }
}

/// Provenance of bytes that were read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SourceInfo {
    pub name: String,
    pub format_id: String,
    pub sha256: String,
    pub size: u64,
    pub warnings: Vec<String>,
}

impl SourceInfo {
    pub fn of(name: &str, format_id: &str, bytes: &[u8], warnings: Vec<String>) -> Self {
        Self {
            name: name.to_owned(),
            format_id: format_id.to_owned(),
            sha256: hex::encode(Sha256::digest(bytes)),
            size: bytes.len() as u64,
            warnings,
        }
    }
}

/// Reads a regular file after checking that it is a file and under `max_bytes`.
pub fn read_file(path: &Path, max_bytes: u64) -> Result<Vec<u8>, String> {
    PathSource::open(path)?
        .read_all(max_bytes)
        .map_err(|e| e.to_string())
}

impl From<ReadError> for String {
    fn from(error: ReadError) -> Self {
        error.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn devices_and_folders_are_not_read() {
        for path in ["/dev/zero", "/", "does/not/exist"] {
            assert!(PathSource::open(path).is_err(), "{path}");
        }
    }

    #[test]
    fn oversized_memory_sources_are_refused() {
        let src = MemorySource::new("x", vec![0; 8]);
        assert!(src.read_all(7).is_err());
        assert_eq!(src.read_all(8).unwrap().len(), 8);
    }
}
