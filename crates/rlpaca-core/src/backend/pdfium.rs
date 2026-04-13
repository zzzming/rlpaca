use pdfium_render::prelude::*;
use std::path::Path;

use crate::{
    error::RlpacaError,
    types::{Bbox, Document, RawChar, RawLine, RawPage},
};

/// Wraps a `Pdfium` instance for the lifetime of a parse operation.
pub struct PdfiumBackend {
    pdfium: Pdfium,
}

impl PdfiumBackend {
    /// Initialise pdfium, trying (in order):
    ///  1. `PDFIUM_DYNAMIC_LIB_PATH` environment variable
    ///  2. The system library path
    pub fn new() -> Result<Self, RlpacaError> {
        // 1. Env var override — handy in dev and for pypdfium2 interop.
        if let Ok(path) = std::env::var("PDFIUM_DYNAMIC_LIB_PATH") {
            if let Ok(binding) = Pdfium::bind_to_library(Path::new(&path)) {
                log::debug!("pdfium loaded from PDFIUM_DYNAMIC_LIB_PATH={path}");
                return Ok(Self { pdfium: Pdfium::new(binding) });
            }
        }

        // 2. System library (macOS Homebrew, Linux package manager, etc.).
        match Pdfium::bind_to_system_library() {
            Ok(binding) => {
                log::debug!("pdfium loaded from system library");
                Ok(Self { pdfium: Pdfium::new(binding) })
            }
            Err(e) => Err(RlpacaError::PdfiumNotFound(e.to_string())),
        }
    }

    // ------------------------------------------------------------------
    // Public parse entry points
    // ------------------------------------------------------------------

    pub fn parse_file(
        &self,
        path: &Path,
        password: Option<&str>,
    ) -> Result<Document, RlpacaError> {
        let doc = self
            .pdfium
            .load_pdf_from_file(path, password)
            .map_err(|e| RlpacaError::OpenError(e.to_string()))?;
        self.extract_document(&doc)
    }

    pub fn parse_bytes(
        &self,
        data: &[u8],
        password: Option<&str>,
    ) -> Result<Document, RlpacaError> {
        let doc = self
            .pdfium
            .load_pdf_from_byte_slice(data, password)
            .map_err(|e| RlpacaError::OpenError(e.to_string()))?;
        self.extract_document(&doc)
    }

    // ------------------------------------------------------------------
    // Internal helpers
    // ------------------------------------------------------------------

    fn extract_document(&self, doc: &PdfDocument<'_>) -> Result<Document, RlpacaError> {
        let page_count = doc.pages().len() as usize;

        // --- Metadata -------------------------------------------------------
        let info = doc.metadata();
        let title   = meta_tag(&info, PdfDocumentMetadataTagType::Title);
        let author  = meta_tag(&info, PdfDocumentMetadataTagType::Author);
        let subject = meta_tag(&info, PdfDocumentMetadataTagType::Subject);
        let creator = meta_tag(&info, PdfDocumentMetadataTagType::Creator);

        // --- Page extraction ------------------------------------------------
        // pdfium access is serialised (one global mutex under the `sync` feature).
        // We extract raw char data sequentially here, then hand off to the
        // layout engine which runs in parallel via rayon.
        let mut raw_pages: Vec<RawPage> = Vec::with_capacity(page_count);

        for i in 0..page_count {
            let page = doc
                .pages()
                .get(i as u16)
                .map_err(|e| RlpacaError::PageError { page: i, reason: e.to_string() })?;

            raw_pages.push(Self::extract_raw_page(&page, i)?);
        }

        // --- Layout analysis (parallel) -------------------------------------
        use rayon::prelude::*;

        let mut pages: Vec<crate::types::Page> = raw_pages
            .into_par_iter()
            .map(|raw| crate::layout::process_page(raw))
            .collect();

        // Cross-page post-processing: detect repeating headers/footers.
        crate::layout::detect_page_bands(&mut pages);

        Ok(Document { page_count, pages, title, author, subject, creator })
    }

    fn extract_raw_page(page: &PdfPage<'_>, index: usize) -> Result<RawPage, RlpacaError> {
        let page_width  = page.width().value;
        let page_height = page.height().value;

        let text = page
            .text()
            .map_err(|e| RlpacaError::TextError { page: index, reason: e.to_string() })?;

        let chars = text
            .chars()
            .iter()
            .filter_map(|ch| extract_char(&ch, page_height))
            .collect::<Vec<_>>();

        let path_lines = extract_path_lines(page, page_height);

        Ok(RawPage {
            index,
            width: page_width,
            height: page_height,
            chars,
            path_lines,
        })
    }
}

// --------------------------------------------------------------------------
// Path/line object extraction (for table border detection)
// --------------------------------------------------------------------------

/// Minimum length (points) for a line to be considered a table border.
const MIN_BORDER_LEN: f32 = 8.0;
/// Maximum thickness for a path to be treated as a line rather than a filled shape.
const MAX_LINE_THICKNESS: f32 = 6.0;

/// Extract horizontal and vertical line segments from the page's path objects.
/// Coordinates are converted to top-left origin to match character data.
fn extract_path_lines(page: &PdfPage<'_>, page_height: f32) -> Vec<RawLine> {
    use pdfium_render::prelude::PdfPageObjectType;

    let mut lines = Vec::new();

    for obj in page.objects().iter() {
        if obj.object_type() != PdfPageObjectType::Path {
            continue;
        }

        // Use the object's bounding quad to determine geometry.
        let quad = match obj.bounds() {
            Ok(q)  => q,
            Err(_) => continue,
        };

        // Convert from PDF bottom-left origin to screen top-left origin.
        let x0 = quad.left().value;
        let x1 = quad.right().value;
        let y0 = page_height - quad.top().value;    // screen top
        let y1 = page_height - quad.bottom().value; // screen bottom

        let w = x1 - x0;
        let h = y1 - y0;

        if w <= 0.0 || h <= 0.0 {
            continue;
        }

        // Horizontal line: much wider than tall.
        if w >= MIN_BORDER_LEN && h <= MAX_LINE_THICKNESS {
            let cy = (y0 + y1) / 2.0;
            lines.push(RawLine { x0, y0: cy, x1, y1: cy });

        // Vertical line: much taller than wide.
        } else if h >= MIN_BORDER_LEN && w <= MAX_LINE_THICKNESS {
            let cx = (x0 + x1) / 2.0;
            lines.push(RawLine { x0: cx, y0, x1: cx, y1 });
        }
    }

    lines
}

// --------------------------------------------------------------------------
// Character-level extraction
// --------------------------------------------------------------------------

fn extract_char(ch: &PdfPageTextChar<'_>, page_height: f32) -> Option<RawChar> {
    let unicode = ch.unicode_char()?;

    // Skip control characters (but keep printable space and common whitespace).
    if unicode.is_control() {
        return None;
    }

    let bounds = ch.loose_bounds().ok()?;

    // PDF coordinates: origin bottom-left, y increases upward.
    // Convert to screen coordinates: origin top-left, y increases downward.
    //
    // In pdfium-render PdfRect:
    //   top    = higher y (upper edge of char in PDF space)
    //   bottom = lower y  (lower edge of char in PDF space)
    let x0 = bounds.left().value;
    let y0 = page_height - bounds.top().value;    // char top in screen space
    let x1 = bounds.right().value;
    let y1 = page_height - bounds.bottom().value; // char bottom in screen space

    // Skip degenerate bounding boxes (e.g. invisible/whitespace-only).
    if x1 <= x0 || y1 <= y0 {
        return None;
    }

    // Skip rotated characters (e.g. 90° arxiv watermarks, vertical CJK stamps).
    // These appear in the margins and wreak havoc on column detection and reading order.
    // Phase 2 (rotated-page support) will handle these properly.
    if let Ok(angle) = ch.angle_degrees() {
        if angle.abs() > 5.0 {
            return None;
        }
    }

    // scaled_font_size() applies the text matrix scale — this is the visual size.
    let font_size = ch.scaled_font_size().value;

    // Bold detection: ForceBold flag OR "Bold"/"Heavy" in the font name, OR
    // LaTeX Computer Modern Bold Extended family (CMBX10, CMBX12, CMBXTI10…).
    let font_name_lc = ch.font_name().to_ascii_lowercase();
    let is_bold = ch.font_is_bold_reenforced()
        || font_name_lc.contains("bold")
        || font_name_lc.contains("heavy")
        || font_name_lc.starts_with("cmbx");

    Some(RawChar {
        ch: unicode,
        bbox: Bbox { x0, y0, x1, y1 },
        font_size,
        is_bold,
    })
}

// --------------------------------------------------------------------------
// Helpers
// --------------------------------------------------------------------------

fn meta_tag(info: &PdfMetadata<'_>, tag: PdfDocumentMetadataTagType) -> Option<String> {
    info.get(tag)
        .map(|t| t.value().to_string())
        .filter(|v| !v.trim().is_empty())
}
