# rlpaca — Design Notes (Internal)

Personal reference document. Not committed to the public repo.

---

## Table of Contents

1. [Why these technology choices](#1-why-these-technology-choices)
2. [Architecture walkthrough](#2-architecture-walkthrough)
3. [Key design decisions and trade-offs](#3-key-design-decisions-and-trade-offs)
4. [Known limitations and rough edges](#4-known-limitations-and-rough-edges)
5. [Todo list](#5-todo-list)
6. [Future phases](#6-future-phases)

---

## 1. Why these technology choices

### Rust

The fundamental bottleneck in docling/unstructured for native-text PDFs is not the PDF engine itself (PyMuPDF/pdfium are already C-based and fast) — it's everything that happens in Python after extraction:

- Python's GIL serialises all layout analysis even on multi-core machines
- Python loops over millions of characters are ~100× slower than equivalent Rust
- Per-object heap allocation in Python inflates memory usage 10–20×

Rust eliminates all three: no GIL, tight loops are LLVM-compiled, and `Vec<RawChar>` is contiguous stack-allocated memory.

### pdfium-render (Google PDFium)

Evaluated four options:

| Library | Verdict |
|---|---|
| `pdfium-render` | **Chosen.** Same engine as Chrome/Edge. Handles all font encodings (CID, ToUnicode, Type1, TrueType). Exposes per-character: unicode, bounding box, font size, font flags. |
| `mupdf` Rust crate | Would be excellent quality, but AGPL-3.0 — contaminates the whole binary for commercial use. Ruled out. |
| `lopdf` (pure Rust) | No external deps, but per-character bounding boxes are not available and font encoding is incomplete for complex PDFs (CJK, ligatures, custom encoding vectors). |
| `pdf-extract` (pure Rust, on lopdf) | Same problems as lopdf. Text output quality is acceptable for simple PDFs but breaks on real-world documents. |

**pdfium constraint**: requires the pdfium shared library at runtime. Solved by recommending `pypdfium2` (which bundles prebuilt binaries for all platforms) or setting `PDFIUM_DYNAMIC_LIB_PATH`. Long-term, we can bundle pdfium in our own wheels.

### Workspace with two crates

`rlpaca-core` (no PyO3) + `rlpaca-py` (PyO3 only) is more work upfront but pays off:

- Core can be tested and benchmarked without Python
- Core can be used by other Rust programs
- PyO3 proc macros don't slow down incremental recompilation of core code
- Clean separation: if we ever want to add a WASM target, we just add a third crate

### Coordinate system choice

Everything in rlpaca uses **top-left origin, points (1/72 inch)**. PDF native coordinates are bottom-left origin. We convert at extraction time (in `backend/pdfium.rs`) so every other layer in the stack works in the same space. Consistency > performance here (one conversion vs. potential for bugs at every layer).

---

## 2. Architecture walkthrough

### Extraction phase (sequential, pdfium-bound)

`PdfiumBackend::extract_document()` walks the document's pages in a sequential loop. pdfium has a single global lock (even with the `sync` feature), so parallel pdfium access serialises anyway. There's no point in spawning rayon threads here.

For each page, `extract_raw_page()` calls `page.text().chars().iter()` to get a flat `Vec<RawChar>` with positions and font sizes. This is the only pdfium-touching code.

### Layout phase (parallel, CPU-bound)

Once all pages are `Vec<RawPage>` (plain Rust structs with no pdfium handles), they're handed to `rayon::par_iter()`. Each page is processed independently:

```
chars::clean         — filter noise, normalise unicode, deduplicate bold chars
columns::detect      — x-projection histogram → ColumnBand vec
blocks::build        — calls lines::group_into_lines per column
heading::classify    — font-size mode → body size → heading level ratios
reading_order_sort   — column-aware block ordering
```

This is where the multi-core win comes from. On a 200-page document, all 200 pages' layout analysis runs simultaneously.

### Python boundary

`py_convert::document_to_py()` walks the `Document` tree once, allocating Python heap objects (`Py::new(py, ...)`) for every Block, Line, Span, and BoundingBox. This is unavoidable — Python needs reference-counted objects. It happens after all parsing is done so it doesn't block the rayon pool.

The `to_markdown()` and `to_json()` methods in `PyDocument` do the reverse: they reconstruct the Rust `Document` from the Python objects to reuse the output formatters. This is slightly redundant — a future improvement is to cache the Rust document alongside the Python object tree (e.g., inside `PyDocument` as a `Mutex<Document>`).

---

## 3. Key design decisions and trade-offs

### Line grouping: y-centre proximity with running mean

**Decision**: Characters are assigned to lines using a running mean of centre-y values with a tolerance of `dominant_font_size × 0.6`.

**Alternative considered**: Fixed pixel buckets. Rejected because font size varies across the page (headings vs body) and a fixed bucket size either misses large-font chars or merges adjacent small-font lines.

**Trade-off**: Running mean can drift if a page has a very long diagonal run of chars (rare in Western text). For Phase 1 (native text), this is acceptable.

### Column detection: x-projection histogram

**Decision**: Build a 1-pt-resolution histogram of character x-coverage, smooth it, and find valleys wider than 18pt.

**Why 18pt**: Typical two-column gutter in academic papers is 20–30pt. 18pt gives a small margin for column rules and tight layouts. Could be exposed as a parameter later.

**Known failure modes**:
- Narrow-margin single-column with a pull-quote in the margin (misdetected as two columns)
- Three-column newspaper layout (probably works but untested)
- Tables with wide cell gaps (might split a table into false columns)

**Alternative**: ML-based layout detection (e.g., LayoutParser + Detectron2). Much more accurate but: requires a model download (~100 MB), 10–50ms per page on CPU, and adds a huge dependency. Not appropriate for a "fast and lean" tool.

### Heading detection: font-size ratio

**Decision**: Compare block's dominant font size to the page's body font size (statistical mode weighted by character count). Ratios: ≥1.8× → H1, ≥1.4× → H2, ≥1.15× → H3.

**Guards added** (after testing on the Transformer paper "Attention Is All You Need"):

1. **Line-count guard** (`heading.rs`): blocks with >2 lines are forced to Paragraph. Real headings are short; license notices and figure captions that happen to use a larger font can span many lines.

2. **Body font size floor** (`heading.rs`): `effective_body_fs = body_fs.max(8.0)`. Pages dominated by tiny axis labels (6–8pt) would otherwise report a body size of 6pt, making any 10pt text look like H1. Floor prevents absurd ratios.

3. **H1 page cap** (`layout/mod.rs`): after classification, only the topmost H1 block on the page is kept; extras are demoted to Paragraph. This catches diagram-heavy pages (architecture figures, attention heatmaps) where multiple large-font labels all hit the 1.8× ratio but none is a real section heading.

4. **Bold-at-body-size → H3** (`heading.rs`): if a block passes the line-count guard but doesn't reach 1.15× ratio, and the majority of its non-whitespace characters are bold, it is classified H3. Covers subsection headings in LaTeX documents (e.g. `\subsection` at 10pt bold in a 10pt document).

**Known failure modes**:
- PDFs with unusual font size distributions (e.g. all text is 8pt captions and 10pt body — the 1.15× threshold gives false positives).
- Main document title might be missed as H1 if it is only ~1.7× body size (e.g. a 17pt title with 10pt body). Would get H2 instead. Considered raising H1_RATIO but this would also let more figure labels through. Page-cap approach is more robust.

**Alternatives considered for H1 cap**:
- Raise H1_RATIO from 1.8× to 2.0× or higher: too aggressive — many academic document titles are only 1.7–1.9× body size. Page cap is more targeted.
- ML-based layout classification: out of scope for Phase 1 (fast heuristic pipeline).

### Bold detection: multi-signal approach

**Decision**: A character is bold if any of the following hold:
1. `font_is_bold_reenforced()` — PDFium's ForceBold flag
2. Font name contains `"bold"` or `"heavy"` (case-insensitive)
3. Font name starts with `"cmbx"` — LaTeX Computer Modern Bold Extended family

**Why CMBX explicitly**: LaTeX's `\textbf{}` command in OT1 encoding uses fonts named `CMBX10`, `CMBX12`, `CMBXTI10` etc. These do not set ForceBold and their name doesn't contain "bold". Without this check, all bold text in typical LaTeX-generated academic PDFs (including subsection headings) is misidentified as non-bold, breaking the bold-at-body-size → H3 heading heuristic.

**Alternative considered**: Use font weight from the font descriptor (FD) dictionary. pdfium-render doesn't expose this directly; would require going through the raw font object. Not worth the complexity for Phase 1.

**Other LaTeX bold fonts**: `CMB10` (rare; not a common LaTeX output), `NimbusSanL-Bold`, `Times-Bold` — these all match the `"bold"` substring check already.

### Why `scaled_font_size` not `unscaled_font_size`

`unscaled_font_size` is the size stored in the font resource dictionary. `scaled_font_size` applies the text matrix scale and is the actual rendered visual size. We want the rendered size for heading detection. Some PDFs store all fonts at 1pt and scale them via the text matrix, so `unscaled_font_size` would be useless for those.

### PyO3 `Py<T>` fields instead of raw values

Nested Python objects (Block containing Lines containing Spans) must be `Py<T>` because Python's object model requires every item in a Python list to be a reference-counted heap object. You can't store a raw `PyBlock` inside a `Vec` owned by a `PyPage` — Python wouldn't be able to hold a reference to it independently.

The consequence: you can't `#[derive(Clone)]` on types that hold `Py<T>` because `Py<T>` requires the GIL to increment the reference count. This is why `PySpan/PyLine/PyBlock/PyPage` don't derive Clone — they're immutable value objects in Python anyway.

---

## 4. Known limitations and rough edges

| Area | Issue | Severity | Fix |
|---|---|---|---|
| **Heading detection** | Bold-at-body-size headings missed for non-LaTeX fonts | Low | ✅ Fixed for CMBX (LaTeX); other custom bold fonts may still be missed |
| **Heading detection** | Diagram labels misclassified as H1 on figure-heavy pages | Low | ✅ Fixed via H1 page cap (topmost H1 kept, extras demoted to Paragraph) |
| **Reading order** | Full-width blocks always assigned column 0, so a centred title on a 2-column page correctly precedes column content — but a bottom-of-page footnote spanning full width also gets column 0 and might sort too early | Low | Detect page-band (header/footer) by y-position and treat separately |
| **Hyphenation** | Soft hyphens at line breaks are kept in text output | Low | Detect `word-\nnextword` pattern and rejoin |
| **Ligatures** | NFKC normalisation handles most (ﬁ → fi) but not all PDF-specific ligature encodings | Low | Add a mapping table for common PDF ligature codepoints |
| **Rotated text** | Chars with rotation ≠ 0° are included in layout but not re-oriented | Medium | Filter by `angle_degrees()` and handle 90°/180°/270° page rotation |
| **to_json / to_markdown performance** | These methods reconstruct the full Rust `Document` from Python objects on every call | Low | Cache `Document` inside `PyDocument` behind a `Mutex` |
| **pdfium init cost** | `PdfiumBackend::new()` is called on every `parse_pdf()` call, re-loading the shared lib each time | Low | Make it a process-level singleton via `once_cell::Lazy` |
| **Empty page handling** | Pages with no extractable text return an empty `blocks` vec with no error or warning | Low | Add a `page.is_empty()` helper and/or a warning log |

---

## 5. Todo list

See [TODO.md](TODO.md) for the full prioritised todo list.

---

## 6. Future phases

### Phase 3 — Table extraction

**Decision: hybrid heuristic (Option 4) — PDF line objects + text alignment fallback.**

Four options were evaluated:

| Option | Accuracy | Speed impact | Dependencies | Notes |
|---|---|---|---|---|
| ML (TableTransformer / Detectron2) | ~92% | −50–200 ms/page | Heavy (see below) | Best accuracy but contradicts rlpaca's speed goal |
| PDF line/rect objects only | ~88% (bordered only) | Negligible | None | Blind to borderless tables |
| Text alignment heuristic only | ~65% | Negligible | None | Simple but too many false positives |
| **Hybrid (chosen)** | **~80% overall** | **Negligible** | **None** | Line objects for bordered; text alignment fallback |

**Why not ML?**

LayoutParser, TableTransformer, and Detectron2 are **Python libraries** — they cannot be called
from Rust code directly. To use them from Rust you would need one of:

1. **PyO3 bridge** — call Python from Rust. Awkward, defeats the performance goal, requires a
   Python runtime to be present at all times.
2. **ONNX export + `ort` crate** — export the model to ONNX format and run it inside Rust via
   the `onnxruntime` crate. No Python at runtime, but adds ~100–300 MB model weight files,
   the `ort` native library (~30 MB), and ~50–200 ms inference per page. Also requires
   rendering each PDF page to a raster image before inference (~20–50 ms/page via pdfium).
3. **Separate Python sidecar** — run a small Python service that rlpaca calls over a local
   socket. Adds operational complexity; not appropriate for a library.

Option 2 (ONNX via `ort`) is the only viable path for keeping rlpaca as a pure Rust library.
It is preserved as a future optional feature flag (`--features ml-tables`) once the hybrid
heuristic is validated and its gaps are known.

**Hybrid approach detail:**

*Primary — PDF line/rectangle objects:*
PDFs store drawing commands separately from text. Bordered tables are drawn with explicit
`PdfPathObject` or `PdfPageObject` elements. pdfium exposes these via `page.objects()`.
Horizontal and vertical line segments form a grid; intersections define cell boundaries.
Cell text is then assigned by bbox containment. Accuracy ~88–95% on bordered tables.

*Fallback — whitespace-gap heuristic (v2):*
The earlier span-start alignment approach produced severe false positives on LaTeX PDFs where
every word is a separate PDF span — individual word positions coincided across lines and
looked like column alignment. Replaced with **whitespace-gap detection**:

1. For each line, find pairs of adjacent spans where the gap exceeds 1.2× the local font size.
   Record the right-edge of the left span ("gap start").
2. Cluster gap-start positions with COL_SNAP = 6 pt tolerance across all lines.
3. A gap position is "stable" if it appears in ≥ 55% of lines.
4. Require at least 2 stable gap boundaries (= 3 columns minimum). Two-column detection is
   excluded because a 2-column page layout always has one consistent gap at mid-block.

**Key guards:**
- `GAP_MIN_EM = 1.2`: word spacing (~0.25 em) never qualifies; column gaps always do.
- `GAP_LINE_FRACTION = 0.55`: paragraph text gaps vary by line; table column gaps are fixed.
- `GAP_MIN_COUNT = 2`: require ≥3 columns; 2-column layouts are indistinguishable from tables.

Tested on 11 PDFs (drylab.pdf newsletter + 10 arXiv papers): 0 false positives on drylab,
27 genuine tables detected across arXiv papers (mostly numerical result tables ≥3 columns).

**New types needed:**
- `BlockType::Table` — replaces the region in the block list
- `Table` struct with `rows: Vec<Vec<String>>` (2D string grid)
- Markdown serialiser renders as `| col | col |\n|---|---|\n| val | val |`
- JSON serialiser includes `rows` array alongside existing block fields

### Phase 4 — Figure/image extraction

pdfium exposes image objects via `PdfPageObjects`. We can extract image bytes and bounding boxes. Useful for multimodal pipelines.

### Phase 5 — Document intelligence

After clean text + structure extraction is rock-solid, consider optional lightweight layout classification (section headers, abstracts, references) using a small ONNX model. This is what docling does and is the main quality gap for complex academic PDFs.

### WASM target

`rlpaca-core` has no OS-specific deps. In principle it can compile to WASM for browser-side PDF parsing. Would need a WASM-compatible pdfium binding (pdfium supports WASM natively). Could be valuable for client-side document processing.
