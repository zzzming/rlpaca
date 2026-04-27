/// Heading detection via font-size heuristics.
///
/// Steps:
///   1. Compute the document's "body" font size as the weighted mode across
///      all blocks on the page.
///   2. For each block, check for captions, numbered section patterns, and
///      font-size ratios vs body size.
///   3. Assign H1–H6 based on ratio and/or numbering depth.
use crate::types::{Block, BlockType};

/// Ratio thresholds above which a block is considered a heading.
const H1_RATIO: f32 = 1.8;
const H2_RATIO: f32 = 1.4;
const H3_RATIO: f32 = 1.15;

/// Classify a block given the page's body font size.
pub fn classify(block: &Block, body_fs: f32) -> BlockType {
    if body_fs <= 0.0 {
        return BlockType::Paragraph;
    }

    // List-item heuristic: short line starting with a bullet or number.
    if looks_like_list_item(block) {
        return BlockType::ListItem;
    }

    // Fix A: captions are never headings, even when their font is large.
    // Check before the line-count guard so multi-line captions get Caption
    // rather than falling through to Paragraph.
    if looks_like_caption(block) {
        return BlockType::Caption;
    }

    // Fix 1: real headings are short — a 3+ line block is body text or a
    // banner (license notice, abstract, etc.), never a section heading.
    if block.lines.len() > 2 {
        return BlockType::Paragraph;
    }

    // Fix B: numbered section headings ("1 Introduction", "3.1 Encoder").
    // Detected by a digit-dot prefix followed by an uppercase word.
    // Works regardless of font size — many academic PDFs set section numbers
    // at the same size as body text.
    if let Some(h) = numbered_section_heading(block) {
        return h;
    }

    let block_fs = dominant_block_fs(block);
    if block_fs <= 0.0 {
        return BlockType::Paragraph;
    }

    // Fix 2: floor body_fs at 8pt so pages dominated by tiny figure axis
    // labels don't produce absurdly high ratios for normal-sized text.
    let effective_body_fs = body_fs.max(8.0);

    let ratio = block_fs / effective_body_fs;

    let size_heading = if ratio >= H1_RATIO {
        Some(BlockType::Heading { level: 1 })
    } else if ratio >= H2_RATIO {
        Some(BlockType::Heading { level: 2 })
    } else if ratio >= H3_RATIO {
        Some(BlockType::Heading { level: 3 })
    } else {
        None
    };

    if let Some(h) = size_heading {
        return h;
    }

    // Fix 3: bold at body size → subsection heading (H3 if 1-2 lines, bold majority).
    if block_is_bold(block) {
        return BlockType::Heading { level: 3 };
    }

    // Fix D: ALL CAPS short headings — documents that use capitalisation instead
    // of font size for section titles (legal, medical, some older academic styles).
    if looks_like_allcaps_heading(block) {
        return BlockType::Heading { level: 2 };
    }

    BlockType::Paragraph
}

/// Compute the body (most common) font size across all blocks on the page.
/// Weighted by character count so that a few large headings don't skew the mode.
pub fn body_font_size(blocks: &[Block]) -> f32 {
    let mut buckets: std::collections::HashMap<u32, usize> = std::collections::HashMap::new();

    for block in blocks {
        for line in &block.lines {
            for span in &line.spans {
                if span.font_size > 0.0 {
                    let k = (span.font_size * 2.0).round() as u32; // 0.5-pt resolution
                    *buckets.entry(k).or_insert(0) += span.text.len();
                }
            }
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

// ---------------------------------------------------------------------------
// Fix A — Caption detection
// ---------------------------------------------------------------------------

/// Returns true when the block looks like a figure/table/equation caption.
/// Matches: "Figure 3:", "Fig. 2a", "Table S1", "Algorithm 1", etc.
/// Does NOT match: "Table of Contents" (lowercase after prefix).
fn looks_like_caption(block: &Block) -> bool {
    let text = block.text.trim_start();
    let lower = text.to_ascii_lowercase();

    // Common caption lead words (case-insensitive prefix match).
    let prefixes: &[&str] = &[
        "figure",
        "fig.",
        "table",
        "tab.",
        "equation",
        "eq.",
        "algorithm",
        "listing",
        "plate",
        "scheme",
        "chart",
        "supplementary figure",
        "supplementary table",
        "extended data figure",
        "extended data table",
    ];

    for prefix in prefixes {
        if lower.starts_with(prefix) {
            // After the prefix, require a digit OR an uppercase letter.
            // This accepts "Figure 3", "Table S1", "Fig. A" but rejects
            // "Table of Contents" (next non-space char is lowercase 'o').
            let rest = &text[prefix.len()..].trim_start();
            let first = rest.chars().next();
            if first
                .map(|c| c.is_ascii_digit() || c.is_ascii_uppercase())
                .unwrap_or(false)
            {
                return true;
            }
        }
    }
    false
}

// ---------------------------------------------------------------------------
// Fix B — Numbered section headings
// ---------------------------------------------------------------------------

/// Detects section headings by their numeric prefix: "1 Introduction",
/// "3.1 Encoder and Decoder Stacks", "A.1 Proof".
///
/// Heading level is inferred from numbering depth:
///   depth 1  ("1 …")     → H2  (H1 reserved for the document title)
///   depth 2  ("1.1 …")   → H3
///   depth 3+ ("1.1.1 …") → H4
fn numbered_section_heading(block: &Block) -> Option<BlockType> {
    let text = block.text.trim_start();
    let mut chars = text.char_indices().peekable();

    // Must start with a digit or uppercase letter (appendix: "A.1 …").
    let first = chars.peek().map(|(_, c)| *c)?;
    if !first.is_ascii_digit() && !first.is_ascii_uppercase() {
        return None;
    }

    // Parse the numbering prefix: (digit+ | uppercase)(\.digit+)*.
    let mut depth = 1usize;
    let mut pos = 0usize;

    // First segment: one or more digits or a single uppercase letter.
    if first.is_ascii_digit() {
        while chars
            .peek()
            .map(|(_, c)| c.is_ascii_digit())
            .unwrap_or(false)
        {
            pos = chars.next().map(|(i, _)| i + 1).unwrap_or(pos);
        }
    } else {
        // Single uppercase letter (appendix label like "A" or "B").
        pos = chars.next().map(|(i, _)| i + 1).unwrap_or(pos);
    }

    // Additional ".digit+" segments.
    loop {
        // Peek at next two chars: must be '.' then digit.
        let mut tmp = chars.clone();
        match (tmp.next(), tmp.next()) {
            (Some((_, '.')), Some((_, c))) if c.is_ascii_digit() => {
                depth += 1;
                // Consume '.'
                pos = chars.next().map(|(i, _)| i + 1).unwrap_or(pos);
                // Consume digits.
                while chars
                    .peek()
                    .map(|(_, c)| c.is_ascii_digit())
                    .unwrap_or(false)
                {
                    pos = chars.next().map(|(i, _)| i + 1).unwrap_or(pos);
                }
            }
            _ => break,
        }
    }

    // Must be followed by whitespace.
    if !chars
        .peek()
        .map(|(_, c)| c.is_whitespace())
        .unwrap_or(false)
    {
        return None;
    }
    // Consume whitespace.
    while chars
        .peek()
        .map(|(_, c)| c.is_whitespace())
        .unwrap_or(false)
    {
        pos = chars.next().map(|(i, _)| i + 1).unwrap_or(pos);
    }

    // Must be followed by an uppercase letter (start of heading text, not e.g. a list).
    let heading_start = chars.peek().map(|(_, c)| *c)?;
    if !heading_start.is_alphabetic() {
        return None;
    }
    // Reject if the heading text is very short (single char — likely a label, not a heading).
    let remaining = &text[pos..];
    if remaining.trim().len() < 2 {
        return None;
    }

    let level = match depth {
        1 => 2,
        2 => 3,
        _ => 4,
    };
    Some(BlockType::Heading { level })
}

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

fn dominant_block_fs(block: &Block) -> f32 {
    let mut buckets: std::collections::HashMap<u32, usize> = std::collections::HashMap::new();
    for line in &block.lines {
        for span in &line.spans {
            if span.font_size > 0.0 {
                let k = span.font_size.round() as u32;
                *buckets.entry(k).or_insert(0) += span.text.len();
            }
        }
    }
    if buckets.is_empty() {
        return 0.0;
    }
    let mode_key = buckets
        .into_iter()
        .max_by_key(|(_, v)| *v)
        .map(|(k, _)| k)
        .unwrap_or(0);
    mode_key as f32
}

/// True when the majority of non-whitespace characters in the block are bold.
fn block_is_bold(block: &Block) -> bool {
    let mut bold = 0usize;
    let mut total = 0usize;
    for line in &block.lines {
        for span in &line.spans {
            let n = span.text.chars().filter(|c| !c.is_whitespace()).count();
            total += n;
            if span.is_bold {
                bold += n;
            }
        }
    }
    total > 0 && bold * 2 > total
}

// ---------------------------------------------------------------------------
// Fix D — ALL CAPS heading detection
// ---------------------------------------------------------------------------

/// Returns true for short, all-uppercase blocks that are likely section headings.
///
/// Matches:  "INTRODUCTION", "METHODS AND MATERIALS", "2. RESULTS"
/// Rejects:  mixed-case text, long sentences, single letters, acronym soup
fn looks_like_allcaps_heading(block: &Block) -> bool {
    // Only single-line blocks — multi-line ALL CAPS is usually a banner or table cell.
    if block.lines.len() != 1 {
        return false;
    }

    let text = block.text.trim();

    // Collect only alphabetic characters to test case.
    let alpha: Vec<char> = text.chars().filter(|c| c.is_alphabetic()).collect();

    // Need at least 3 alphabetic characters to avoid matching "I.", "A.", etc.
    if alpha.len() < 3 {
        return false;
    }

    // All alphabetic chars must be uppercase.
    if !alpha.iter().all(|c| c.is_uppercase()) {
        return false;
    }

    // Word count guard: between 1 and 6 words.
    // Longer ALL CAPS text is usually a banner, pull-quote, or table header row.
    let word_count = text.split_whitespace().count();
    if word_count == 0 || word_count > 6 {
        return false;
    }

    true
}

fn looks_like_list_item(block: &Block) -> bool {
    // Only single-line blocks can reliably be classified as list items here.
    if block.lines.len() != 1 {
        return false;
    }

    let trimmed = block.text.trim_start();

    // Common bullet/number patterns.
    if trimmed.starts_with('•')
        || trimmed.starts_with('·')
        || trimmed.starts_with('◦')
        || trimmed.starts_with('–')
        || trimmed.starts_with('-')
        || trimmed.starts_with('*')
    {
        return true;
    }

    // Numbered list: "1.", "2.", "1)", "a.", etc.
    // But NOT "3.1 Section" — a digit followed by '.' followed by another digit
    // is a section number, not a list item; let numbered_section_heading handle it.
    let chars: Vec<char> = trimmed.chars().take(4).collect();
    if chars.len() >= 2 {
        let first = chars[0];
        let second = chars[1];
        let third = chars.get(2).copied();
        if first.is_ascii_alphanumeric() && (second == '.' || second == ')') {
            // Skip if it looks like a section number: digit '.' digit.
            let is_section_number =
                second == '.' && third.map(|c| c.is_ascii_digit()).unwrap_or(false);
            if !is_section_number {
                return true;
            }
        }
    }

    false
}
