use crate::types::Document;

/// Serialize the document to a compact JSON string.
pub fn to_json(doc: &Document) -> Result<String, serde_json::Error> {
    serde_json::to_string(doc)
}

