mod py_types;
mod py_convert;

use pyo3::prelude::*;
use py_types::*;

#[pyfunction]
#[pyo3(signature = (path, password=None))]
fn parse_pdf(py: Python<'_>, path: &str, password: Option<&str>) -> PyResult<PyDocument> {
    let doc = rlpaca_core::parse_file(path, password)
        .map_err(|e| pyo3::exceptions::PyRuntimeError::new_err(e.to_string()))?;
    py_convert::document_to_py(py, doc)
}

#[pyfunction]
#[pyo3(signature = (data, password=None))]
fn parse_pdf_bytes(py: Python<'_>, data: &[u8], password: Option<&str>) -> PyResult<PyDocument> {
    let doc = rlpaca_core::parse_bytes(data, password)
        .map_err(|e| pyo3::exceptions::PyRuntimeError::new_err(e.to_string()))?;
    py_convert::document_to_py(py, doc)
}

#[pymodule]
fn _rlpaca(m: &Bound<'_, PyModule>) -> PyResult<()> {
    // Register types
    m.add_class::<PyBoundingBox>()?;
    m.add_class::<PySpan>()?;
    m.add_class::<PyLine>()?;
    m.add_class::<PyBlock>()?;
    m.add_class::<PyPage>()?;
    m.add_class::<PyDocument>()?;

    // Register functions
    m.add_function(wrap_pyfunction!(parse_pdf, m)?)?;
    m.add_function(wrap_pyfunction!(parse_pdf_bytes, m)?)?;

    // Version
    m.add("__version__", env!("CARGO_PKG_VERSION"))?;
    Ok(())
}
