/// Character normalisation before layout analysis.
use unicode_normalization::UnicodeNormalization;

use crate::types::RawChar;

/// Filter noise and normalise unicode in a character stream.
pub fn clean(chars: Vec<RawChar>) -> Vec<RawChar> {
    let mut out = Vec::with_capacity(chars.len());

    for c in chars {
        // Normalise common ligatures that pdfium may return as single codepoints.
        // NFKC can expand a ligature into multiple chars (e.g. ﬃ → "ffi"),
        // so we iterate all resulting chars and emit one RawChar each, sharing
        // the original bbox.  This is approximate (all components share the
        // ligature glyph bbox) but produces correct text.
        let normalised: String = c.ch.to_string().nfkc().collect();

        for ch in normalised.chars() {
            // Drop whitespace and invisible characters.
            // Space glyphs (U+0020) are discarded: word spacing is reconstructed
            // from bbox gaps in lines.rs / chars_in_bbox().
            if ch.is_whitespace() {
                continue;
            }
            // BOM, zero-width space, soft hyphen
            if ch == '\u{FEFF}' || ch == '\u{200B}' || ch == '\u{00AD}' {
                continue;
            }

            let mut expanded = c.clone();
            expanded.ch = ch;

            // Deduplicate overlapping characters (bold drawn twice at same pos).
            let is_dup = out.last().is_some_and(|prev: &RawChar| {
                prev.ch == expanded.ch
                    && (prev.bbox.x0 - expanded.bbox.x0).abs() < 0.5
                    && (prev.bbox.y0 - expanded.bbox.y0).abs() < 0.5
            });

            if !is_dup {
                out.push(expanded);
            }
        }
    }

    out
}
