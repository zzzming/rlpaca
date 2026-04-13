pub mod backend;
pub mod error;
pub mod layout;
pub mod output;
pub mod types;

use std::path::Path;

use backend::PdfiumBackend;
use error::RlpacaError;
use types::Document;

// ---------------------------------------------------------------------------
// Convenience top-level API (used by the Python bindings and directly from Rust)
// ---------------------------------------------------------------------------

/// Parse a PDF file from the filesystem.
///
/// `password` is `None` for unencrypted documents.
pub fn parse_file(path: impl AsRef<Path>, password: Option<&str>) -> Result<Document, RlpacaError> {
    let backend = PdfiumBackend::new()?;
    backend.parse_file(path.as_ref(), password)
}

/// Parse a PDF document from an in-memory byte slice.
pub fn parse_bytes(data: &[u8], password: Option<&str>) -> Result<Document, RlpacaError> {
    let backend = PdfiumBackend::new()?;
    backend.parse_bytes(data, password)
}
