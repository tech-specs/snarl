// Core node and value model.
//
// Hashing via sha2 (RustCrypto). Base64 via the base64 crate.
// Serialization derives from serde.

use base64::{engine::general_purpose::STANDARD, Engine};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// Stable node identity, owned by the application.
///
/// `egui_snarl::NodeId` is a slot index that gets reused after removal, so it
/// must never be stored in history, results or files.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct NodeKey(pub u64);

/// Connection from an output port to an input port.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct Wire {
    pub from: NodeKey,
    pub output: usize,
    pub to: NodeKey,
    pub input: usize,
}

/// Runtime value flowing through ports.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Text(String),
    Bytes(Vec<u8>),
    Hash(String), // hex-encoded
}

impl Value {
    /// Text view; must stay in step with [`PortType::accepts`].
    pub fn as_text(&self) -> Option<&str> {
        match self {
            Value::Text(s) | Value::Hash(s) => Some(s),
            Value::Bytes(_) => None,
        }
    }

    /// Byte view; must stay in step with [`PortType::accepts`].
    pub fn as_bytes(&self) -> Option<&[u8]> {
        match self {
            Value::Bytes(b) => Some(b),
            Value::Text(s) => Some(s.as_bytes()),
            Value::Hash(_) => None,
        }
    }

    /// Bounded display form, so large values stay cheap to draw. Bytes are hex.
    pub fn preview(&self, max_chars: usize) -> String {
        let (mut out, truncated) = match self {
            Value::Text(s) | Value::Hash(s) => (
                s.chars().take(max_chars).collect::<String>(),
                s.chars().nth(max_chars).is_some(),
            ),
            Value::Bytes(b) => {
                let shown = b.len().min(max_chars / 2);
                (hex::encode(&b[..shown]), shown < b.len())
            }
        };
        if truncated {
            out.push('…');
        }
        out
    }
}

/// Port type for connection validation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PortType {
    Text,
    Bytes,
    Hash,
    /// Input-only: accepts every type.
    Any,
}

impl PortType {
    /// Whether an input of this type can take a value from `output`.
    ///
    /// Only lossless conversions are implicit: text to its UTF-8 bytes, and a
    /// hash to its hex text. Bytes to text needs a `Utf8Decode` node.
    pub fn accepts(self, output: PortType) -> bool {
        self == output
            || matches!(
                (self, output),
                (PortType::Any, _)
                    | (PortType::Bytes, PortType::Text)
                    | (PortType::Text, PortType::Hash)
            )
    }
}

/// Concrete node kinds. Variant names are part of the save format.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum NodeKind {
    TextInput { value: String },
    Uppercase,
    Lowercase,
    Base64Encode,
    Base64Decode,
    Utf8Decode,
    Sha256,
    Preview,
}

impl NodeKind {
    /// Every kind, in library order.
    pub fn library() -> [NodeKind; 8] {
        [
            NodeKind::TextInput {
                value: String::new(),
            },
            NodeKind::Uppercase,
            NodeKind::Lowercase,
            NodeKind::Base64Encode,
            NodeKind::Base64Decode,
            NodeKind::Utf8Decode,
            NodeKind::Sha256,
            NodeKind::Preview,
        ]
    }

    pub fn title(&self) -> &'static str {
        match self {
            NodeKind::TextInput { .. } => "Text Input",
            NodeKind::Uppercase => "Uppercase",
            NodeKind::Lowercase => "Lowercase",
            NodeKind::Base64Encode => "Base64 Encode",
            NodeKind::Base64Decode => "Base64 Decode",
            NodeKind::Utf8Decode => "UTF-8 Decode",
            NodeKind::Sha256 => "SHA-256",
            NodeKind::Preview => "Preview",
        }
    }

    pub fn input_types(&self) -> &'static [PortType] {
        match self {
            NodeKind::TextInput { .. } => &[],
            NodeKind::Uppercase | NodeKind::Lowercase | NodeKind::Base64Decode => &[PortType::Text],
            NodeKind::Base64Encode | NodeKind::Utf8Decode | NodeKind::Sha256 => &[PortType::Bytes],
            NodeKind::Preview => &[PortType::Any],
        }
    }

    /// Output ports. The evaluator stores one value per node, so at most one.
    pub fn output_types(&self) -> &'static [PortType] {
        match self {
            NodeKind::TextInput { .. }
            | NodeKind::Uppercase
            | NodeKind::Lowercase
            | NodeKind::Base64Encode
            | NodeKind::Utf8Decode => &[PortType::Text],
            NodeKind::Base64Decode => &[PortType::Bytes],
            NodeKind::Sha256 => &[PortType::Hash],
            NodeKind::Preview => &[],
        }
    }

    /// Pure evaluation of this node. `inputs` holds one value per input port.
    pub fn evaluate(&self, inputs: &[&Value]) -> Result<Value, String> {
        let text = || {
            inputs
                .first()
                .and_then(|v| v.as_text())
                .ok_or_else(|| "expected text".to_owned())
        };
        let bytes = || {
            inputs
                .first()
                .and_then(|v| v.as_bytes())
                .ok_or_else(|| "expected bytes".to_owned())
        };
        Ok(match self {
            NodeKind::TextInput { value } => Value::Text(value.clone()),
            NodeKind::Uppercase => Value::Text(text()?.to_uppercase()),
            NodeKind::Lowercase => Value::Text(text()?.to_lowercase()),
            NodeKind::Base64Encode => Value::Text(STANDARD.encode(bytes()?)),
            NodeKind::Base64Decode => {
                Value::Bytes(STANDARD.decode(text()?).map_err(|e| e.to_string())?)
            }
            NodeKind::Utf8Decode => Value::Text(
                std::str::from_utf8(bytes()?)
                    .map_err(|e| e.to_string())?
                    .to_owned(),
            ),
            NodeKind::Sha256 => Value::Hash(hex::encode(Sha256::digest(bytes()?))),
            NodeKind::Preview => (*inputs.first().ok_or("missing input")?).clone(),
        })
    }
}

/// A node instance placed on the graph.
#[derive(Clone, Debug)]
pub struct NodeInstance {
    pub key: NodeKey,
    pub kind: NodeKind,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn binary_base64_round_trips() {
        let decoded = NodeKind::Base64Decode
            .evaluate(&[&Value::Text("//79".into())])
            .unwrap();
        assert_eq!(decoded, Value::Bytes(vec![0xff, 0xfe, 0xfd]));
        assert_eq!(
            NodeKind::Base64Encode.evaluate(&[&decoded]),
            Ok(Value::Text("//79".into()))
        );
        assert!(NodeKind::Utf8Decode.evaluate(&[&decoded]).is_err());
    }

    #[test]
    fn sha256_matches_known_vector() {
        assert_eq!(
            NodeKind::Sha256.evaluate(&[&Value::Text("abc".into())]),
            Ok(Value::Hash(
                "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad".into()
            ))
        );
    }

    #[test]
    fn accepted_port_types_match_value_views() {
        for (ty, value) in [
            (PortType::Text, Value::Text("a".into())),
            (PortType::Bytes, Value::Bytes(vec![0xff])),
            (PortType::Hash, Value::Hash("00".into())),
        ] {
            assert_eq!(PortType::Text.accepts(ty), value.as_text().is_some());
            assert_eq!(PortType::Bytes.accepts(ty), value.as_bytes().is_some());
            assert!(PortType::Any.accepts(ty));
        }
    }

    #[test]
    fn preview_is_bounded_and_char_safe() {
        assert_eq!(Value::Text("ééé".into()).preview(2), "éé…");
        assert_eq!(Value::Bytes(vec![1, 2, 3]).preview(4), "0102…");
        assert_eq!(Value::Text("ab".into()).preview(2), "ab");
    }
}
