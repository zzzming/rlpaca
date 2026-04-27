/// Converts rlpaca-core Rust types → Python objects.
///
/// All conversion is done once at parse time; the resulting Python objects
/// are then owned by the interpreter and read-only.
use pyo3::prelude::*;
use rlpaca_core::types::{Block, Document, Line, Page, Span};

use crate::py_types::*;

pub fn document_to_py(py: Python<'_>, doc: Document) -> PyResult<PyDocument> {
    let pages = doc
        .pages
        .into_iter()
        .map(|p| page_to_py(py, p).and_then(|pp| Py::new(py, pp)))
        .collect::<PyResult<Vec<_>>>()?;

    Ok(PyDocument {
        page_count: doc.page_count,
        pages,
        title: doc.title,
        author: doc.author,
        subject: doc.subject,
        creator: doc.creator,
        core_cache: std::sync::Mutex::new(None),
    })
}

fn page_to_py(py: Python<'_>, page: Page) -> PyResult<PyPage> {
    let blocks = page
        .blocks
        .into_iter()
        .map(|b| block_to_py(py, b).and_then(|pb| Py::new(py, pb)))
        .collect::<PyResult<Vec<_>>>()?;

    Ok(PyPage {
        page_number: page.page_number,
        width: page.width,
        height: page.height,
        blocks,
    })
}

fn block_to_py(py: Python<'_>, block: Block) -> PyResult<PyBlock> {
    let block_type = block.block_type.as_str().to_string();
    let reading_order = block.reading_order;
    let text = block.text.clone();
    let block_bbox = Py::new(
        py,
        PyBoundingBox {
            x0: block.bbox.x0,
            y0: block.bbox.y0,
            x1: block.bbox.x1,
            y1: block.bbox.y1,
        },
    )?;

    let lines = block
        .lines
        .into_iter()
        .map(|l| line_to_py(py, l).and_then(|pl| Py::new(py, pl)))
        .collect::<PyResult<Vec<_>>>()?;

    Ok(PyBlock {
        text,
        lines,
        bbox: block_bbox,
        block_type,
        reading_order,
        table_cells: block.table,
    })
}

fn line_to_py(py: Python<'_>, line: Line) -> PyResult<PyLine> {
    let line_bbox = Py::new(
        py,
        PyBoundingBox {
            x0: line.bbox.x0,
            y0: line.bbox.y0,
            x1: line.bbox.x1,
            y1: line.bbox.y1,
        },
    )?;

    let spans = line
        .spans
        .into_iter()
        .map(|s| span_to_py(py, s).and_then(|ps| Py::new(py, ps)))
        .collect::<PyResult<Vec<_>>>()?;

    Ok(PyLine {
        spans,
        bbox: line_bbox,
    })
}

fn span_to_py(py: Python<'_>, span: Span) -> PyResult<PySpan> {
    let span_bbox = Py::new(
        py,
        PyBoundingBox {
            x0: span.bbox.x0,
            y0: span.bbox.y0,
            x1: span.bbox.x1,
            y1: span.bbox.y1,
        },
    )?;

    Ok(PySpan {
        text: span.text,
        bbox: span_bbox,
        font_size: span.font_size,
        is_bold: span.is_bold,
    })
}
