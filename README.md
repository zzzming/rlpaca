# rlpaca

**High-performance PDF parser written in Rust with Python bindings.**

Extracts text, structure, and layout from native-text PDFs and outputs clean Markdown or JSON — designed as a faster, leaner drop-in for tools like [docling](https://github.com/DS4SD/docling) and [unstructured](https://github.com/Unstructured-IO/unstructured).

---

## Why rlpaca?

| | rlpaca | docling | unstructured |
|---|---|---|---|
| **Core language** | Rust | Python | Python |
| **PDF backend** | Google PDFium (same as Chrome) | PyMuPDF / PDFium | pdfminer / pdfplumber / PyMuPDF |
| **Parallel page processing** | Yes — rayon (all cores) | No | No |
| **Python GIL** | Bypassed entirely | Held during parsing | Held during parsing |
| **Native text PDF** | ✅ | ✅ | ✅ |
| **Scanned PDF (OCR)** | Roadmap | ✅ | ✅ |
| **Zero Python runtime deps** | ✅ | ❌ | ❌ |
| **Output formats** | Text, Markdown, JSON | Markdown, JSON, HTML | Many |

Benchmark numbers will be published once the benchmark suite is complete. The design goal is **≥5× faster** than docling on native-text PDFs on multi-core hardware.

---

## Output

Given a PDF, rlpaca returns a structured document with reading-order blocks, bounding boxes, and detected headings.

**Markdown**
```markdown
# Introduction

This paper presents a novel approach to...

## Methods

We evaluated three configurations...
```

**JSON**
```json
{
  "page_count": 12,
  "pages": [
    {
      "page_number": 1,
      "width": 595.3,
      "height": 841.9,
      "blocks": [
        {
          "block_type": "heading_1",
          "reading_order": 0,
          "text": "Introduction",
          "bbox": { "x0": 72.0, "y0": 68.2, "x1": 210.4, "y1": 84.5 },
          "lines": [...]
        }
      ]
    }
  ]
}
```

---

## Installation

### Requirements

rlpaca links against Google's **PDFium** at runtime. Install one of:

```bash
# Recommended — bundles prebuilt PDFium for all platforms
pip install pypdfium2

# macOS (Homebrew)
brew install pdfium

# Or point to a custom build
export PDFIUM_DYNAMIC_LIB_PATH=/path/to/dir/containing/libpdfium
```

### Install from PyPI *(not yet published)*

```bash
pip install rlpaca
```

### Build from source

```bash
# Prerequisites: Rust ≥ 1.75, Python ≥ 3.9, maturin
pip install maturin pypdfium2
git clone https://github.com/your-org/rlpaca
cd rlpaca
maturin develop --release
```

---

## Usage

```python
import rlpaca

# Parse from file
doc = rlpaca.parse_pdf("paper.pdf")

# Parse from bytes (e.g. from an HTTP response)
doc = rlpaca.parse_pdf_bytes(response.content)

# Password-protected
doc = rlpaca.parse_pdf("secure.pdf", password="secret")

# Plain text (reading order, all pages)
print(doc.text)

# Markdown
print(doc.to_markdown())

# JSON string
print(doc.to_json())

# Structured access
for page in doc.pages:
    print(f"Page {page.page_number}  ({page.width:.0f}×{page.height:.0f} pt)")
    for block in page.blocks:
        print(f"  [{block.block_type}] {block.text[:80]}")
        print(f"  bbox: {block.bbox}")
```

### Document object reference

```
Document
  .page_count       int
  .pages            list[Page]
  .title            str | None
  .author           str | None
  .text             str  (full doc, reading order)
  .to_markdown()    str
  .to_json()        str

Page
  .page_number      int  (1-indexed)
  .width            float  (points)
  .height           float  (points)
  .blocks           list[Block]
  .text             str

Block
  .block_type       str  ("paragraph" | "heading_1"…"heading_6" | "list_item" | "caption")
  .reading_order    int  (0-indexed position on the page)
  .text             str
  .bbox             BoundingBox
  .lines            list[Line]

Line
  .text             str
  .bbox             BoundingBox
  .spans            list[Span]

Span
  .text             str
  .font_size        float  (points)
  .bbox             BoundingBox

BoundingBox
  .x0 .y0 .x1 .y1  float  (top-left origin, points)
  .width            float
  .height           float
```

---

## Architecture overview

```
PDF bytes
  └─ PDFium (Google's PDF engine — same as Chrome)
       └─ per-character: unicode, bounding box, font size
            └─ rayon parallel pages ──────────────────────────┐
                 ├─ char normalisation (ligatures, dedup)      │
                 ├─ x-projection histogram → column detection  │ Rust
                 ├─ chars → lines (y-proximity clustering)     │ layout
                 ├─ lines → blocks (gap + font-size breaks)    │ engine
                 ├─ heading classification (font-size ratio)   │
                 └─ reading-order sort (column-aware)          │
                                                               ┘
  └─ PyO3 boundary (zero-copy where possible)
       └─ Python: Document / Page / Block / Line / Span
```

The layout engine in `rlpaca-core` has no Python or PyO3 dependency and can be used as a pure Rust library.

---

## Building for development

```bash
# Install Rust (if needed)
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh

# Install Python build tools
pip install maturin pypdfium2 pytest pytest-benchmark

# Build and install the extension into your active venv
maturin develop

# Run tests (requires PDFs in tests/fixtures/)
pytest

# Build a release wheel
maturin build --release
```

### Project layout

```
rlpaca/
├── crates/
│   ├── rlpaca-core/    Pure Rust library — PDF parsing, layout analysis, output
│   └── rlpaca-py/      PyO3 extension — Python bindings only
├── python/rlpaca/      Python package wrapper (pdfium discovery + re-export)
├── tests/
│   ├── fixtures/       Test PDFs (committed)
│   └── python/         pytest test suite
└── benches/            Criterion benchmarks
```

---

## Contributing

Contributions are welcome. Before opening a PR:

1. **Format**: `cargo fmt --all`
2. **Lint**: `cargo clippy --all -- -D warnings`
3. **Tests**: `cargo test --all && pytest`
4. **Benchmarks**: if your change affects the hot path, run `cargo bench` and include the output in the PR description

### Good first issues

- Add more test PDFs covering edge cases (two-column, right-to-left, mixed fonts)
- Improve heading detection heuristics
- Add `page_range` parameter to `parse_pdf` to parse a subset of pages
- CLI: `rlpaca file.pdf --format md > output.md`

### Roadmap

- [ ] Scanned PDF support via Tesseract (OCR phase)
- [ ] Table detection and extraction
- [ ] Bundled PDFium in wheels (no `pypdfium2` dependency)
- [ ] CLI binary
- [ ] PyPI release

---

## License

MIT OR Apache-2.0
