// PyO3's #[pyfunction] macro generates implicit Into<PyErr> conversions that
// clippy incorrectly flags as useless_conversion. This is a known false positive.
#![allow(clippy::useless_conversion)]

mod py_convert;
mod py_types;

use py_types::*;
use pyo3::prelude::*;

#[pyfunction]
#[pyo3(signature = (path, password=None))]
fn parse_pdf(py: Python<'_>, path: &str, password: Option<&str>) -> PyResult<PyDocument> {
    rlpaca_core::parse_file(path, password)
        .map_err(|e| pyo3::exceptions::PyRuntimeError::new_err(e.to_string()))
        .and_then(|doc| py_convert::document_to_py(py, doc))
}

#[pyfunction]
#[pyo3(signature = (data, password=None))]
fn parse_pdf_bytes(py: Python<'_>, data: &[u8], password: Option<&str>) -> PyResult<PyDocument> {
    rlpaca_core::parse_bytes(data, password)
        .map_err(|e| pyo3::exceptions::PyRuntimeError::new_err(e.to_string()))
        .and_then(|doc| py_convert::document_to_py(py, doc))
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
