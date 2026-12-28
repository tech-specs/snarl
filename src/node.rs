// Core node and value model.
//
// Hashing via sha2 (RustCrypto). Base64 via the base64 crate.
// Serialization derives from serde.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// Runtime value flowing through ports.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Value {
    Text(String),
    Bytes(Vec<u8>),
    Hash(String), // hex-encoded
}

impl Value {
    pub fn as_text(&self) -> Option<&str> {
        match self {
            Value::Text(s) => Some(s),
            _ => None,
        }
    }

    pub fn as_bytes(&self) -> Option<&[u8]> {
        match self {
            Value::Bytes(b) => Some(b),
            Value::Text(s) => Some(s.as_bytes()),
            _ => None,
        }
    }
}

/// Port type for connection validation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PortType {
    Text,
    Bytes,
    Hash,
    Any,
}

impl PortType {
    pub fn accepts(&self, other: PortType) -> bool {
        matches!((self, other), (_, PortType::Any) | (PortType::Any, _) | (a, b) if a == b)
    }
}

/// Concrete node kinds for the initial release.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum NodeKind {
    TextInput { value: String },
    Uppercase,
    Lowercase,
    Base64Encode,
    Base64Decode,
    Sha256,
    TextPreview,
}

impl NodeKind {
    pub fn title(&self) -> &'static str {
        match self {
            NodeKind::TextInput { .. } => "Text Input",
            NodeKind::Uppercase => "Uppercase",
            NodeKind::Lowercase => "Lowercase",
            NodeKind::Base64Encode => "Base64 Encode",
            NodeKind::Base64Decode => "Base64 Decode",
            NodeKind::Sha256 => "SHA-256",
            NodeKind::TextPreview => "Text Preview",
        }
    }

    pub fn input_types(&self) -> Vec<PortType> {
        match self {
            NodeKind::TextInput { .. } => vec![],
            NodeKind::Uppercase | NodeKind::Lowercase | NodeKind::TextPreview => {
                vec![PortType::Text]
            }
            NodeKind::Base64Encode | NodeKind::Sha256 => vec![PortType::Text],
            NodeKind::Base64Decode => vec![PortType::Text],
        }
    }

    pub fn output_types(&self) -> Vec<PortType> {
        match self {
            NodeKind::TextInput { .. }
            | NodeKind::Uppercase
            | NodeKind::Lowercase
            | NodeKind::Base64Decode
            | NodeKind::TextPreview => vec![PortType::Text],
            NodeKind::Base64Encode => vec![PortType::Text],
            NodeKind::Sha256 => vec![PortType::Hash],
        }
    }

    /// Pure evaluation of this node given resolved inputs.
    pub fn evaluate(&self, inputs: &[Value]) -> Result<Value, String> {
        match self {
            NodeKind::TextInput { value } => Ok(Value::Text(value.clone())),
            NodeKind::Uppercase => {
                let s = inputs
                    .first()
                    .and_then(|v| v.as_text())
                    .ok_or("missing text input")?
                    .to_uppercase();
                Ok(Value::Text(s))
            }
            NodeKind::Lowercase => {
                let s = inputs
                    .first()
                    .and_then(|v| v.as_text())
                    .ok_or("missing text input")?
                    .to_lowercase();
                Ok(Value::Text(s))
            }
            NodeKind::Base64Encode => {
                let bytes = inputs
                    .first()
                    .and_then(|v| v.as_bytes())
                    .ok_or("missing input")?;
                // base64 crate (Alice Maz, Marshall Pierce, et al.)
                let encoded = base64::Engine::encode(
                    &base64::engine::general_purpose::STANDARD,
                    bytes,
                );
                Ok(Value::Text(encoded))
            }
            NodeKind::Base64Decode => {
                let s = inputs
                    .first()
                    .and_then(|v| v.as_text())
                    .ok_or("missing text input")?;
                let decoded = base64::Engine::decode(
                    &base64::engine::general_purpose::STANDARD,
                    s,
                )
                .map_err(|e| e.to_string())?;
                Ok(Value::Text(String::from_utf8_lossy(&decoded).into_owned()))
            }
            NodeKind::Sha256 => {
                let bytes = inputs
                    .first()
                    .and_then(|v| v.as_bytes())
                    .ok_or("missing input")?;
                // sha2 from RustCrypto
                let mut hasher = Sha256::new();
                hasher.update(bytes);
                let result = hasher.finalize();
                // hex crate (KokaKiwi)
                Ok(Value::Hash(hex::encode(result)))
            }
            NodeKind::TextPreview => {
                let s = inputs
                    .first()
                    .and_then(|v| v.as_text())
                    .unwrap_or("")
                    .to_string();
                Ok(Value::Text(s))
            }
        }
    }
}

/// A node instance placed on the graph.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct NodeInstance {
    pub kind: NodeKind,
    pub bypassed: bool,
}

impl NodeInstance {
    pub fn new(kind: NodeKind) -> Self {
        Self {
            kind,
            bypassed: false,
        }
    }
}
