mod blocks;
mod chars;
mod columns;
mod heading;
mod lines;
mod tables;

use crate::types::{Block, BlockType, Page, RawPage};

/// Full layout pipeline: raw chars → reading-ordered page.
pub fn process_page(raw: RawPage) -> Page {
    let page_number = raw.index + 1; // convert to 1-indexed
    let width = raw.width;
    let height = raw.height;

    if raw.chars.is_empty() {
        return Page {
            page_number,
            width,
            height,
            blocks: vec![],
        };
    }

    // 1. Normalise and filter characters.
    let cleaned = chars::clean(raw.chars);

    // 2. Detect column bands from the x-projection of all characters.
    let columns = columns::detect(&cleaned, width);

    // 3a. Detect tables from PDF line/rect objects (primary path).
    //     Do this before block building so table chars are not consumed into
    //     text paragraphs.  Chars inside detected table regions are then
    //     excluded from the block-building step.
    let table_blocks = tables::detect_line_tables(&raw.path_lines, &cleaned);

    // Collect table regions so we can exclude their chars from text layout.
    let table_bboxes: Vec<crate::types::Bbox> =
        table_blocks.iter().map(|b| b.bbox.clone()).collect();

    // Filter out chars that belong to a table (they are already in table cells).
    let text_chars: Vec<_> = cleaned
        .into_iter()
        .filter(|c| {
            let cx = (c.bbox.x0 + c.bbox.x1) / 2.0;
            let cy = (c.bbox.y0 + c.bbox.y1) / 2.0;
            !table_bboxes
                .iter()
                .any(|tb| cx >= tb.x0 && cx <= tb.x1 && cy >= tb.y0 && cy <= tb.y1)
        })
        .collect();

    // 3b. Group remaining characters into lines, then blocks.
    let mut raw_blocks = blocks::build(text_chars, &columns, height);

    // 4. Classify block types (headings, list items, …) using font-size stats.
    let body_font_size = heading::body_font_size(&raw_blocks);
    for block in &mut raw_blocks {
        block.block_type = heading::classify(block, body_font_size);
    }

    // 4b. Alignment-based table fallback: re-classify paragraph blocks whose
    //     lines align into stable columns (borderless tables).
    tables::detect_alignment_tables(&mut raw_blocks);

    // Merge table blocks from the line-object pass with the text blocks.
    raw_blocks.extend(table_blocks);

    // 5. Cap headings per page.
    //    H1: at most 1 per page (topmost kept, rest demoted to Paragraph).
    //    H2: at most 6 per page — backstop for residual false positives after
    //    caption detection; legitimate pages rarely exceed this.
    cap_h1_headings(&mut raw_blocks);
    cap_headings_at_level(&mut raw_blocks, 2, 6);

    // 6. Assign reading order and sort.
    reading_order_sort(&mut raw_blocks, &columns, width);

    for (i, block) in raw_blocks.iter_mut().enumerate() {
        block.reading_order = i;
    }

    Page {
        page_number,
        width,
        height,
        blocks: raw_blocks,
    }
}

// ---------------------------------------------------------------------------
// Fix E — Page band detection (cross-page post-processing)
// ---------------------------------------------------------------------------

/// Zone fraction from the top/bottom edge of a page to consider as header/footer.
const PAGE_BAND_ZONE: f32 = 0.10;
/// A block text must appear on at least this many pages to be a page band.
const PAGE_BAND_MIN_PAGES: usize = 3;

/// Run after all pages are processed. Finds blocks whose text repeats in the
/// header or footer zone across ≥ PAGE_BAND_MIN_PAGES pages and tags them
/// as `PageBand` so they are excluded from text/markdown output.
pub fn detect_page_bands(pages: &mut [Page]) {
    use std::collections::{HashMap, HashSet};

    if pages.len() < PAGE_BAND_MIN_PAGES {
        return;
    }

    // Count how many pages carry each normalised text in the header/footer zone.
    let mut text_page_count: HashMap<String, usize> = HashMap::new();

    for page in pages.iter() {
        let header_y = page.height * PAGE_BAND_ZONE;
        let footer_y = page.height * (1.0 - PAGE_BAND_ZONE);

        // Use a set so a text that appears twice on the same page is only counted once.
        let mut seen: HashSet<String> = HashSet::new();

        for block in &page.blocks {
            let in_header = block.bbox.y1 <= header_y;
            let in_footer = block.bbox.y0 >= footer_y;
            if !in_header && !in_footer {
                continue;
            }
            let norm = normalise_band_text(&block.text);
            if norm.is_empty() {
                continue;
            }
            if seen.insert(norm.clone()) {
                *text_page_count.entry(norm).or_insert(0) += 1;
            }
        }
    }

    // Collect texts that qualify as page bands.
    let band_texts: HashSet<String> = text_page_count
        .into_iter()
        .filter(|(_, n)| *n >= PAGE_BAND_MIN_PAGES)
        .map(|(t, _)| t)
        .collect();

    if band_texts.is_empty() {
        return;
    }

    // Tag matching blocks.
    for page in pages.iter_mut() {
        let header_y = page.height * PAGE_BAND_ZONE;
        let footer_y = page.height * (1.0 - PAGE_BAND_ZONE);

        for block in &mut page.blocks {
            let in_header = block.bbox.y1 <= header_y;
            let in_footer = block.bbox.y0 >= footer_y;
            if !in_header && !in_footer {
                continue;
            }
            if band_texts.contains(&normalise_band_text(&block.text)) {
                block.block_type = BlockType::PageBand;
            }
        }
    }
}

/// Normalise band text for comparison: lowercase, collapsed whitespace.
fn normalise_band_text(text: &str) -> String {
    text.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_ascii_lowercase()
}

// ---------------------------------------------------------------------------
// H1 cap
// ---------------------------------------------------------------------------

fn cap_h1_headings(blocks: &mut [Block]) {
    use crate::types::BlockType;

    let mut h1_indices: Vec<usize> = blocks
        .iter()
        .enumerate()
        .filter(|(_, b)| matches!(b.block_type, BlockType::Heading { level: 1 }))
        .map(|(i, _)| i)
        .collect();

    if h1_indices.len() <= 1 {
        return;
    }

    // Keep the topmost H1 (smallest y0); demote all others to Paragraph.
    h1_indices.sort_by(|&a, &b| blocks[a].bbox.y0.partial_cmp(&blocks[b].bbox.y0).unwrap());
    for &idx in &h1_indices[1..] {
        blocks[idx].block_type = BlockType::Paragraph;
    }
}

/// General heading cap: keep the topmost `max_count` blocks at `level`;
/// demote the rest to Paragraph.
fn cap_headings_at_level(blocks: &mut [Block], level: u8, max_count: usize) {
    use crate::types::BlockType;

    let mut indices: Vec<usize> = blocks
        .iter()
        .enumerate()
        .filter(|(_, b)| matches!(b.block_type, BlockType::Heading { level: l } if l == level))
        .map(|(i, _)| i)
        .collect();

    if indices.len() <= max_count {
        return;
    }

    indices.sort_by(|&a, &b| blocks[a].bbox.y0.partial_cmp(&blocks[b].bbox.y0).unwrap());
    for &idx in &indices[max_count..] {
        blocks[idx].block_type = BlockType::Paragraph;
    }
}

// ---------------------------------------------------------------------------
// Reading-order sort
// ---------------------------------------------------------------------------
//
// Strategy:
//   - "Full-width" blocks (x-span covers more than one column band) are
//     sorted globally by their top-edge — they are headers, titles, or
//     footers that belong in the main stream.
//   - "Column" blocks are assigned to their dominant column and sorted
//     by (column_index, y0) so left-column comes before right-column.

fn reading_order_sort(blocks: &mut [Block], columns: &[columns::ColumnBand], page_width: f32) {
    // Attach sort keys and sort.
    let col_count = columns.len().max(1);

    blocks.sort_by(|a, b| {
        let ka = sort_key(a, columns, col_count, page_width);
        let kb = sort_key(b, columns, col_count, page_width);
        ka.partial_cmp(&kb).unwrap()
    });
}

/// Returns a (primary, secondary) sort key as two f32 packed into one f64.
fn sort_key(
    block: &Block,
    columns: &[columns::ColumnBand],
    col_count: usize,
    page_width: f32,
) -> f64 {
    let col_idx = dominant_column(block, columns, col_count, page_width);
    // Pack: primary = column index (0..N), secondary = y0 within column.
    // Use page_width as a scale factor so column index dominates.
    col_idx as f64 * 1_000_000.0 + block.bbox.y0 as f64
}

fn dominant_column(
    block: &Block,
    columns: &[columns::ColumnBand],
    col_count: usize,
    page_width: f32,
) -> usize {
    if columns.is_empty() || col_count <= 1 {
        return 0;
    }

    // Full-width block: spans the majority of the page → treat as column 0
    // so it sorts globally by y-position alongside column content.
    let block_span = block.bbox.x1 - block.bbox.x0;
    if block_span > page_width * 0.6 {
        return 0;
    }

    // Find the column whose centre is nearest to the block's centre x.
    let cx = (block.bbox.x0 + block.bbox.x1) * 0.5;
    let mut best_idx = 0;
    let mut best_dist = f32::MAX;
    for (i, col) in columns.iter().enumerate() {
        let dist = ((col.x0 + col.x1) * 0.5 - cx).abs();
        if dist < best_dist {
            best_dist = dist;
            best_idx = i;
        }
    }
    best_idx
}
