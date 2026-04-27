"""
Docling-compatible API for rlpaca.

Drop-in replacement for the most common docling usage patterns::

    # Before (docling):
    from docling.document_converter import DocumentConverter

    # After (rlpaca — same interface):
    from rlpaca.docling_compat import DocumentConverter

The following docling patterns are supported:

    converter = DocumentConverter()
    result = converter.convert("report.pdf")

    # Status check
    if result.status == ConversionStatus.SUCCESS:
        ...

    # Text / Markdown / dict export
    text = result.document.export_to_text()
    md   = result.document.export_to_markdown()
    d    = result.document.export_to_dict()

    # Iterate blocks as docling-style items
    for item, level in result.document.iterate_items():
        print(item.label, item.text)

    # Table cells
    for item, _ in result.document.iterate_items():
        if item.label == "table":
            for row in item.data.grid:
                print([cell.text for cell in row])

Not supported (rlpaca is a text-layer PDF parser, not a layout ML model):
  - Image extraction / PictureItem
  - Multi-format input (DOCX, PPTX, HTML …)
  - Confidence scores
  - save() / load() of ConversionAssets
"""

from __future__ import annotations

import json
import os
from enum import Enum
from io import BytesIO
from pathlib import Path
from typing import Iterable, Iterator, Union

# ---------------------------------------------------------------------------
# Public status / label enumerations
# ---------------------------------------------------------------------------

class ConversionStatus(str, Enum):
    SUCCESS         = "success"
    PARTIAL_SUCCESS = "partial_success"
    FAILURE         = "failure"
    SKIPPED         = "skipped"


class DocItemLabel(str, Enum):
    """Subset of docling's DocItemLabel used by rlpaca blocks."""
    TITLE          = "title"
    SECTION_HEADER = "section_header"
    TEXT           = "text"
    LIST_ITEM      = "list_item"
    TABLE          = "table"
    CAPTION        = "caption"
    PAGE_HEADER    = "page_header"
    PAGE_FOOTER    = "page_footer"
    PICTURE        = "picture"


# rlpaca block_type string → DocItemLabel
_BLOCK_TYPE_TO_LABEL: dict[str, DocItemLabel] = {
    "heading_1": DocItemLabel.TITLE,
    "heading_2": DocItemLabel.SECTION_HEADER,
    "heading_3": DocItemLabel.SECTION_HEADER,
    "heading_4": DocItemLabel.SECTION_HEADER,
    "heading_5": DocItemLabel.SECTION_HEADER,
    "heading_6": DocItemLabel.SECTION_HEADER,
    "paragraph": DocItemLabel.TEXT,
    "list_item": DocItemLabel.LIST_ITEM,
    "caption":   DocItemLabel.CAPTION,
    "table":     DocItemLabel.TABLE,
    "page_band": DocItemLabel.PAGE_HEADER,
}

# heading_N → nesting level for iterate_items()
_BLOCK_TYPE_TO_LEVEL: dict[str, int] = {
    "heading_1": 1,
    "heading_2": 2,
    "heading_3": 3,
    "heading_4": 4,
    "heading_5": 5,
    "heading_6": 6,
    "paragraph": 1,
    "list_item": 2,
    "caption":   2,
    "table":     1,
    "page_band": 0,
}


# ---------------------------------------------------------------------------
# Provenance & bounding-box helpers
# ---------------------------------------------------------------------------

class BoundingBox:
    """Docling-compatible bounding box (l, t, r, b / top-left origin)."""

    __slots__ = ("l", "t", "r", "b")

    def __init__(self, l: float, t: float, r: float, b: float) -> None:
        self.l = l
        self.t = t
        self.r = r
        self.b = b

    @property
    def width(self) -> float:
        return self.r - self.l

    @property
    def height(self) -> float:
        return self.b - self.t

    def as_tuple(self) -> tuple[float, float, float, float]:
        return (self.l, self.t, self.r, self.b)

    def __repr__(self) -> str:
        return f"BoundingBox(l={self.l:.2f}, t={self.t:.2f}, r={self.r:.2f}, b={self.b:.2f})"


class ProvenanceItem:
    """Docling-compatible provenance: page number and bounding box."""

    __slots__ = ("page_no", "bbox")

    def __init__(self, page_no: int, bbox: BoundingBox) -> None:
        self.page_no = page_no
        self.bbox    = bbox

    def __repr__(self) -> str:
        return f"ProvenanceItem(page_no={self.page_no}, bbox={self.bbox!r})"


def _rlpaca_bbox_to_docling(bb) -> BoundingBox:
    """Convert an rlpaca BoundingBox (x0/y0/x1/y1) to docling-style (l/t/r/b)."""
    return BoundingBox(l=bb.x0, t=bb.y0, r=bb.x1, b=bb.y1)


# ---------------------------------------------------------------------------
# Table data structures
# ---------------------------------------------------------------------------

class TableCell:
    """A single cell in a table (docling-compatible)."""

    __slots__ = ("text", "row_span", "col_span", "column_header", "row_header", "bbox")

    def __init__(
        self,
        text: str,
        row_span: int = 1,
        col_span: int = 1,
        column_header: bool = False,
        row_header: bool = False,
        bbox: BoundingBox | None = None,
    ) -> None:
        self.text          = text
        self.row_span      = row_span
        self.col_span      = col_span
        self.column_header = column_header
        self.row_header    = row_header
        self.bbox          = bbox

    def __repr__(self) -> str:
        return f"TableCell({self.text!r})"


class TableData:
    """Wraps a 2-D grid of TableCell objects (docling-compatible)."""

    def __init__(self, grid: list[list[TableCell]]) -> None:
        self._grid = grid

    @property
    def grid(self) -> list[list[TableCell]]:
        return self._grid

    @property
    def num_rows(self) -> int:
        return len(self._grid)

    @property
    def num_cols(self) -> int:
        return max((len(row) for row in self._grid), default=0)

    @property
    def table_cells(self) -> list[TableCell]:
        return [cell for row in self._grid for cell in row]


# ---------------------------------------------------------------------------
# Document item types (mimicking docling's NodeItem hierarchy)
# ---------------------------------------------------------------------------

class DocItem:
    """Base class for all document items."""

    def __init__(
        self,
        label: DocItemLabel,
        text: str,
        prov: list[ProvenanceItem],
    ) -> None:
        self.label = label
        self.text  = text
        self.prov  = prov

    def __repr__(self) -> str:
        preview = self.text[:60].replace("\n", " ")
        return f"{type(self).__name__}(label={self.label!r}, text={preview!r})"


class TextItem(DocItem):
    """Plain text, heading, list item, or caption block."""
    pass


class TableItem(DocItem):
    """Table block — also exposes `.data.grid` for cell-level access."""

    def __init__(
        self,
        text: str,
        prov: list[ProvenanceItem],
        data: TableData,
    ) -> None:
        super().__init__(DocItemLabel.TABLE, text, prov)
        self.data = data


# ---------------------------------------------------------------------------
# Page metadata
# ---------------------------------------------------------------------------

class PageItem:
    """Lightweight docling-compatible page descriptor."""

    __slots__ = ("page_no", "width", "height")

    def __init__(self, page_no: int, width: float, height: float) -> None:
        self.page_no = page_no
        self.width   = width
        self.height  = height

    def __repr__(self) -> str:
        return f"PageItem(page_no={self.page_no}, width={self.width}, height={self.height})"


# ---------------------------------------------------------------------------
# RlpacaDoclingDocument — wraps rlpaca.Document, exposes docling's interface
# ---------------------------------------------------------------------------

class RlpacaDoclingDocument:
    """
    Wraps an rlpaca ``Document`` and exposes a docling-compatible interface.

    This is the object returned as ``ConversionResult.document``.
    """

    def __init__(self, doc) -> None:  # doc: rlpaca.Document
        self._doc = doc

    @property
    def page_count(self) -> int:
        return self._doc.page_count

    @property
    def pages(self):
        return self._doc.pages

    # ------------------------------------------------------------------
    # Standard export methods (docling API)
    # ------------------------------------------------------------------

    def export_to_text(self, *, delim: str = "\n\n", **_kwargs) -> str:
        """Return all text in reading order, pages separated by ``delim``."""
        return self._doc.text

    def export_to_markdown(self, *, delim: str = "\n\n", **_kwargs) -> str:
        """Return GitHub-Flavoured Markdown (GFM) representation."""
        return self._doc.to_markdown()

    def export_to_dict(self, **_kwargs) -> dict:
        """Return a JSON-serialisable dict representation."""
        return json.loads(self._doc.to_json())

    # Alias used by some docling versions
    def export_to_json(self, **kwargs) -> str:
        return self._doc.to_json()

    # ------------------------------------------------------------------
    # Item iteration (docling API)
    # ------------------------------------------------------------------

    def iterate_items(
        self,
        root=None,
        with_groups: bool = False,
        page_no: int | None = None,
        **_kwargs,
    ) -> Iterator[tuple[DocItem, int]]:
        """
        Iterate document content as ``(item, level)`` pairs.

        ``item`` is a :class:`TextItem` or :class:`TableItem`.
        ``level`` is 1 for body text / tables, 2–6 for headings.

        Args:
            page_no: If given, only yield items from that page (1-indexed).
        """
        for page in self._doc.pages:
            if page_no is not None and page.page_number != page_no:
                continue
            for block in page.blocks:
                label = _BLOCK_TYPE_TO_LABEL.get(block.block_type, DocItemLabel.TEXT)
                level = _BLOCK_TYPE_TO_LEVEL.get(block.block_type, 1)
                prov  = [ProvenanceItem(
                    page_no=page.page_number,
                    bbox=_rlpaca_bbox_to_docling(block.bbox),
                )]

                if block.block_type == "table" and block.table_cells is not None:
                    # Build TableData from the 2-D cell list.
                    # Row 0 is treated as a column header row (common convention).
                    grid: list[list[TableCell]] = []
                    for row_idx, row in enumerate(block.table_cells):
                        grid.append([
                            TableCell(
                                text=cell,
                                column_header=(row_idx == 0),
                            )
                            for cell in row
                        ])
                    yield TableItem(text=block.text, prov=prov, data=TableData(grid)), level
                else:
                    yield TextItem(label=label, text=block.text, prov=prov), level

    # ------------------------------------------------------------------
    # Convenience properties
    # ------------------------------------------------------------------

    @property
    def name(self) -> str:
        return self._doc.title or ""

    @property
    def pages(self) -> dict[int, PageItem]:
        """dict mapping 1-based page number → PageItem."""
        return {
            p.page_number: PageItem(p.page_number, p.width, p.height)
            for p in self._doc.pages
        }

    def __repr__(self) -> str:
        return (
            f"RlpacaDoclingDocument(name={self.name!r}, "
            f"pages={self._doc.page_count})"
        )


# ---------------------------------------------------------------------------
# ConversionResult
# ---------------------------------------------------------------------------

class ErrorItem:
    """A parse error (docling-compatible)."""

    __slots__ = ("component_type", "module_name", "error_message")

    def __init__(self, error_message: str) -> None:
        self.component_type = "rlpaca"
        self.module_name    = "rlpaca"
        self.error_message  = error_message

    def __repr__(self) -> str:
        return f"ErrorItem({self.error_message!r})"


class ConversionResult:
    """
    Holds the result of a :class:`DocumentConverter` parse operation.

    Attributes:
        document: The parsed :class:`RlpacaDoclingDocument`, or ``None`` on failure.
        status:   :class:`ConversionStatus` enum value.
        errors:   List of :class:`ErrorItem` (empty on success).
        input:    The original source path or bytes.
    """

    def __init__(
        self,
        document: RlpacaDoclingDocument | None,
        status: ConversionStatus,
        errors: list[ErrorItem] | None = None,
        input=None,
    ) -> None:
        self.document = document
        self.status   = status
        self.errors   = errors or []
        self.input    = input

    def __repr__(self) -> str:
        return f"ConversionResult(status={self.status!r}, document={self.document!r})"


# ---------------------------------------------------------------------------
# DocumentConverter
# ---------------------------------------------------------------------------

class DocumentConverter:
    """
    Docling-compatible document converter backed by rlpaca.

    Usage::

        from rlpaca.docling_compat import DocumentConverter

        converter = DocumentConverter()
        result = converter.convert("report.pdf")
        print(result.document.export_to_markdown())

    Args:
        allowed_formats: Ignored (rlpaca only supports PDF).
        format_options:  Ignored.
    """

    def __init__(self, allowed_formats=None, format_options=None) -> None:
        pass  # no configuration needed

    # ------------------------------------------------------------------
    # Single-document conversion
    # ------------------------------------------------------------------

    def convert(
        self,
        source: Union[str, Path, bytes, BytesIO],
        *,
        headers: dict | None = None,
        raises_on_error: bool = True,
        max_num_pages: int | None = None,
        max_file_size: int | None = None,
        page_range: tuple[int, int] | None = None,
        password: str | None = None,
    ) -> ConversionResult:
        """
        Parse a PDF and return a :class:`ConversionResult`.

        Args:
            source:         Path (str or :class:`pathlib.Path`), raw ``bytes``,
                            or a :class:`io.BytesIO` object.
            raises_on_error: If ``True`` (default), re-raise parse errors.
                             If ``False``, return a FAILURE result instead.
            max_num_pages:   Cap the number of pages processed (1-indexed cap).
            page_range:      ``(first, last)`` 1-indexed inclusive page range.
            password:        PDF decryption password.
        """
        import rlpaca as _rlpaca

        try:
            # --- Resolve source to bytes or path ---------------------------
            if isinstance(source, (str, Path)):
                raw_doc = _rlpaca.parse_pdf(str(source), password=password)
            elif isinstance(source, (bytes, bytearray)):
                raw_doc = _rlpaca.parse_pdf_bytes(bytes(source), password=password)
            elif isinstance(source, BytesIO):
                raw_doc = _rlpaca.parse_pdf_bytes(source.read(), password=password)
            else:
                raise TypeError(f"Unsupported source type: {type(source)}")

            # --- Optional page range filtering -----------------------------
            first, last = _resolve_page_range(page_range, max_num_pages, raw_doc.page_count)
            if first is not None or last is not None:
                raw_doc = _filter_pages(raw_doc, first, last)

            doc = RlpacaDoclingDocument(raw_doc)
            return ConversionResult(
                document=doc,
                status=ConversionStatus.SUCCESS,
                input=source,
            )

        except Exception as exc:
            if raises_on_error:
                raise
            return ConversionResult(
                document=None,
                status=ConversionStatus.FAILURE,
                errors=[ErrorItem(str(exc))],
                input=source,
            )

    # ------------------------------------------------------------------
    # Batch conversion
    # ------------------------------------------------------------------

    def convert_all(
        self,
        sources: Iterable[Union[str, Path, bytes, BytesIO]],
        *,
        raises_on_error: bool = False,
        **kwargs,
    ) -> Iterator[ConversionResult]:
        """
        Convert multiple sources, yielding a :class:`ConversionResult` for each.

        Errors are caught by default (``raises_on_error=False``) so that one
        bad file does not abort the whole batch.
        """
        for source in sources:
            yield self.convert(source, raises_on_error=raises_on_error, **kwargs)


# ---------------------------------------------------------------------------
# Internal helpers
# ---------------------------------------------------------------------------

def _resolve_page_range(
    page_range: tuple[int, int] | None,
    max_num_pages: int | None,
    total: int,
) -> tuple[int | None, int | None]:
    """Return (first_1indexed, last_1indexed) or (None, None) if unrestricted."""
    first = page_range[0] if page_range else None
    last  = page_range[1] if page_range else None

    if max_num_pages is not None:
        cap = (first or 1) + max_num_pages - 1
        last = min(cap, last or total)

    if first is None and last is None:
        return None, None
    return first, last


def _filter_pages(doc, first: int | None, last: int | None):
    """
    Return a lightweight wrapper around *doc* that exposes only the requested
    page range.  We rebuild a minimal rlpaca Document-alike in pure Python.
    """

    class _SlicedDocument:
        def __init__(self, original, pages):
            self._orig  = original
            self.pages  = pages
            self.page_count = len(pages)
            self.title   = original.title
            self.author  = original.author
            self.subject = original.subject
            self.creator = original.creator

        @property
        def text(self):
            return "\n\n---\n\n".join(p.text for p in self.pages)

        def to_markdown(self):
            return self._orig.to_markdown()  # full doc; range filtering is best-effort

        def to_json(self):
            return self._orig.to_json()

    lo = (first or 1) - 1           # convert to 0-based index
    hi = last if last is not None else doc.page_count
    pages = [p for p in doc.pages if lo <= p.page_number - 1 < hi]
    return _SlicedDocument(doc, pages)
