/// Groups raw characters into visual lines and spans.
///
/// A "line" is a set of characters whose vertical centres are within
/// `y_tolerance` of each other. Within a line, characters are sorted left-to-
/// right, then grouped into Span runs by font-size proximity.
use crate::types::{Bbox, Line, RawChar, Span};

/// Characters whose y-centres differ by less than this multiple of the
/// dominant font size on the page are considered to be on the same line.
const LINE_Y_TOLERANCE_FACTOR: f32 = 0.6;

/// Gap > WORD_SPLIT_FACTOR × font_size → new span (also inserts a space).
const WORD_SPLIT_FACTOR: f32 = 0.30;
/// Gap > WORD_SPACE_FACTOR × font_size → insert a space within the current span.
const WORD_SPACE_FACTOR: f32 = 0.15;

pub fn group_into_lines(mut chars: Vec<RawChar>) -> Vec<Line> {
    if chars.is_empty() {
        return vec![];
    }

    // Estimate the dominant (body) font size so we can set a sensible tolerance.
    let dominant_fs = dominant_font_size(&chars);
    let y_tol = (dominant_fs * LINE_Y_TOLERANCE_FACTOR).max(2.0);

    // Sort by (centre_y, x0) — approximates reading order.
    chars.sort_by(|a, b| {
        a.center_y()
            .partial_cmp(&b.center_y())
            .unwrap()
            .then(a.bbox.x0.partial_cmp(&b.bbox.x0).unwrap())
    });

    let mut lines: Vec<Vec<RawChar>> = Vec::new();
    let mut current: Vec<RawChar> = Vec::new();
    let mut line_y_mean: f32 = chars[0].center_y();

    for ch in chars {
        let cy = ch.center_y();
        if (cy - line_y_mean).abs() <= y_tol {
            // Same line — update running mean.
            let n = current.len() as f32;
            line_y_mean = (line_y_mean * n + cy) / (n + 1.0);
            current.push(ch);
        } else {
            // New line.
            if !current.is_empty() {
                current.sort_by(|a, b| a.bbox.x0.partial_cmp(&b.bbox.x0).unwrap());
                lines.push(std::mem::take(&mut current));
            }
            line_y_mean = cy;
            current.push(ch);
        }
    }
    if !current.is_empty() {
        current.sort_by(|a, b| a.bbox.x0.partial_cmp(&b.bbox.x0).unwrap());
        lines.push(current);
    }

    // Convert each run of RawChars into a Line with Spans.
    lines.into_iter().map(chars_to_line).collect()
}

// ---------------------------------------------------------------------------
// Build a Line (with spans) from a sorted character run
// ---------------------------------------------------------------------------

fn chars_to_line(chars: Vec<RawChar>) -> Line {
    if chars.is_empty() {
        return Line {
            spans: vec![],
            bbox: Bbox {
                x0: 0.0,
                y0: 0.0,
                x1: 0.0,
                y1: 0.0,
            },
        };
    }

    let line_bbox = chars
        .iter()
        .fold(chars[0].bbox.clone(), |acc, c| acc.union(&c.bbox));

    let mut spans: Vec<Span> = Vec::new();
    let mut span_text = String::new();
    let mut span_bbox = chars[0].bbox.clone();
    let mut span_fs = chars[0].font_size;
    let mut span_bold = chars[0].is_bold;
    let mut prev_x1 = chars[0].bbox.x1;

    let flush = |spans: &mut Vec<Span>, text: &mut String, bbox: &Bbox, fs: f32, bold: bool| {
        if !text.is_empty() {
            spans.push(Span {
                text: text.clone(),
                bbox: bbox.clone(),
                font_size: fs,
                is_bold: bold,
            });
            text.clear();
        }
    };

    for ch in chars {
        let gap = ch.bbox.x0 - prev_x1;
        let fs = ch.font_size;
        let em = fs.max(span_fs).max(1.0);
        let split_gap = em * WORD_SPLIT_FACTOR;
        let space_gap = em * WORD_SPACE_FACTOR;

        let font_changed = (span_fs > 0.0 && fs > 0.0 && (span_fs - fs).abs() > span_fs * 0.15)
            || ch.is_bold != span_bold; // bold transition always splits

        if (gap > split_gap || font_changed) && !span_text.is_empty() {
            if gap > space_gap {
                span_text.push(' ');
            }
            flush(&mut spans, &mut span_text, &span_bbox, span_fs, span_bold);
            span_bbox = ch.bbox.clone();
            span_fs = ch.font_size;
        } else if gap > space_gap && !span_text.is_empty() {
            span_text.push(' ');
        }

        span_text.push(ch.ch);
        span_bbox = span_bbox.union(&ch.bbox);
        if ch.font_size > 0.0 {
            span_fs = ch.font_size;
        }
        span_bold = ch.is_bold;
        prev_x1 = ch.bbox.x1;
    }

    flush(&mut spans, &mut span_text, &span_bbox, span_fs, span_bold);

    Line {
        spans,
        bbox: line_bbox,
    }
}

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

/// Statistical mode of font sizes (weighted by character count), used to
/// determine the body text size so that headings can be detected by ratio.
fn dominant_font_size(chars: &[RawChar]) -> f32 {
    if chars.is_empty() {
        return 12.0;
    }

    // Bin font sizes into 0.5-pt buckets and find the most common bucket.
    let mut buckets: std::collections::HashMap<u32, u32> = std::collections::HashMap::new();
    for c in chars {
        if c.font_size > 0.0 {
            let key = (c.font_size * 2.0).round() as u32; // 0.5-pt resolution
            *buckets.entry(key).or_insert(0) += 1;
        }
    }

    if buckets.is_empty() {
        return 12.0;
    }

    let mode_key = buckets
        .into_iter()
        .max_by_key(|(_, v)| *v)
        .map(|(k, _)| k)
        .unwrap_or(24);
    mode_key as f32 / 2.0
}
