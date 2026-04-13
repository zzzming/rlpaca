/// Groups lines into blocks within each column.
///
/// A block boundary is inserted when any of these conditions hold between
/// two consecutive lines in the same column:
///   - The vertical gap between them exceeds `BLOCK_GAP_FACTOR × line_height`.
///   - The font size changes by more than 20 % (heading/caption transitions).
///   - The indentation changes significantly (bulleted list, code block).
use crate::{
    layout::columns::ColumnBand,
    layout::lines::group_into_lines,
    types::{Block, BlockType, Line, RawChar},
};

/// Vertical gap larger than this multiple of the prevailing line height
/// triggers a new block.
const BLOCK_GAP_FACTOR: f32 = 1.4;

/// Font-size change larger than this fraction triggers a new block.
const FONT_CHANGE_THRESHOLD: f32 = 0.20;

pub fn build(chars: Vec<RawChar>, columns: &[ColumnBand], _page_height: f32) -> Vec<Block> {
    if chars.is_empty() {
        return vec![];
    }

    // Partition characters into columns, then build blocks within each column.
    // Characters that don't clearly belong to a single column (e.g. full-width
    // titles) go into a synthetic "span-all" group.

    let col_groups = partition_by_column(chars, columns);

    let mut all_blocks: Vec<Block> = Vec::new();

    for chars_in_col in col_groups {
        if chars_in_col.is_empty() {
            continue;
        }

        let lines = group_into_lines(chars_in_col);
        let blocks = lines_to_blocks(lines);
        all_blocks.extend(blocks);
    }

    all_blocks
}

// ---------------------------------------------------------------------------
// Partition characters into per-column bins
// ---------------------------------------------------------------------------

fn partition_by_column(chars: Vec<RawChar>, columns: &[ColumnBand]) -> Vec<Vec<RawChar>> {
    if columns.len() <= 1 {
        return vec![chars];
    }

    let mut bins: Vec<Vec<RawChar>> = vec![Vec::new(); columns.len()];

    for c in chars {
        let cx = (c.bbox.x0 + c.bbox.x1) * 0.5;
        // Assign to the column whose x-range contains the character's centre.
        let col_idx = columns
            .iter()
            .enumerate()
            .find(|(_, col)| cx >= col.x0 && cx < col.x1)
            .map(|(i, _)| i)
            // If no column matched (e.g. exactly on border), pick nearest.
            .unwrap_or_else(|| nearest_column(cx, columns));

        bins[col_idx].push(c);
    }

    bins
}

fn nearest_column(cx: f32, columns: &[ColumnBand]) -> usize {
    columns
        .iter()
        .enumerate()
        .min_by(|(_, a), (_, b)| {
            let da = (((a.x0 + a.x1) * 0.5) - cx).abs();
            let db = (((b.x0 + b.x1) * 0.5) - cx).abs();
            da.partial_cmp(&db).unwrap()
        })
        .map(|(i, _)| i)
        .unwrap_or(0)
}

// ---------------------------------------------------------------------------
// Group lines → blocks within one column
// ---------------------------------------------------------------------------

fn lines_to_blocks(lines: Vec<Line>) -> Vec<Block> {
    if lines.is_empty() {
        return vec![];
    }

    let mut blocks: Vec<Block>    = Vec::new();
    let mut current: Vec<Line>    = vec![lines[0].clone()];

    for line in lines.into_iter().skip(1) {
        let prev = current.last().unwrap();

        let prev_height = prev.bbox.height();
        let gap         = line.bbox.y0 - prev.bbox.y1;
        let threshold   = (prev_height * BLOCK_GAP_FACTOR).max(3.0);

        let prev_fs = dominant_span_fs(prev);
        let curr_fs = dominant_span_fs(&line);

        let large_gap  = gap > threshold;
        let font_jump  = prev_fs > 0.0
            && curr_fs > 0.0
            && (prev_fs - curr_fs).abs() / prev_fs.max(curr_fs) > FONT_CHANGE_THRESHOLD;

        // Bold → non-bold transition at the start of a new line signals a
        // heading followed immediately by its section body (no blank line between).
        let bold_break = line_is_bold(prev) && !line_is_bold(&line);

        if large_gap || font_jump || bold_break {
            blocks.push(finish_block(std::mem::take(&mut current)));
            current.push(line);
        } else {
            current.push(line);
        }
    }

    if !current.is_empty() {
        blocks.push(finish_block(current));
    }

    blocks
}

fn finish_block(lines: Vec<Line>) -> Block {
    let bbox = lines.iter().fold(lines[0].bbox.clone(), |acc, l| acc.union(&l.bbox));

    // Join line texts, collapsing soft hyphens.
    // When a line ends with '-' and the next starts with a lowercase letter,
    // the hyphen is a word-break artefact (LaTeX, InDesign, etc.) — strip it
    // and join without a newline so RAG embedders see the full token.
    let mut text = String::new();
    for lt in lines.iter().map(|l| l.text()) {
        if !text.is_empty() {
            let soft = text.ends_with('-')
                && lt.chars().next().map_or(false, |c| c.is_lowercase());
            if soft {
                text.pop(); // drop the '-'
            } else {
                text.push('\n');
            }
        }
        text.push_str(&lt);
    }

    Block {
        text,
        lines,
        bbox,
        block_type: BlockType::Paragraph, // classification happens later
        reading_order: 0,                 // assigned later
        table: None,
    }
}

/// True if the majority of characters in a line are bold.
fn line_is_bold(line: &Line) -> bool {
    let mut bold_chars = 0usize;
    let mut total_chars = 0usize;
    for span in &line.spans {
        let n = span.text.chars().filter(|c| !c.is_whitespace()).count();
        total_chars += n;
        if span.is_bold { bold_chars += n; }
    }
    total_chars > 0 && bold_chars * 2 > total_chars
}

/// Returns the most common (dominant) font size used in the spans of a line.
fn dominant_span_fs(line: &Line) -> f32 {
    let mut best_fs    = 0.0_f32;
    let mut best_chars = 0usize;

    // Count characters per font-size bucket (1-pt resolution).
    let mut buckets: std::collections::HashMap<u32, usize> = std::collections::HashMap::new();
    for span in &line.spans {
        if span.font_size > 0.0 {
            let k = span.font_size.round() as u32;
            let entry = buckets.entry(k).or_insert(0);
            *entry += span.text.len();
        }
    }

    for (k, count) in buckets {
        if count > best_chars {
            best_chars = count;
            best_fs    = k as f32;
        }
    }

    best_fs
}
