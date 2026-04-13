use crate::types::Document;

/// Serialize the document to a compact JSON string.
pub fn to_json(doc: &Document) -> Result<String, serde_json::Error> {
    serde_json::to_string(doc)
}

/// Serialize to pretty-printed JSON.
pub fn to_json_pretty(doc: &Document) -> Result<String, serde_json::Error> {
    serde_json::to_string_pretty(doc)
}
