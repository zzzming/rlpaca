"""
rlpaca — high-performance PDF parser (Rust core, Python bindings).

Quick start::

    import rlpaca

    doc = rlpaca.parse_pdf("report.pdf")
    print(doc.text)           # full plain text in reading order

    for page in doc.pages:
        for block in page.blocks:
            print(block.block_type, block.text)

    print(doc.to_markdown())
    print(doc.to_json())

pdfium setup
------------
rlpaca uses Google's PDFium under the hood.  You need one of:

  * ``pip install pypdfium2``  (recommended — bundles prebuilt binaries)
  * Install pdfium system-wide (e.g. ``brew install pdfium`` on macOS)
  * Set ``PDFIUM_DYNAMIC_LIB_PATH=/path/to/dir`` before importing

"""

from __future__ import annotations

import os as _os

# ---------------------------------------------------------------------------
# Locate pdfium before importing the Rust extension
# ---------------------------------------------------------------------------

def _locate_pdfium() -> str | None:
    """Return the full path to the pdfium shared library file, or None."""
    import sys as _sys

    _lib_names = {
        "darwin": "libpdfium.dylib",
        "win32":  "pdfium.dll",
    }
    _lib_name = _lib_names.get(_sys.platform, "libpdfium.so")

    # 1. Honour an explicit override (may be a file path or a directory).
    if path := _os.environ.get("PDFIUM_DYNAMIC_LIB_PATH"):
        if _os.path.isdir(path):
            candidate = _os.path.join(path, _lib_name)
            return candidate if _os.path.exists(candidate) else path
        return path

    # 2. pypdfium2 bundles pdfium — look for the dylib next to pypdfium2_raw.
    try:
        import pypdfium2_raw as _raw  # type: ignore[import]
        candidate = _os.path.join(_os.path.dirname(_raw.__file__), _lib_name)
        if _os.path.exists(candidate):
            return candidate
    except ImportError:
        pass

    return None


if (_pdfium_path := _locate_pdfium()) is not None:
    _os.environ["PDFIUM_DYNAMIC_LIB_PATH"] = _pdfium_path

# ---------------------------------------------------------------------------
# Import the compiled Rust extension
# ---------------------------------------------------------------------------

from rlpaca._rlpaca import (  # noqa: E402
    BoundingBox,
    Document,
    Block,
    Line,
    Page,
    Span,
    parse_pdf,
    parse_pdf_bytes,
    __version__,
)

from rlpaca.docling_compat import (  # noqa: E402
    DocumentConverter,
    ConversionResult,
    ConversionStatus,
)

__all__ = [
    "BoundingBox",
    "Document",
    "Block",
    "Line",
    "Page",
    "Span",
    "parse_pdf",
    "parse_pdf_bytes",
    "__version__",
    # docling-compatible API
    "DocumentConverter",
    "ConversionResult",
    "ConversionStatus",
]
