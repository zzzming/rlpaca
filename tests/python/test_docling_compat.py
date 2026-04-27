"""Tests for the docling-compatible API (rlpaca.docling_compat)."""

import io
import os
import pathlib
import pytest

DRYLAB = pathlib.Path(os.path.expanduser("~/Downloads/drylab.pdf"))
skip_no_pdf = pytest.mark.skipif(not DRYLAB.exists(), reason="drylab.pdf not available")


# ---------------------------------------------------------------------------
# Imports / basic structure
# ---------------------------------------------------------------------------

def test_top_level_imports():
    from rlpaca import DocumentConverter, ConversionResult, ConversionStatus  # noqa: F401


def test_docling_compat_module_imports():
    from rlpaca.docling_compat import (  # noqa: F401
        DocumentConverter,
        ConversionResult,
        ConversionStatus,
        DocItemLabel,
        TextItem,
        TableItem,
        ProvenanceItem,
        BoundingBox,
    )


# ---------------------------------------------------------------------------
# Conversion — file path
# ---------------------------------------------------------------------------

@skip_no_pdf
def test_convert_returns_success():
    from rlpaca import DocumentConverter, ConversionStatus

    result = DocumentConverter().convert(str(DRYLAB))
    assert result.status == ConversionStatus.SUCCESS
    assert result.errors == []


@skip_no_pdf
def test_convert_path_object():
    from rlpaca import DocumentConverter, ConversionStatus

    result = DocumentConverter().convert(DRYLAB)
    assert result.status == ConversionStatus.SUCCESS


@skip_no_pdf
def test_convert_bytes():
    from rlpaca import DocumentConverter, ConversionStatus

    data = DRYLAB.read_bytes()
    result = DocumentConverter().convert(data)
    assert result.status == ConversionStatus.SUCCESS


@skip_no_pdf
def test_convert_bytesio():
    from rlpaca import DocumentConverter, ConversionStatus

    data = DRYLAB.read_bytes()
    result = DocumentConverter().convert(io.BytesIO(data))
    assert result.status == ConversionStatus.SUCCESS


# ---------------------------------------------------------------------------
# Page range
# ---------------------------------------------------------------------------

@skip_no_pdf
def test_page_range_limits_pages():
    from rlpaca import DocumentConverter

    result = DocumentConverter().convert(str(DRYLAB), page_range=(1, 1))
    assert result.document.page_count == 1


# ---------------------------------------------------------------------------
# Export methods
# ---------------------------------------------------------------------------

@skip_no_pdf
def test_export_to_markdown():
    from rlpaca import DocumentConverter

    result = DocumentConverter().convert(str(DRYLAB))
    md = result.document.export_to_markdown()
    assert isinstance(md, str)
    assert len(md) > 100
    assert "DrylabNews" in md


@skip_no_pdf
def test_export_to_text():
    from rlpaca import DocumentConverter

    result = DocumentConverter().convert(str(DRYLAB))
    text = result.document.export_to_text()
    assert isinstance(text, str)
    assert "DrylabNews" in text


@skip_no_pdf
def test_export_to_dict():
    from rlpaca import DocumentConverter

    result = DocumentConverter().convert(str(DRYLAB))
    d = result.document.export_to_dict()
    assert "page_count" in d
    assert "pages" in d
    assert d["page_count"] >= 1


# ---------------------------------------------------------------------------
# iterate_items
# ---------------------------------------------------------------------------

@skip_no_pdf
def test_iterate_items_yields_tuples():
    from rlpaca import DocumentConverter
    from rlpaca.docling_compat import DocItemLabel

    result = DocumentConverter().convert(str(DRYLAB))
    items = list(result.document.iterate_items())

    assert len(items) > 0
    for item, level in items:
        assert isinstance(level, int)
        assert level >= 1
        assert hasattr(item, "label")
        assert isinstance(item.label, DocItemLabel)


@skip_no_pdf
def test_iterate_items_has_title():
    from rlpaca import DocumentConverter
    from rlpaca.docling_compat import DocItemLabel

    result = DocumentConverter().convert(str(DRYLAB))
    labels = [item.label for item, _ in result.document.iterate_items()]
    assert DocItemLabel.TITLE in labels


@skip_no_pdf
def test_iterate_items_text_items_have_text():
    from rlpaca import DocumentConverter
    from rlpaca.docling_compat import DocItemLabel

    result = DocumentConverter().convert(str(DRYLAB))
    for item, _ in result.document.iterate_items():
        if item.label in (DocItemLabel.TEXT, DocItemLabel.TITLE, DocItemLabel.SECTION_HEADER):
            assert isinstance(item.text, str)
            assert len(item.text) > 0


# ---------------------------------------------------------------------------
# Provenance
# ---------------------------------------------------------------------------

@skip_no_pdf
def test_items_have_provenance():
    from rlpaca import DocumentConverter

    result = DocumentConverter().convert(str(DRYLAB))
    for item, _ in result.document.iterate_items():
        assert item.prov is not None
        assert len(item.prov) > 0
        p = item.prov[0]
        assert p.page_no >= 1
        assert p.bbox is not None


@skip_no_pdf
def test_provenance_bbox_fields():
    from rlpaca import DocumentConverter

    result = DocumentConverter().convert(str(DRYLAB))
    for item, _ in result.document.iterate_items():
        bbox = item.prov[0].bbox
        # docling uses l, t, r, b naming
        assert hasattr(bbox, "l")
        assert hasattr(bbox, "t")
        assert hasattr(bbox, "r")
        assert hasattr(bbox, "b")
        assert bbox.r > bbox.l
        assert bbox.b > bbox.t
        break  # just check the first one


# ---------------------------------------------------------------------------
# Table items
# ---------------------------------------------------------------------------

@skip_no_pdf
def test_table_items_have_grid():
    from rlpaca import DocumentConverter
    from rlpaca.docling_compat import DocItemLabel, TableItem

    result = DocumentConverter().convert(str(DRYLAB))
    for item, _ in result.document.iterate_items():
        if item.label == DocItemLabel.TABLE:
            assert isinstance(item, TableItem)
            assert item.data is not None
            grid = item.data.grid
            assert isinstance(grid, list)
            assert len(grid) > 0
            for row in grid:
                for cell in row:
                    assert hasattr(cell, "text")
            return  # found and validated at least one table
    # drylab.pdf has no tables — that's fine, just skip
    pytest.skip("no tables in drylab.pdf")
