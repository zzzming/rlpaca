use thiserror::Error;

#[derive(Debug, Error)]
pub enum RlpacaError {
    #[error("pdfium library not found — install pypdfium2 or set PDFIUM_DYNAMIC_LIB_PATH\n  caused by: {0}")]
    PdfiumNotFound(String),

    #[error("failed to open PDF: {0}")]
    OpenError(String),

    #[error("failed to load page {page}: {reason}")]
    PageError { page: usize, reason: String },

    #[error("text extraction failed on page {page}: {reason}")]
    TextError { page: usize, reason: String },

    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
}
