use crate::types::{Block, BlockType, Document, Page};

fn render_table(block: &Block) -> String {
    let grid = match &block.table {
        Some(g) if !g.is_empty() => g,
        _ => return block.text.clone(), // fallback to plain text
    };

    let col_count = grid.iter().map(|r| r.len()).max().unwrap_or(0);
    if col_count == 0 {
        return String::new();
    }

    let mut out = String::new();

    for (i, row) in grid.iter().enumerate() {
        // Pad row to col_count
        let cells: Vec<&str> = (0..col_count)
            .map(|c| row.get(c).map(|s| s.as_str()).unwrap_or(""))
            .collect();

        out.push('|');
        for cell in &cells {
            out.push(' ');
            out.push_str(cell.trim());
            out.push_str(" |");
        }
        out.push('\n');

        // After the first row, emit the separator line.
        if i == 0 {
            out.push('|');
            for _ in 0..col_count {
                out.push_str(" --- |");
            }
            out.push('\n');
        }
    }

    out.trim_end().to_string()
}

/// Render the document as GitHub-flavoured Markdown.
pub fn to_markdown(doc: &Document) -> String {
    doc.pages
        .iter()
        .map(page_to_md)
        .collect::<Vec<_>>()
        .join("\n\n---\n\n") // page break
}

fn page_to_md(page: &Page) -> String {
    page.blocks
        .iter()
        .map(block_to_md)
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("\n\n")
}

fn block_to_md(block: &Block) -> String {
    let text = &block.text;
    if text.trim().is_empty() {
        return String::new();
    }

    match &block.block_type {
        BlockType::Heading { level } => {
            let prefix = "#".repeat(*level as usize);
            format!("{} {}", prefix, text.trim())
        }
        BlockType::ListItem => {
            let t = text.trim();
            if t.starts_with("- ") || t.starts_with("* ") || t.starts_with("• ") {
                t.to_string()
            } else {
                format!("- {t}")
            }
        }
        BlockType::Caption => format!("*{}*", text.trim()),
        BlockType::PageBand => String::new(), // excluded from output
        BlockType::Table => render_table(block),
        _ => text.trim().to_string(),
    }
}
