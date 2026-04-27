use std::path::PathBuf;
use std::process;

use clap::{Parser, ValueEnum};
use rlpaca_core::backend::PdfiumBackend;

#[derive(Parser)]
#[command(
    name = "rlpaca",
    version,
    about = "High-performance PDF parser",
    long_about = "Parse a PDF and emit text, Markdown, or JSON to stdout."
)]
struct Cli {
    /// PDF file(s) to parse
    #[arg(required = true)]
    files: Vec<PathBuf>,

    /// Output format
    #[arg(short, long, value_enum, default_value = "text")]
    format: Format,

    /// Page range to extract, e.g. "1-5" or "3" (1-indexed, inclusive)
    #[arg(short, long)]
    pages: Option<String>,

    /// PDF password (for encrypted files)
    #[arg(long)]
    password: Option<String>,

    /// Separator printed between files when multiple inputs are given
    #[arg(long, default_value = "---")]
    separator: String,
}

#[derive(Copy, Clone, ValueEnum)]
enum Format {
    /// Plain text (default)
    Text,
    /// GitHub-flavoured Markdown
    Md,
    /// JSON (full block structure)
    Json,
}

fn main() {
    env_logger::init();
    let cli = Cli::parse();

    let backend = match PdfiumBackend::new() {
        Ok(b) => b,
        Err(e) => {
            eprintln!("rlpaca: failed to load pdfium: {e}");
            process::exit(1);
        }
    };

    let page_range = cli.pages.as_deref().map(parse_page_range).transpose();
    let page_range = match page_range {
        Ok(r) => r,
        Err(e) => {
            eprintln!("rlpaca: invalid --pages value: {e}");
            process::exit(1);
        }
    };

    let multiple = cli.files.len() > 1;

    for (i, path) in cli.files.iter().enumerate() {
        if multiple && i > 0 {
            println!("{}", cli.separator);
        }

        let doc = match backend.parse_file(path, cli.password.as_deref()) {
            Ok(d) => d,
            Err(e) => {
                eprintln!("rlpaca: {}: {e}", path.display());
                process::exit(1);
            }
        };

        // Apply page filter if requested.
        let doc = match &page_range {
            Some((start, end)) => filter_pages(doc, *start, *end),
            None => doc,
        };

        match cli.format {
            Format::Text => print!("{}", doc.text()),
            Format::Md => print!("{}", rlpaca_core::output::to_markdown(&doc)),
            Format::Json => match rlpaca_core::output::to_json(&doc) {
                Ok(s) => print!("{s}"),
                Err(e) => {
                    eprintln!("rlpaca: JSON serialisation error: {e}");
                    process::exit(1);
                }
            },
        }

        // Ensure output ends with a newline.
        println!();
    }
}

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

/// Parse "N" or "N-M" into an inclusive 1-indexed range.
fn parse_page_range(s: &str) -> Result<(usize, usize), String> {
    if let Some((a, b)) = s.split_once('-') {
        let start = a
            .trim()
            .parse::<usize>()
            .map_err(|_| format!("invalid number: {a}"))?;
        let end = b
            .trim()
            .parse::<usize>()
            .map_err(|_| format!("invalid number: {b}"))?;
        if start == 0 || end == 0 {
            return Err("page numbers are 1-indexed".into());
        }
        if start > end {
            return Err(format!("start {start} > end {end}"));
        }
        Ok((start, end))
    } else {
        let n = s
            .trim()
            .parse::<usize>()
            .map_err(|_| format!("invalid page number: {s}"))?;
        if n == 0 {
            return Err("page numbers are 1-indexed".into());
        }
        Ok((n, n))
    }
}

/// Return a copy of `doc` containing only pages in [start, end] (1-indexed, inclusive).
fn filter_pages(
    mut doc: rlpaca_core::types::Document,
    start: usize,
    end: usize,
) -> rlpaca_core::types::Document {
    doc.pages
        .retain(|p| p.page_number >= start && p.page_number <= end);
    doc.page_count = doc.pages.len();
    doc
}
