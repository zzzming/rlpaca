use crate::types::Document;

/// Render the document as plain text.
/// Pages are separated by form-feed (`\x0C`), blocks by blank lines.
pub fn to_text(doc: &Document) -> String {
    doc.pages
        .iter()
        .map(|page| page.text())
        .collect::<Vec<_>>()
        .join("\n\x0C\n") // form-feed between pages
}
