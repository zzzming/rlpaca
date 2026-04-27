use pdfium_render::prelude::*;
use std::collections::HashMap;
use std::path::Path;

use crate::{
    error::RlpacaError,
    types::{Bbox, Document, RawChar, RawLine, RawPage},
};

/// Per-font remap table: font_base_name → (char_code → expansion_string).
///
/// Used to recover ligature text for fonts that use non-standard glyph names
/// (e.g. `/f_i` instead of `/fi`) that pdfium cannot resolve to Unicode.
/// pdfium returns the raw char code in the C1 range (U+0080–U+009F) for
/// these glyphs; we map them back to their correct character sequences.
type CharRemap = HashMap<String, HashMap<u8, String>>;

/// Wraps a `Pdfium` instance for the lifetime of a parse operation.
pub struct PdfiumBackend {
    pdfium: Pdfium,
}

impl PdfiumBackend {
    /// Initialise pdfium, trying (in order):
    ///  1. `PDFIUM_DYNAMIC_LIB_PATH` environment variable
    ///  2. Well-known pypdfium2_raw install locations (conda / pip)
    ///  3. The system library path
    pub fn new() -> Result<Self, RlpacaError> {
        // 1. Env var override.
        if let Ok(path) = std::env::var("PDFIUM_DYNAMIC_LIB_PATH") {
            if let Ok(binding) = Pdfium::bind_to_library(Path::new(&path)) {
                log::debug!("pdfium loaded from PDFIUM_DYNAMIC_LIB_PATH={path}");
                return Ok(Self {
                    pdfium: Pdfium::new(binding),
                });
            }
        }

        // 2. pypdfium2_raw ships the dylib inside the Python package tree.
        //    Walk candidate Python prefix directories.
        for candidate in pypdfium2_candidates() {
            if let Ok(binding) = Pdfium::bind_to_library(&candidate) {
                log::debug!("pdfium loaded from {}", candidate.display());
                return Ok(Self {
                    pdfium: Pdfium::new(binding),
                });
            }
        }

        // 3. System library (macOS Homebrew, Linux package manager, etc.).
        match Pdfium::bind_to_system_library() {
            Ok(binding) => {
                log::debug!("pdfium loaded from system library");
                Ok(Self {
                    pdfium: Pdfium::new(binding),
                })
            }
            Err(e) => Err(RlpacaError::PdfiumNotFound(e.to_string())),
        }
    }

    // ------------------------------------------------------------------
    // Public parse entry points
    // ------------------------------------------------------------------

    pub fn parse_file(&self, path: &Path, password: Option<&str>) -> Result<Document, RlpacaError> {
        // Read bytes once; used for both pdfium loading and encoding analysis.
        let data = std::fs::read(path).map_err(|e| RlpacaError::OpenError(e.to_string()))?;
        self.parse_bytes(&data, password)
    }

    pub fn parse_bytes(
        &self,
        data: &[u8],
        password: Option<&str>,
    ) -> Result<Document, RlpacaError> {
        let remap = build_char_remap(data);
        let doc = self
            .pdfium
            .load_pdf_from_byte_slice(data, password)
            .map_err(|e| RlpacaError::OpenError(e.to_string()))?;
        self.extract_document(&doc, &remap)
    }

    // ------------------------------------------------------------------
    // Internal helpers
    // ------------------------------------------------------------------

    fn extract_document(
        &self,
        doc: &PdfDocument<'_>,
        remap: &CharRemap,
    ) -> Result<Document, RlpacaError> {
        let page_count = doc.pages().len() as usize;

        // --- Metadata -------------------------------------------------------
        let info = doc.metadata();
        let title = meta_tag(info, PdfDocumentMetadataTagType::Title);
        let author = meta_tag(info, PdfDocumentMetadataTagType::Author);
        let subject = meta_tag(info, PdfDocumentMetadataTagType::Subject);
        let creator = meta_tag(info, PdfDocumentMetadataTagType::Creator);

        // --- Page extraction ------------------------------------------------
        // pdfium access is serialised (one global mutex under the `sync` feature).
        // We extract raw char data sequentially here, then hand off to the
        // layout engine which runs in parallel via rayon.
        let mut raw_pages: Vec<RawPage> = Vec::with_capacity(page_count);

        for i in 0..page_count {
            let page = doc
                .pages()
                .get(i as u16)
                .map_err(|e| RlpacaError::PageError {
                    page: i,
                    reason: e.to_string(),
                })?;

            raw_pages.push(Self::extract_raw_page(&page, i, remap)?);
        }

        // --- Layout analysis (parallel) -------------------------------------
        use rayon::prelude::*;

        let mut pages: Vec<crate::types::Page> = raw_pages
            .into_par_iter()
            .map(crate::layout::process_page)
            .collect();

        // Cross-page post-processing: detect repeating headers/footers.
        crate::layout::detect_page_bands(&mut pages);

        Ok(Document {
            page_count,
            pages,
            title,
            author,
            subject,
            creator,
        })
    }

    fn extract_raw_page(
        page: &PdfPage<'_>,
        index: usize,
        remap: &CharRemap,
    ) -> Result<RawPage, RlpacaError> {
        let page_width = page.width().value;
        let page_height = page.height().value;

        let text = page.text().map_err(|e| RlpacaError::TextError {
            page: index,
            reason: e.to_string(),
        })?;

        let chars = text
            .chars()
            .iter()
            .flat_map(|ch| extract_chars(&ch, page_height, remap))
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
            Ok(q) => q,
            Err(_) => continue,
        };

        // Convert from PDF bottom-left origin to screen top-left origin.
        let x0 = quad.left().value;
        let x1 = quad.right().value;
        let y0 = page_height - quad.top().value; // screen top
        let y1 = page_height - quad.bottom().value; // screen bottom

        let w = x1 - x0;
        let h = y1 - y0;

        if w <= 0.0 || h <= 0.0 {
            continue;
        }

        // Horizontal line: much wider than tall.
        if w >= MIN_BORDER_LEN && h <= MAX_LINE_THICKNESS {
            let cy = (y0 + y1) / 2.0;
            lines.push(RawLine {
                x0,
                y0: cy,
                x1,
                y1: cy,
            });

        // Vertical line: much taller than wide.
        } else if h >= MIN_BORDER_LEN && w <= MAX_LINE_THICKNESS {
            let cx = (x0 + x1) / 2.0;
            lines.push(RawLine {
                x0: cx,
                y0,
                x1: cx,
                y1,
            });
        }
    }

    lines
}

// --------------------------------------------------------------------------
// Character-level extraction
// --------------------------------------------------------------------------

/// Extract zero or more RawChars from a pdfium character.
///
/// Returns a Vec because a single glyph can expand to multiple characters
/// (e.g. a `tt` ligature glyph remapped to "tt" yields two RawChars that
/// share the ligature's bounding box — an approximation sufficient for
/// gap-based word spacing detection).
fn extract_chars(ch: &PdfPageTextChar<'_>, page_height: f32, remap: &CharRemap) -> Vec<RawChar> {
    let Some(unicode) = ch.unicode_char() else {
        return vec![];
    };

    // C1 control characters (U+0080–U+009F) are returned by pdfium when a
    // font uses non-standard glyph names (e.g. `/f_i` instead of `/fi`)
    // that it cannot resolve via the Adobe Glyph List.  Try to recover the
    // correct text using our pre-built encoding remap.
    let expansion: Option<String> = if unicode.is_control() && (unicode as u32) >= 0x80 {
        let code = unicode as u32 as u8;
        let font_name = ch.font_name();
        remap.get(&font_name).and_then(|m| m.get(&code)).cloned()
    } else {
        None
    };

    // If no remap available for this C1 char, skip it entirely (existing
    // behaviour: avoids garbage codepoints in output at cost of a visual gap).
    if unicode.is_control() && expansion.is_none() {
        return vec![];
    }

    let bounds = match ch.loose_bounds() {
        Ok(b) => b,
        Err(_) => return vec![],
    };

    // PDF coordinates: origin bottom-left, y increases upward.
    // Convert to screen coordinates: origin top-left, y increases downward.
    let x0 = bounds.left().value;
    let y0 = page_height - bounds.top().value;
    let x1 = bounds.right().value;
    let y1 = page_height - bounds.bottom().value;

    // Skip degenerate bounding boxes (invisible / whitespace-only glyphs).
    if x1 <= x0 || y1 <= y0 {
        return vec![];
    }

    // Skip rotated characters (e.g. 90° arxiv watermarks, vertical CJK stamps).
    if let Ok(angle) = ch.angle_degrees() {
        if angle.abs() > 5.0 {
            return vec![];
        }
    }

    let font_size = ch.scaled_font_size().value;

    let font_name_lc = ch.font_name().to_ascii_lowercase();
    let is_bold = ch.font_is_bold_reenforced()
        || font_name_lc.contains("bold")
        || font_name_lc.contains("heavy")
        || font_name_lc.starts_with("cmbx");

    let bbox = Bbox { x0, y0, x1, y1 };

    // Emit one RawChar per character in the expansion.
    // For multi-char expansions (e.g. "tt" ligature), divide the glyph bbox
    // equally so that adjacent chars have distinct x-coordinates.  This
    // prevents the dedup check in chars.rs from discarding the second char
    // and gives lines.rs a more accurate gap for word spacing detection.
    let chars_to_emit: Vec<char> = if let Some(ref s) = expansion {
        s.chars().collect()
    } else {
        vec![unicode]
    };

    let n = chars_to_emit.len();
    let width = bbox.x1 - bbox.x0;
    let char_width = if n > 1 { width / n as f32 } else { width };

    chars_to_emit
        .into_iter()
        .enumerate()
        .map(|(i, c)| {
            let cx0 = bbox.x0 + i as f32 * char_width;
            let cx1 = cx0 + char_width;
            RawChar {
                ch: c,
                bbox: Bbox {
                    x0: cx0,
                    y0: bbox.y0,
                    x1: cx1,
                    y1: bbox.y1,
                },
                font_size,
                is_bold,
            }
        })
        .collect()
}

// --------------------------------------------------------------------------
// Font encoding remap builder
// --------------------------------------------------------------------------

/// Scan raw PDF bytes for font encoding dictionaries and build a remap table.
///
/// Many LaTeX-generated PDFs use fonts with non-standard glyph names for
/// ligatures (e.g. LinLibertineT uses `/f_i`, `/t_t` instead of the
/// standard `/fi`, `/tt`).  Pdfium cannot resolve these via the Adobe Glyph
/// List, so it returns the raw char code (which lands in the C1 control
/// range, U+0080–U+009F).  By parsing the PDF's encoding dictionaries we can
/// reconstruct the correct text.
///
/// The function is intentionally lenient — parse failures are silently
/// ignored, falling back to the existing C1-skip behaviour.
fn build_char_remap(pdf_bytes: &[u8]) -> CharRemap {
    // Step 1 — find all encoding objects that have a /Differences array.
    //   enc_diffs: obj_id → Vec<(char_code, glyph_name)>
    let enc_diffs = parse_encoding_diffs(pdf_bytes);
    if enc_diffs.is_empty() {
        return HashMap::new();
    }
    log::debug!(
        "build_char_remap: found {} encoding objects",
        enc_diffs.len()
    );

    // Step 2 — find font objects that reference those encoding objects.
    //   font_encs: font_base_name → Vec<enc_obj_id>
    //   A font may appear multiple times (different subset prefixes, different pages),
    //   each potentially with a different encoding object.  Collect all and merge.
    let font_encs = parse_font_encoding_refs(pdf_bytes);
    log::debug!(
        "build_char_remap: found {} font-encoding refs",
        font_encs.len()
    );

    // Step 3 — combine: for each font, resolve glyph names → unicode strings
    //   across ALL its encoding objects (merged into one map).
    let mut result: CharRemap = HashMap::new();
    for (font_name, enc_ids) in font_encs {
        let mut map: HashMap<u8, String> = HashMap::new();
        for enc_id in enc_ids {
            if let Some(diffs) = enc_diffs.get(&enc_id) {
                for &(code, ref glyph_name) in diffs {
                    if code >= 0x80 {
                        if let Some(s) = glyph_name_to_string(glyph_name) {
                            map.entry(code).or_insert(s);
                        }
                    }
                }
            }
        }
        if !map.is_empty() {
            log::debug!(
                "build_char_remap: font {:?} → {} C1 remaps",
                font_name,
                map.len()
            );
            result.insert(font_name, map);
        }
    }
    log::debug!("build_char_remap: result has {} fonts", result.len());
    result
}

/// Parse all PDF encoding objects (objects with /Differences arrays).
/// Returns: obj_id → Vec<(char_code, glyph_name)>
fn parse_encoding_diffs(pdf_bytes: &[u8]) -> HashMap<u32, Vec<(u8, String)>> {
    let mut result = HashMap::new();

    // Search for "/Differences [" in the byte stream.
    // PDF object streams are ASCII except for font data streams, so this
    // simple scan is reliable for encoding dictionary objects.
    let needle = b"/Differences [";
    let mut search_pos = 0;

    while let Some(rel) = find_subsequence(&pdf_bytes[search_pos..], needle) {
        let abs_pos = search_pos + rel;

        // Find the closing "]" of the Differences array.
        let arr_start = abs_pos + needle.len();
        if let Some(arr_rel) = find_byte_after(&pdf_bytes[arr_start..], b']') {
            let arr_end = arr_start + arr_rel;
            let arr_bytes = &pdf_bytes[arr_start..arr_end];
            let diffs = parse_differences_array(arr_bytes);

            // Backtrack from abs_pos to find the enclosing object ID.
            if let Some(obj_id) = find_obj_id_before(pdf_bytes, abs_pos) {
                result.insert(obj_id, diffs);
            }
        }

        search_pos = abs_pos + 1;
    }

    result
}

/// Parse all font objects and their encoding references.
/// Returns: font_base_name → Vec<enc_obj_id>
///
/// A font may appear multiple times in a PDF (different subset prefixes on
/// different pages).  We collect ALL encoding object IDs so the caller can
/// merge remaps from all of them.
fn parse_font_encoding_refs(pdf_bytes: &[u8]) -> HashMap<String, Vec<u32>> {
    let mut result: HashMap<String, Vec<u32>> = HashMap::new();

    // Search for "/Type /Font" and collect /BaseFont + /Encoding ref.
    let needle = b"/Type /Font";
    let mut search_pos = 0;

    while let Some(rel) = find_subsequence(&pdf_bytes[search_pos..], needle) {
        let abs_pos = search_pos + rel;

        // Find the "endobj" that closes this object.
        let obj_end = find_subsequence(&pdf_bytes[abs_pos..], b"endobj")
            .map(|r| abs_pos + r)
            .unwrap_or(pdf_bytes.len());

        let obj_slice = &pdf_bytes[abs_pos..obj_end.min(abs_pos + 2048)];
        let obj_text = String::from_utf8_lossy(obj_slice);

        // Extract /BaseFont /NAME (strip optional subset prefix like "ABCDEF+")
        if let Some(base_font) = extract_base_font(&obj_text) {
            // Extract /Encoding N 0 R
            if let Some(enc_id) = extract_encoding_ref(&obj_text) {
                result.entry(base_font).or_default().push(enc_id);
            }
        }

        search_pos = abs_pos + 1;
    }

    result
}

/// Parse a PDF /Differences array body (between `[` and `]`).
/// Format: `N /glyph_name /glyph_name ... M /glyph_name ...`
fn parse_differences_array(bytes: &[u8]) -> Vec<(u8, String)> {
    let text = String::from_utf8_lossy(bytes);
    let mut result = Vec::new();
    let mut current_code: Option<u32> = None;

    for token in text.split_ascii_whitespace() {
        if let Ok(n) = token.parse::<u32>() {
            current_code = Some(n);
        } else if let Some(name) = token.strip_prefix('/') {
            if let Some(code) = current_code {
                if code <= 255 {
                    result.push((code as u8, name.to_string()));
                }
                current_code = Some(code + 1);
            }
        }
    }

    result
}

/// Map a PDF glyph name to the Unicode string it represents.
///
/// Handles:
/// - Standard Adobe Glyph List ligature names (`fi`, `ff`, etc.)
/// - Non-standard underscore-compound names used by some fonts
///   (`f_i` → "fi", `t_t` → "tt", `Q_u` → "Qu", `T_h` → "Th", etc.)
fn glyph_name_to_string(name: &str) -> Option<String> {
    // Standard ligature names (Adobe Glyph List).
    match name {
        "fi" => return Some("fi".to_string()),
        "ff" => return Some("ff".to_string()),
        "fl" => return Some("fl".to_string()),
        "ffi" => return Some("ffi".to_string()),
        "ffl" => return Some("ffl".to_string()),
        "ft" => return Some("ft".to_string()),
        "tt" => return Some("tt".to_string()),
        _ => {}
    }

    // Underscore-compound names: split on `_`, collect components.
    // Each component must be a single ASCII letter or a known multi-char sequence.
    if name.contains('_') {
        let mut s = String::new();
        for part in name.split('_') {
            match part {
                "ff" => s.push_str("ff"),
                "fi" => s.push_str("fi"),
                "fl" => s.push_str("fl"),
                "ffi" => s.push_str("ffi"),
                "ffl" => s.push_str("ffl"),
                _ if part.len() == 1
                    && part
                        .chars()
                        .next()
                        .is_some_and(|c| c.is_ascii_alphabetic()) =>
                {
                    s.push_str(part);
                }
                _ => return None, // Unknown component
            }
        }
        if !s.is_empty() {
            return Some(s);
        }
    }

    None
}

// --------------------------------------------------------------------------
// Low-level byte search helpers
// --------------------------------------------------------------------------

fn find_subsequence(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|w| w == needle)
}

fn find_byte_after(haystack: &[u8], byte: u8) -> Option<usize> {
    haystack.iter().position(|&b| b == byte)
}

/// Scan backwards from `pos` in `pdf_bytes` to find the object number of
/// the enclosing PDF object (`N 0 obj`).
fn find_obj_id_before(pdf_bytes: &[u8], pos: usize) -> Option<u32> {
    // Scan backwards up to 4KB for "N 0 obj" pattern.
    let start = pos.saturating_sub(4096);
    let window = &pdf_bytes[start..pos];

    // Find the last "obj" preceded by "N 0 " in this window.
    let text = String::from_utf8_lossy(window);
    let mut last_id: Option<u32> = None;

    // Simple approach: scan for " 0 obj" and take the number before it.
    let mut search = &text[..];
    while let Some(pos) = search.find(" 0 obj") {
        // Walk back from `pos` to find the integer.
        let before = &search[..pos];
        if let Some(id) = extract_trailing_int(before) {
            last_id = Some(id);
        }
        search = &search[pos + 1..];
    }

    last_id
}

fn extract_trailing_int(s: &str) -> Option<u32> {
    let s = s.trim_end();
    let start = s
        .rfind(|c: char| !c.is_ascii_digit())
        .map(|i| i + 1)
        .unwrap_or(0);
    s[start..].parse().ok()
}

fn extract_base_font(obj_text: &str) -> Option<String> {
    // Match "/BaseFont /SUBSET+Name" or "/BaseFont /Name"
    let marker = "/BaseFont /";
    let pos = obj_text.find(marker)?;
    let rest = &obj_text[pos + marker.len()..];
    let end = rest
        .find(|c: char| c.is_whitespace() || c == '>' || c == '/')
        .unwrap_or(rest.len());
    let name = &rest[..end];
    if name.is_empty() {
        return None;
    }
    // Strip subset prefix (e.g. "ABCDEF+LinLibertineT" → "LinLibertineT")
    Some(name.split('+').next_back().unwrap_or(name).to_string())
}

fn extract_encoding_ref(obj_text: &str) -> Option<u32> {
    // Match "/Encoding N 0 R"
    let marker = "/Encoding ";
    let pos = obj_text.find(marker)?;
    let rest = &obj_text[pos + marker.len()..];
    // Next token is the object number
    let end = rest.find(|c: char| c.is_whitespace()).unwrap_or(rest.len());
    rest[..end].parse().ok()
}

// --------------------------------------------------------------------------
// Helpers
// --------------------------------------------------------------------------

fn meta_tag(info: &PdfMetadata<'_>, tag: PdfDocumentMetadataTagType) -> Option<String> {
    info.get(tag)
        .map(|t| t.value().to_string())
        .filter(|v| !v.trim().is_empty())
}

/// Candidate paths for the pdfium dylib shipped inside `pypdfium2_raw`.
///
/// pypdfium2_raw installs the native library alongside its Python package in
/// `<prefix>/lib/pythonX.Y/site-packages/pypdfium2_raw/libpdfium.{dylib,so}`.
/// We probe several common prefixes so the CLI works without any env-var setup
/// as long as pypdfium2 is installed in a standard conda or pip environment.
fn pypdfium2_candidates() -> Vec<std::path::PathBuf> {
    #[cfg(target_os = "macos")]
    let libname = "libpdfium.dylib";
    #[cfg(target_os = "linux")]
    let libname = "libpdfium.so";
    #[cfg(target_os = "windows")]
    let libname = "pdfium.dll";

    let mut candidates: Vec<std::path::PathBuf> = Vec::new();

    // Directories to probe for `pythonX.Y/site-packages/pypdfium2_raw/`.
    let mut prefixes: Vec<std::path::PathBuf> = Vec::new();

    // $CONDA_PREFIX covers active conda environment.
    if let Ok(p) = std::env::var("CONDA_PREFIX") {
        prefixes.push(p.into());
    }

    // $VIRTUAL_ENV covers active venv / virtualenv.
    if let Ok(p) = std::env::var("VIRTUAL_ENV") {
        prefixes.push(p.into());
    }

    // Common hard-coded fallbacks.
    if let Some(home) = std::env::var_os("HOME") {
        let home = std::path::PathBuf::from(home);
        prefixes.push(home.join("miniconda3"));
        prefixes.push(home.join("anaconda3"));
        prefixes.push(home.join("miniforge3"));
        prefixes.push(home.join(".local")); // pip install --user on Linux
    }
    prefixes.push("/usr/local".into());
    prefixes.push("/opt/homebrew".into());

    for prefix in &prefixes {
        let lib = prefix.join("lib");
        if let Ok(rd) = std::fs::read_dir(&lib) {
            for entry in rd.flatten() {
                let name = entry.file_name();
                let name = name.to_string_lossy();
                if name.starts_with("python") {
                    let candidate = entry
                        .path()
                        .join("site-packages")
                        .join("pypdfium2_raw")
                        .join(libname);
                    if candidate.exists() {
                        candidates.push(candidate);
                    }
                }
            }
        }
    }

    candidates
}
