/// Python-facing #[pyclass] types.
use pyo3::prelude::*;

// ---------------------------------------------------------------------------
// BoundingBox — no Py<T> fields, so Clone is fine
// ---------------------------------------------------------------------------

#[pyclass(name = "BoundingBox")]
#[derive(Clone)]
pub struct PyBoundingBox {
    #[pyo3(get)]
    pub x0: f32,
    #[pyo3(get)]
    pub y0: f32,
    #[pyo3(get)]
    pub x1: f32,
    #[pyo3(get)]
    pub y1: f32,
}

#[pymethods]
impl PyBoundingBox {
    #[getter]
    fn width(&self) -> f32 {
        self.x1 - self.x0
    }
    #[getter]
    fn height(&self) -> f32 {
        self.y1 - self.y0
    }
    fn __repr__(&self) -> String {
        format!(
            "BoundingBox(x0={:.2}, y0={:.2}, x1={:.2}, y1={:.2})",
            self.x0, self.y0, self.x1, self.y1
        )
    }
}

// ---------------------------------------------------------------------------
// Span
// ---------------------------------------------------------------------------

#[pyclass(name = "Span")]
pub struct PySpan {
    #[pyo3(get)]
    pub text: String,
    #[pyo3(get)]
    pub bbox: Py<PyBoundingBox>,
    #[pyo3(get)]
    pub font_size: f32,
    #[pyo3(get)]
    pub is_bold: bool,
}

#[pymethods]
impl PySpan {
    fn __repr__(&self) -> String {
        let preview: String = self.text.chars().take(40).collect();
        format!("Span({:?}, font_size={:.1})", preview, self.font_size)
    }
}

// ---------------------------------------------------------------------------
// Line
// ---------------------------------------------------------------------------

#[pyclass(name = "Line")]
pub struct PyLine {
    #[pyo3(get)]
    pub spans: Vec<Py<PySpan>>,
    #[pyo3(get)]
    pub bbox: Py<PyBoundingBox>,
}

#[pymethods]
impl PyLine {
    #[getter]
    fn text(&self, py: Python<'_>) -> String {
        self.spans
            .iter()
            .map(|s| s.borrow(py).text.clone())
            .collect::<Vec<_>>()
            .join("")
    }
    fn __repr__(&self, py: Python<'_>) -> String {
        let t = self.text(py);
        let preview: String = t.chars().take(60).collect();
        format!("Line({:?})", preview)
    }
}

// ---------------------------------------------------------------------------
// Block
// ---------------------------------------------------------------------------

#[pyclass(name = "Block")]
pub struct PyBlock {
    #[pyo3(get)]
    pub block_type: String,
    #[pyo3(get)]
    pub reading_order: usize,
    #[pyo3(get)]
    pub text: String,
    #[pyo3(get)]
    pub bbox: Py<PyBoundingBox>,
    #[pyo3(get)]
    pub lines: Vec<Py<PyLine>>,
    /// 2-D list of cell strings for Table blocks; None for all other types.
    #[pyo3(get)]
    pub table_cells: Option<Vec<Vec<String>>>,
}

#[pymethods]
impl PyBlock {
    fn __repr__(&self) -> String {
        let preview: String = self.text.chars().take(60).collect();
        format!("Block(type={:?}, text={:?})", self.block_type, preview)
    }
}

// ---------------------------------------------------------------------------
// Page
// ---------------------------------------------------------------------------

#[pyclass(name = "Page")]
pub struct PyPage {
    #[pyo3(get)]
    pub page_number: usize,
    #[pyo3(get)]
    pub width: f32,
    #[pyo3(get)]
    pub height: f32,
    #[pyo3(get)]
    pub blocks: Vec<Py<PyBlock>>,
}

#[pymethods]
impl PyPage {
    #[getter]
    fn text(&self, py: Python<'_>) -> String {
        self.blocks
            .iter()
            .map(|b| b.borrow(py).text.clone())
            .collect::<Vec<_>>()
            .join("\n\n")
    }
    fn __repr__(&self) -> String {
        format!(
            "Page(page_number={}, blocks={})",
            self.page_number,
            self.blocks.len()
        )
    }
}

// ---------------------------------------------------------------------------
// Document
// ---------------------------------------------------------------------------

#[pyclass(name = "Document")]
pub struct PyDocument {
    #[pyo3(get)]
    pub page_count: usize,
    #[pyo3(get)]
    pub pages: Vec<Py<PyPage>>,
    #[pyo3(get)]
    pub title: Option<String>,
    #[pyo3(get)]
    pub author: Option<String>,
    #[pyo3(get)]
    pub subject: Option<String>,
    #[pyo3(get)]
    pub creator: Option<String>,
    /// Lazily cached reconstruction of the core `Document` used by
    /// `to_markdown()` and `to_json()`.  Built once on first call;
    /// avoids re-traversing the Python object tree on every serialisation.
    pub core_cache: std::sync::Mutex<Option<rlpaca_core::types::Document>>,
}

#[pymethods]
impl PyDocument {
    #[getter]
    fn text(&self, py: Python<'_>) -> String {
        self.pages
            .iter()
            .map(|p| p.borrow(py).text(py))
            .collect::<Vec<_>>()
            .join("\n\n---\n\n")
    }

    fn to_markdown(&self, py: Python<'_>) -> String {
        let mut cache = self.core_cache.lock().unwrap();
        let doc = cache.get_or_insert_with(|| self.to_core_document(py));
        rlpaca_core::output::to_markdown(doc)
    }

    fn to_json(&self, py: Python<'_>) -> PyResult<String> {
        let mut cache = self.core_cache.lock().unwrap();
        let doc = cache.get_or_insert_with(|| self.to_core_document(py));
        match rlpaca_core::output::to_json(doc) {
            Ok(s) => Ok(s),
            Err(e) => Err(pyo3::exceptions::PyRuntimeError::new_err(e.to_string())),
        }
    }

    fn __repr__(&self) -> String {
        format!(
            "Document(page_count={}, title={:?})",
            self.page_count, self.title
        )
    }
}

impl PyDocument {
    /// Reconstruct the Rust `Document` from the Python object tree.
    /// Used by `to_markdown` and `to_json`.
    fn to_core_document(&self, py: Python<'_>) -> rlpaca_core::types::Document {
        use rlpaca_core::types::{Block, Document, Line, Page, Span};

        let pages = self
            .pages
            .iter()
            .map(|py_page| {
                let p = py_page.borrow(py);
                let blocks = p
                    .blocks
                    .iter()
                    .map(|py_block| {
                        let b = py_block.borrow(py);
                        let block_bbox = {
                            let bb = b.bbox.borrow(py);
                            mk_bbox(&bb)
                        };
                        let block_type = parse_block_type(&b.block_type);
                        let ro = b.reading_order;
                        let lines = b
                            .lines
                            .iter()
                            .map(|py_line| {
                                let l = py_line.borrow(py);
                                let line_bbox = {
                                    let bb = l.bbox.borrow(py);
                                    mk_bbox(&bb)
                                };
                                let spans = l
                                    .spans
                                    .iter()
                                    .map(|py_span| {
                                        let s = py_span.borrow(py);
                                        let span_bbox = {
                                            let bb = s.bbox.borrow(py);
                                            mk_bbox(&bb)
                                        };
                                        Span {
                                            text: s.text.clone(),
                                            bbox: span_bbox,
                                            font_size: s.font_size,
                                            is_bold: s.is_bold,
                                        }
                                    })
                                    .collect::<Vec<_>>();
                                Line {
                                    spans,
                                    bbox: line_bbox,
                                }
                            })
                            .collect::<Vec<_>>();
                        let text = b.text.clone();
                        Block {
                            text,
                            lines,
                            bbox: block_bbox,
                            block_type,
                            reading_order: ro,
                            table: b.table_cells.clone(),
                        }
                    })
                    .collect::<Vec<_>>();
                Page {
                    page_number: p.page_number,
                    width: p.width,
                    height: p.height,
                    blocks,
                }
            })
            .collect::<Vec<_>>();

        Document {
            page_count: self.page_count,
            pages,
            title: self.title.clone(),
            author: self.author.clone(),
            subject: self.subject.clone(),
            creator: self.creator.clone(),
        }
    }
}

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

fn mk_bbox(bb: &PyBoundingBox) -> rlpaca_core::types::Bbox {
    rlpaca_core::types::Bbox {
        x0: bb.x0,
        y0: bb.y0,
        x1: bb.x1,
        y1: bb.y1,
    }
}

pub fn parse_block_type(s: &str) -> rlpaca_core::types::BlockType {
    use rlpaca_core::types::BlockType;
    match s {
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
    }
}
