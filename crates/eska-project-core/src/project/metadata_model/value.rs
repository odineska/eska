//! Owned logical property values; no XML nodes, input buffers or physical locations.

/// Namespace-aware property or qualifier key; prefixes do not participate in equality.
#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
#[serde(deny_unknown_fields)]
pub struct PropertyKey {
    pub namespace: Option<String>,
    pub name: String,
}

/// A property and its qualified value annotations, preserving unknown property names.
#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, Eq, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct MetadataProperty {
    pub key: PropertyKey,
    pub qualifiers: Vec<(PropertyKey, String)>,
    pub value: MetadataValue,
}

/// One localized value, retaining its language key and content without UI locale selection.
#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, Eq, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct LocalizedText {
    pub language: String,
    pub content: String,
}

/// Structured metadata values, independent of the parser's DOM and its source representation.
#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, Eq, PartialEq)]
#[serde(deny_unknown_fields)]
pub enum MetadataValue {
    Text(String),
    /// An XML type reference with its original spelling and resolved namespace identity.
    QualifiedText {
        text: String,
        key: PropertyKey,
    },
    /// Scalar content with an explicit xsi:type, resolved independently of prefix spelling.
    TypedText {
        text: String,
        key: PropertyKey,
    },
    Localized(Vec<LocalizedText>),
    /// Ordered fields retain repeated keys (lists) instead of silently deduplicating them.
    Record(Vec<MetadataProperty>),
    /// An explicitly unsupported shape remains addressable through source mapping.
    Unsupported(ValueIssue),
}

/// A shape the value layer cannot represent safely as ordinary text or record fields.
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, Eq, PartialEq)]
pub enum ValueIssue {
    MixedContent,
    InvalidLocalizedText,
}
