"""
Docling migration example — shows how to replace docling with rlpaca.

Before (docling):
    from docling.document_converter import DocumentConverter
    from docling.datamodel.base_models import ConversionStatus

After (rlpaca):
    from rlpaca import DocumentConverter, ConversionStatus

The API surface covered here:
  - converter.convert(path)
  - result.status / ConversionStatus.SUCCESS
  - result.document.export_to_markdown()
  - result.document.export_to_text()
  - result.document.export_to_dict()
  - result.document.iterate_items()  →  (item, level)
  - item.label, item.text, item.prov[0].page_no, item.prov[0].bbox
  - TableItem.data.grid[row][col].text
  - page_range kwarg
  - convert() with bytes / BytesIO
"""

import sys
import io
from pathlib import Path

# ── Drop-in replacement for docling ────────────────────────────────────────
from rlpaca import DocumentConverter, ConversionStatus
# ── (was: from docling.document_converter import DocumentConverter) ─────────


def basic_conversion(pdf_path: str) -> None:
    """Most common usage: convert a file and export to markdown."""
    converter = DocumentConverter()
    result = converter.convert(pdf_path)

    if result.status != ConversionStatus.SUCCESS:
        print("Conversion failed:", result.errors)
        sys.exit(1)

    doc = result.document
    print("=== Markdown ===")
    print(doc.export_to_markdown()[:800])
    print("...")


def iterate_items_example(pdf_path: str) -> None:
    """Iterate document items — typical pattern for RAG chunk extraction."""
    converter = DocumentConverter()
    result = converter.convert(pdf_path)
    assert result.status == ConversionStatus.SUCCESS

    doc = result.document
    print("\n=== Items ===")
    for item, level in doc.iterate_items():
        indent = "  " * (level - 1)
        label = str(item.label).replace("DocItemLabel.", "")
        page = item.prov[0].page_no if item.prov else "?"
        text_preview = (item.text or "")[:60].replace("\n", " ")

        if label == "TABLE":
            row_count = len(item.data.grid) if item.data else 0
            print(f"{indent}[{label}] p{page} ({row_count} rows)")
        else:
            print(f"{indent}[{label}] p{page}: {text_preview!r}")


def page_range_example(pdf_path: str) -> None:
    """Parse only a subset of pages."""
    converter = DocumentConverter()
    result = converter.convert(pdf_path, page_range=(1, 1))
    assert result.status == ConversionStatus.SUCCESS

    doc = result.document
    print(f"\n=== Page range (page 1 only) — {doc.page_count} page(s) parsed ===")
    print(doc.export_to_text()[:400])


def bytes_input_example(pdf_path: str) -> None:
    """Convert from bytes or a file-like object."""
    raw = Path(pdf_path).read_bytes()

    converter = DocumentConverter()

    # From raw bytes
    result = converter.convert(raw)
    assert result.status == ConversionStatus.SUCCESS
    print(f"\n=== From bytes — {len(result.document.export_to_text())} chars ===")

    # From BytesIO
    result2 = converter.convert(io.BytesIO(raw))
    assert result2.status == ConversionStatus.SUCCESS
    print(f"=== From BytesIO — {len(result2.document.export_to_text())} chars ===")


def table_example(pdf_path: str) -> None:
    """Access structured table cells."""
    converter = DocumentConverter()
    result = converter.convert(pdf_path)
    assert result.status == ConversionStatus.SUCCESS

    tables_found = 0
    for item, _level in result.document.iterate_items():
        label = str(item.label).replace("DocItemLabel.", "")
        if label != "TABLE":
            continue
        tables_found += 1
        grid = item.data.grid
        print(f"\n=== Table {tables_found} ({len(grid)} rows × {len(grid[0]) if grid else 0} cols) ===")
        for row in grid[:4]:                        # print first 4 rows
            print("  |", " | ".join(c.text for c in row), "|")
        if len(grid) > 4:
            print(f"  ... ({len(grid) - 4} more rows)")

    if tables_found == 0:
        print("\n=== No tables found in this PDF ===")


def export_to_dict_example(pdf_path: str) -> None:
    """Export document metadata as a dict."""
    converter = DocumentConverter()
    result = converter.convert(pdf_path)
    assert result.status == ConversionStatus.SUCCESS

    d = result.document.export_to_dict()
    print("\n=== Dict metadata ===")
    for k, v in d.items():
        if k != "pages":
            print(f"  {k}: {v!r}")
    print(f"  pages: [{len(d.get('pages', []))} page entries]")


if __name__ == "__main__":
    if len(sys.argv) < 2:
        print("Usage: python docling_migration.py <path/to/file.pdf>")
        sys.exit(1)

    path = sys.argv[1]
    basic_conversion(path)
    iterate_items_example(path)
    page_range_example(path)
    bytes_input_example(path)
    table_example(path)
    export_to_dict_example(path)
