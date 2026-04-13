/// Character normalisation before layout analysis.
use unicode_normalization::UnicodeNormalization;

use crate::types::RawChar;

/// Filter noise and normalise unicode in a character stream.
pub fn clean(chars: Vec<RawChar>) -> Vec<RawChar> {
    let mut out = Vec::with_capacity(chars.len());

    for mut c in chars {
        // Normalise common ligatures that pdfium may return as single codepoints.
        let normalised: String = c.ch.to_string().nfkc().collect();
        let ch = match normalised.chars().next() {
            Some(ch) => ch,
            None => continue,
        };

        // Drop zero-width characters and pure whitespace chars that have no
        // visible bounding box (space chars are handled during word grouping).
        if ch == '\u{FEFF}' || ch == '\u{200B}' || ch == '\u{00AD}' {
            // BOM, zero-width space, soft hyphen — skip
            continue;
        }

        c.ch = ch;

        // Deduplicate overlapping characters: some PDFs render bold text by
        // drawing the same char twice at the same position. We keep the first
        // occurrence and skip subsequent ones that are nearly identical.
        let is_dup = out.last().map_or(false, |prev: &RawChar| {
            prev.ch == c.ch
                && (prev.bbox.x0 - c.bbox.x0).abs() < 0.5
                && (prev.bbox.y0 - c.bbox.y0).abs() < 0.5
        });

        if !is_dup {
            out.push(c);
        }
    }

    out
}
