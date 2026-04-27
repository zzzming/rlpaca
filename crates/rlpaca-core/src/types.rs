use serde::de::{self, Deserializer, Visitor};
use serde::ser::Serializer;

/// All coordinates use **top-left origin, points (1/72 inch)**.
/// x increases right, y increases downward.
use serde::{Deserialize, Serialize};

// ---------------------------------------------------------------------------
// Raw types — internal to extraction, not exposed publicly
// ---------------------------------------------------------------------------

/// A single character as returned by pdfium, before layout analysis.
#[derive(Clone, Debug)]
pub struct RawChar {
    pub ch: char,
    /// Bounding box in top-left-origin screen coordinates.
    pub bbox: Bbox,
    /// Scaled font size in points (0.0 if unavailable).
    pub font_size: f32,
    /// True if the character's font is bold (ForceBold flag or "Bold" in font name).
    pub is_bold: bool,
}

impl RawChar {
    #[inline]
    pub fn center_y(&self) -> f32 {
        (self.bbox.y0 + self.bbox.y1) * 0.5
    }
    #[inline]
    pub fn center_x(&self) -> f32 {
        (self.bbox.x0 + self.bbox.x1) * 0.5
    }
    #[inline]
    pub fn char_height(&self) -> f32 {
        self.bbox.y1 - self.bbox.y0
    }
    #[inline]
    pub fn char_width(&self) -> f32 {
        self.bbox.x1 - self.bbox.x0
    }
}

/// A horizontal or vertical line segment extracted from a PDF path object.
/// Used for table border detection.
#[derive(Clone, Debug)]
pub struct RawLine {
    pub x0: f32,
    pub y0: f32,
    pub x1: f32,
    pub y1: f32,
}

impl RawLine {
    #[inline]
    pub fn is_horizontal(&self) -> bool {
        (self.y1 - self.y0).abs() < 1.5
    }
    #[inline]
    pub fn is_vertical(&self) -> bool {
        (self.x1 - self.x0).abs() < 1.5
    }
    #[inline]
    pub fn length(&self) -> f32 {
        let dx = self.x1 - self.x0;
        let dy = self.y1 - self.y0;
        (dx * dx + dy * dy).sqrt()
    }
}

/// Unprocessed page data straight from pdfium.
pub struct RawPage {
    /// 0-indexed.
    pub index: usize,
    pub width: f32,
    pub height: f32,
    pub chars: Vec<RawChar>,
    /// Horizontal and vertical line/rect segments from PDF drawing objects.
    /// Used for table border detection.
    pub path_lines: Vec<RawLine>,
}

// ---------------------------------------------------------------------------
// Public output types
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Bbox {
    pub x0: f32,
    pub y0: f32,
    pub x1: f32,
    pub y1: f32,
}

impl Bbox {
    #[inline]
    pub fn width(&self) -> f32 {
        self.x1 - self.x0
    }
    #[inline]
    pub fn height(&self) -> f32 {
        self.y1 - self.y0
    }
    /// Merge two bounding boxes into their union.
    pub fn union(&self, other: &Bbox) -> Bbox {
        Bbox {
            x0: self.x0.min(other.x0),
            y0: self.y0.min(other.y0),
            x1: self.x1.max(other.x1),
            y1: self.y1.max(other.y1),
        }
    }
    pub fn x_overlaps(&self, other: &Bbox) -> bool {
        self.x0 < other.x1 && other.x0 < self.x1
    }
}

/// Heading level 1-6, matching Markdown/HTML conventions.
#[derive(Clone, Debug, PartialEq)]
pub enum BlockType {
    Paragraph,
    Heading {
        level: u8,
    },
    ListItem,
    Caption,
    /// Full-width band likely to be a running header or footer.
    PageBand,
    /// A detected table. The `table` field on the owning `Block` holds the cell grid.
    Table,
}

impl BlockType {
    pub fn as_str(&self) -> &'static str {
        // (also used by serde Serialize below)
        match self {
            BlockType::Paragraph => "paragraph",
            BlockType::Heading { level: 1 } => "heading_1",
            BlockType::Heading { level: 2 } => "heading_2",
            BlockType::Heading { level: 3 } => "heading_3",
            BlockType::Heading { level: 4 } => "heading_4",
            BlockType::Heading { level: 5 } => "heading_5",
            BlockType::Heading { level: 6 } => "heading_6",
            BlockType::Heading { .. } => "heading",
            BlockType::ListItem => "list_item",
            BlockType::Caption => "caption",
            BlockType::PageBand => "page_band",
            BlockType::Table => "table",
        }
    }
}

impl Serialize for BlockType {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for BlockType {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct BtVisitor;
        impl<'de> Visitor<'de> for BtVisitor {
            type Value = BlockType;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("a block_type string")
            }
            fn visit_str<E: de::Error>(self, v: &str) -> Result<BlockType, E> {
                Ok(match v {
                    "heading_1" => BlockType::Heading { level: 1 },
                    "heading_2" => BlockType::Heading { level: 2 },
                    "heading_3" => BlockType::Heading { level: 3 },
                    "heading_4" => BlockType::Heading { level: 4 },
                    "heading_5" => BlockType::Heading { level: 5 },
                    "heading_6" => BlockType::Heading { level: 6 },
                    "list_item" => BlockType::ListItem,
                    "caption" => BlockType::Caption,
                    "page_band" => BlockType::PageBand,
                    "table" => BlockType::Table,
                    _ => BlockType::Paragraph,
                })
            }
        }
        d.deserialize_str(BtVisitor)
    }
}

/// A visually uniform run of text (same font size on the same line segment).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Span {
    pub text: String,
    pub bbox: Bbox,
    pub font_size: f32,
    pub is_bold: bool,
}

/// A single visual line — a horizontally ordered sequence of spans.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Line {
    pub spans: Vec<Span>,
    pub bbox: Bbox,
}

impl Line {
    pub fn text(&self) -> String {
        self.spans
            .iter()
            .map(|s| s.text.as_str())
            .collect::<Vec<_>>()
            .join("")
    }
}

/// A semantically coherent group of lines (paragraph, heading, list item, table …).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Block {
    pub block_type: BlockType,
    pub reading_order: usize,
    /// Full text content. For tables this is a tab/newline plain-text fallback.
    pub text: String,
    pub bbox: Bbox,
    pub lines: Vec<Line>,
    /// Structured cell grid for Table blocks: rows × columns of cell text.
    /// None for all non-table block types.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub table: Option<Vec<Vec<String>>>,
}

impl Block {
    /// Recompute `text` from `lines` (call after mutating lines).
    pub fn recompute_text(&mut self) {
        self.text = self
            .lines
            .iter()
            .map(|l| l.text())
            .collect::<Vec<_>>()
            .join("\n");
    }
}

/// A single page of the document, with layout-analysed blocks.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Page {
    /// 1-indexed (matches human-readable page numbers).
    pub page_number: usize,
    pub width: f32,
    pub height: f32,
    /// Blocks sorted in reading order.
    pub blocks: Vec<Block>,
}

impl Page {
    pub fn text(&self) -> String {
        self.blocks
            .iter()
            .filter(|b| b.block_type != BlockType::PageBand)
            .map(|b| b.text.as_str())
            .collect::<Vec<_>>()
            .join("\n\n")
    }
}

/// The top-level result of parsing a PDF.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Document {
    pub page_count: usize,
    pub pages: Vec<Page>,
    // Metadata fields (populated when available in the PDF info dict).
    pub title: Option<String>,
    pub author: Option<String>,
    pub subject: Option<String>,
    pub creator: Option<String>,
}

impl Document {
    pub fn text(&self) -> String {
        self.pages
            .iter()
            .map(|p| p.text())
            .collect::<Vec<_>>()
            .join("\n\n---\n\n")
    }
}
