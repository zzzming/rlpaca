"""Basic smoke tests — run after `maturin develop`."""

import os
import pathlib
import pytest

FIXTURES = pathlib.Path(__file__).parent.parent / "fixtures"


def test_import():
    import rlpaca  # noqa: F401


@pytest.mark.skipif(not (FIXTURES / "single_column.pdf").exists(), reason="no fixture")
def test_single_column():
    import rlpaca

    doc = rlpaca.parse_pdf(str(FIXTURES / "single_column.pdf"))
    assert doc.page_count >= 1
    assert len(doc.pages) == doc.page_count

    page = doc.pages[0]
    assert page.width > 0
    assert page.height > 0
    assert len(page.blocks) > 0

    text = doc.text
    assert len(text) > 10


@pytest.mark.skipif(not (FIXTURES / "single_column.pdf").exists(), reason="no fixture")
def test_markdown_output():
    import rlpaca

    doc = rlpaca.parse_pdf(str(FIXTURES / "single_column.pdf"))
    md = doc.to_markdown()
    assert isinstance(md, str)
    assert len(md) > 0


@pytest.mark.skipif(not (FIXTURES / "single_column.pdf").exists(), reason="no fixture")
def test_json_output():
    import json
    import rlpaca

    doc = rlpaca.parse_pdf(str(FIXTURES / "single_column.pdf"))
    j = json.loads(doc.to_json())
    assert "pages" in j
    assert j["page_count"] >= 1
