/// Table detection: hybrid approach.
///
/// Primary path  — PDF line/rect objects:
///   Parses horizontal and vertical line segments already extracted from
///   pdfium path objects.  When these form a grid (≥2 H-lines × ≥2 V-lines),
///   cells are defined by the grid intersections and text is assigned from
///   the cleaned character data.
///
/// Fallback path — text-alignment heuristic:
///   For blocks that contain ≥4 lines, check whether word-start x-positions
///   cluster into ≥2 stable columns across those lines.  If so, the block is
///   re-classified as a Table and its lines become rows.
use crate::types::{Bbox, Block, BlockType, RawChar, RawLine};

// ---------------------------------------------------------------------------
// Tuning constants
// ---------------------------------------------------------------------------

/// Lines within this many points of each other are merged into one grid line.
const SNAP: f32 = 3.0;
/// Minimum line length (pt) to be considered a table border.
const MIN_LEN: f32 = 8.0;
/// Extra padding (pt) when assigning chars to a cell bbox.
const CELL_PAD: f32 = 1.5;
/// Minimum lines (rows or cols) to form a valid table grid.
const MIN_GRID_LINES: usize = 2;
/// Minimum number of text-bearing cells for a grid region to be accepted.
const MIN_POPULATED_CELLS: usize = 2;

// ---------------------------------------------------------------------------
// Fallback path constants
// ---------------------------------------------------------------------------

/// Snap tolerance (pt) when clustering gap-boundary x-positions.
const COL_SNAP: f32 = 6.0;
/// Minimum number of stable column gaps to infer a table (gaps = columns − 1,
/// so GAP_MIN_COUNT = 2 means ≥ 3 columns).
/// 2-column detection is too error-prone (page-layout 2-col text always has
/// one consistent gap at mid-block) so we require at least 3 columns.
const GAP_MIN_COUNT: usize = 2;
/// Minimum number of data lines in a block to attempt alignment detection.
const ALIGN_MIN_LINES: usize = 4;
/// A whitespace gap wider than this many times the local font-size is treated
/// as a potential column separator.
const GAP_MIN_EM: f32 = 1.2;
/// A gap boundary must appear in at least this fraction of lines to be "stable".
const GAP_LINE_FRACTION: f32 = 0.55;

// ---------------------------------------------------------------------------
// Primary path: grid detection from path objects
// ---------------------------------------------------------------------------

/// Detect table grids from PDF path line objects.
/// Returns Table blocks (one per detected grid); the caller removes text blocks
/// that fall inside these regions.
pub fn detect_line_tables(path_lines: &[RawLine], chars: &[RawChar]) -> Vec<Block> {
    let h: Vec<f32> = cluster(
        path_lines
            .iter()
            .filter(|l| l.is_horizontal() && l.length() >= MIN_LEN)
            .map(|l| l.y0),
    );
    let v: Vec<f32> = cluster(
        path_lines
            .iter()
            .filter(|l| l.is_vertical() && l.length() >= MIN_LEN)
            .map(|l| l.x0),
    );

    if h.len() < MIN_GRID_LINES || v.len() < MIN_GRID_LINES {
        return vec![];
    }

    // Support multiple independent grids by grouping lines spatially.
    // For now, if all lines span roughly the same area, treat as one table.
    // TODO: split disconnected line clusters into separate tables.
    build_table_block(&h, &v, chars)
        .map(|b| vec![b])
        .unwrap_or_default()
}

/// Cluster a set of scalar positions: values within SNAP of each other become
/// one representative value (their median).
fn cluster(values: impl Iterator<Item = f32>) -> Vec<f32> {
    let mut sorted: Vec<f32> = values.collect();
    if sorted.is_empty() {
        return vec![];
    }
    sorted.sort_by(|a, b| a.partial_cmp(b).unwrap());

    let mut groups: Vec<Vec<f32>> = Vec::new();
    let mut cur: Vec<f32> = vec![sorted[0]];

    for &v in &sorted[1..] {
        if v - cur.last().copied().unwrap_or(v) <= SNAP {
            cur.push(v);
        } else {
            groups.push(std::mem::take(&mut cur));
            cur.push(v);
        }
    }
    if !cur.is_empty() {
        groups.push(cur);
    }

    groups
        .iter()
        .map(|g| {
            let mut s = g.clone();
            s.sort_by(|a, b| a.partial_cmp(b).unwrap());
            s[s.len() / 2]
        })
        .collect()
}

fn build_table_block(h_lines: &[f32], v_lines: &[f32], chars: &[RawChar]) -> Option<Block> {
    let rows = h_lines.len() - 1;
    let cols = v_lines.len() - 1;

    let x0 = v_lines[0];
    let y0 = h_lines[0];
    let x1 = *v_lines.last().unwrap();
    let y1 = *h_lines.last().unwrap();
    let table_bbox = Bbox { x0, y0, x1, y1 };

    // Build 2D cell grid.
    let mut grid: Vec<Vec<String>> = Vec::with_capacity(rows);
    let mut populated = 0usize;

    for r in 0..rows {
        let cy0 = h_lines[r] + CELL_PAD;
        let cy1 = h_lines[r + 1] - CELL_PAD;
        let mut row_cells = Vec::with_capacity(cols);

        for c in 0..cols {
            let cx0 = v_lines[c] + CELL_PAD;
            let cx1 = v_lines[c + 1] - CELL_PAD;

            let cell_text = chars_in_bbox(chars, cx0, cy0, cx1, cy1);
            if !cell_text.trim().is_empty() {
                populated += 1;
            }
            row_cells.push(cell_text);
        }
        grid.push(row_cells);
    }

    if populated < MIN_POPULATED_CELLS {
        return None;
    }

    // Plain-text fallback for `block.text`.
    let text = grid
        .iter()
        .map(|row| row.join("\t"))
        .collect::<Vec<_>>()
        .join("\n");

    Some(Block {
        block_type: BlockType::Table,
        reading_order: 0,
        text,
        bbox: table_bbox,
        lines: vec![],
        table: Some(grid),
    })
}

/// Collect and sort chars whose centre falls within the given bbox.
fn chars_in_bbox(chars: &[RawChar], x0: f32, y0: f32, x1: f32, y1: f32) -> String {
    let inside: Vec<&RawChar> = chars
        .iter()
        .filter(|c| {
            let cx = (c.bbox.x0 + c.bbox.x1) / 2.0;
            let cy = (c.bbox.y0 + c.bbox.y1) / 2.0;
            cx >= x0 && cx <= x1 && cy >= y0 && cy <= y1
        })
        .collect();

    if inside.is_empty() {
        return String::new();
    }

    // Re-use the span-building logic: insert spaces for gaps.
    let mut text = String::new();
    let mut prev_x1 = inside[0].bbox.x0;

    for c in inside {
        let gap = c.bbox.x0 - prev_x1;
        let em = c.font_size.max(1.0);
        if gap > em * 0.15 {
            text.push(' ');
        }
        text.push(c.ch);
        prev_x1 = c.bbox.x1;
    }

    text.trim().to_string()
}

// ---------------------------------------------------------------------------
// Fallback path: text-alignment heuristic
// ---------------------------------------------------------------------------

/// Scan existing blocks for alignment-based tables (borderless tables).
/// Mutates blocks in place: qualifying blocks become Table blocks.
pub fn detect_alignment_tables(blocks: &mut [Block]) {
    for block in blocks.iter_mut() {
        // Skip blocks already classified as something specific.
        if block.block_type != BlockType::Paragraph {
            continue;
        }
        if block.lines.len() < ALIGN_MIN_LINES {
            continue;
        }
        if let Some(grid) = try_alignment_table(block) {
            let text = grid
                .iter()
                .map(|row| row.join("\t"))
                .collect::<Vec<_>>()
                .join("\n");
            block.block_type = BlockType::Table;
            block.text = text;
            block.table = Some(grid);
        }
    }
}

/// Returns a grid if the block's lines contain consistent large whitespace gaps
/// that indicate column boundaries (borderless table detection).
///
/// Strategy: for each line, find spans with a gap > GAP_MIN_EM font-sizes
/// between them.  The right-edge of the left span ("gap start") is recorded.
/// Gap-start positions that appear in ≥ GAP_LINE_FRACTION of all lines are
/// treated as stable column boundaries.
///
/// This is more robust than span-start alignment for LaTeX-generated PDFs,
/// where every word is a separate span — word spacing is < 0.5 em and never
/// qualifies as a column gap.
fn try_alignment_table(block: &Block) -> Option<Vec<Vec<String>>> {
    let total_lines = block.lines.len();

    // For each line, collect gap-start x-positions for significant whitespace.
    // Skip lines with fewer than 2 spans (no internal gaps possible).
    let line_gaps: Vec<Vec<f32>> = block
        .lines
        .iter()
        .map(|line| {
            if line.spans.len() < 2 {
                return vec![];
            }
            let mut sorted: Vec<_> = line.spans.iter().collect();
            sorted.sort_by(|a, b| a.bbox.x0.partial_cmp(&b.bbox.x0).unwrap());

            let mut gaps = Vec::new();
            for pair in sorted.windows(2) {
                let left = &pair[0];
                let right = &pair[1];
                let gap = right.bbox.x0 - left.bbox.x1;
                let em = left.font_size.max(1.0);
                if gap > GAP_MIN_EM * em {
                    // Record the right-edge of the left span as the gap start.
                    gaps.push(left.bbox.x1);
                }
            }
            gaps
        })
        .collect();

    // Require at least some lines to have gaps at all.
    let lines_with_gaps = line_gaps.iter().filter(|g| !g.is_empty()).count();
    if lines_with_gaps < 2 {
        return None;
    }

    // Find gap positions stable across ≥ GAP_LINE_FRACTION of all lines.
    let boundaries = stable_gap_positions(&line_gaps, total_lines)?;

    // boundaries.len() == number of column dividers, so columns = len + 1.
    if boundaries.len() < GAP_MIN_COUNT {
        return None;
    }

    // Build grid: assign spans to columns by comparing x0 against boundaries.
    let col_count = boundaries.len() + 1;
    let grid: Vec<Vec<String>> = block
        .lines
        .iter()
        .map(|line| {
            let mut cells: Vec<String> = vec![String::new(); col_count];
            for span in &line.spans {
                let col = boundaries.iter().filter(|&&b| span.bbox.x0 > b).count();
                let col = col.min(col_count - 1);
                // Trim the span text: lines.rs adds trailing spaces as word
                // separators, which cause double-spaces when two spans from the
                // same word (split at a missing ligature glyph) land in the
                // same cell.
                let trimmed = span.text.trim();
                if trimmed.is_empty() {
                    continue;
                }
                if !cells[col].is_empty() {
                    cells[col].push(' ');
                }
                cells[col].push_str(trimmed);
            }
            cells
        })
        .collect();

    // Reject if fewer than 2 rows have content in ≥ 2 columns.
    let multi_col_rows = grid
        .iter()
        .filter(|row| row.iter().filter(|c| !c.trim().is_empty()).count() >= 2)
        .count();
    if multi_col_rows < 2 {
        return None;
    }

    Some(grid)
}

/// Cluster gap-start x-positions and return those that appear in at least
/// ⌈total_lines × GAP_LINE_FRACTION⌉ lines.
fn stable_gap_positions(line_gaps: &[Vec<f32>], total_lines: usize) -> Option<Vec<f32>> {
    use std::collections::HashMap;

    let min_count = ((total_lines as f32 * GAP_LINE_FRACTION).ceil() as usize).max(2);

    let mut counts: HashMap<u32, usize> = HashMap::new();

    for gaps in line_gaps {
        let mut seen: Vec<u32> = Vec::new();
        for &x in gaps {
            let k = (x / COL_SNAP).round() as u32;
            if !seen.contains(&k) {
                seen.push(k);
                *counts.entry(k).or_insert(0) += 1;
            }
        }
    }

    let mut stable: Vec<f32> = counts
        .into_iter()
        .filter(|(_, n)| *n >= min_count)
        .map(|(k, _)| k as f32 * COL_SNAP)
        .collect();

    stable.sort_by(|a, b| a.partial_cmp(b).unwrap());
    if stable.len() >= GAP_MIN_COUNT {
        Some(stable)
    } else {
        None
    }
}
