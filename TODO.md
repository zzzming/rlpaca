# rlpaca — Todo

Items are grouped by priority. Check off as done.

---

## Immediate (quality validation)

- [ ] Drop a few test PDFs into `tests/fixtures/` and write pytest fixtures
- [ ] Verify `scaled_font_size` values look correct across a sample of real documents
- [ ] Verify column detection on a two-column academic PDF
- [ ] Check reading order on a document with a full-width title above two columns

---

## Heading quality

Heading detection has two distinct failure modes that need separate fixes:

- [x] **Fix A — Caption detection** — "Figure 3:", "Table 1", "Algorithm 2" etc. → `caption`
      before any heading check. Prevents figure labels from being misclassified as H2/H3.
- [x] **Fix B — Numbered section headings** — "1 Introduction", "3.1 Encoder" → `heading_2`/
      `heading_3` regardless of font size. Also fixed `looks_like_list_item` conflict with "3.1".
- [x] **Fix C — Per-page H2 cap** — at most 6 H2 blocks per page; backstop for residual false
      positives after caption detection.
- [x] **Fix D — ALL CAPS short headings** — 1-line, all-uppercase, 1–6 word blocks → `heading_2`.
      Covers legal, medical, and older academic documents that use capitalisation instead of size.
- [x] **Fix E — Page band detection** — cross-page post-processing pass after rayon layout.
      Blocks whose normalised text repeats in the top/bottom 10% zone on ≥3 pages → `PageBand`.
      Excluded from `doc.text`, `page.text()`, and markdown output.
- [ ] **Remaining heading gaps** — audit non-LaTeX bold fonts (Word/InDesign) using `--debug
      --rlpaca` against real documents. CMBX covered; Arial Bold / Calibri Bold rely on "bold"
      substring in font name and should work, but needs verification on live PDFs.

---

## Table detection

- [x] **Add `Table` block type** to `BlockType` enum in `rlpaca-core/src/types.rs`
- [x] **PDF line objects (primary path)** — `extract_path_lines()` from pdfium path objects;
      H/V line clusters → cell grid → `chars_in_bbox()` text assignment. ~88–95% on bordered tables.
- [x] **Whitespace-gap heuristic (fallback)** — detects borderless tables by finding consistent
      large gaps (>1.2 em) within lines across ≥55% of block lines. Requires ≥3 columns.
      Replaces the earlier span-start approach which failed on LaTeX per-word spans.
- [x] **Markdown serialiser** — GFM pipe tables with separator after row 0
- [x] **JSON serialiser** — `table_cells: [[cell, cell], ...]` field in JSON output
- [x] **Python binding** — `block.table_cells` on `Table` blocks

Validated on 11 PDFs: 0 false positives on drylab.pdf newsletter; 27 genuine tables on 10 arXiv
papers (numerical result tables, polarimetry data tables, benchmark comparisons).

**Known limitation**: borderless 2-column tables are excluded (indistinguishable from 2-column
page layouts). Most important scientific tables have ≥3 columns and are detected correctly.

---

## Short-term improvements

- [ ] **`ParseOptions`** Python class: `page_range`, `detect_columns`, `detect_headings`, `password`
- [x] **Soft hyphen joining** — end-of-line `-` before lowercase start → strip hyphen and join.
      Implemented in `finish_block()` in `layout/blocks.rs`.
- [ ] **Pdfium singleton** — `PdfiumBackend::new()` reloads the shared lib on every call; replace
      with `once_cell::Lazy` process-level singleton (low priority — `dlopen` is ref-counted by OS)
- [x] **Cache Rust Document in PyDocument** — `core_cache: Mutex<Option<Document>>` in `PyDocument`.
      `to_markdown()` 9× faster on repeat calls; `to_json()` reconstruction free after first call.
- [x] **CLI** — `rlpaca file.pdf [--format text|json|md] [--pages 1-5]`
      Binary in `crates/rlpaca-cli`. Auto-discovers pdfium from `CONDA_PREFIX`,
      `VIRTUAL_ENV`, `~/miniconda3`, `~/anaconda3`, or system library.
- [x] **Ligature repair via font encoding** — PDFs using non-standard glyph names (e.g. LinLibertineT
      uses `/f_i`, `/t_t` instead of `/fi`, `/tt`) caused pdfium to return C1 control chars
      (U+0080–U+009F) for ligatures, creating word-spacing gaps ("Se ing" instead of "Setting").
      Fix: parse PDF `/Differences` encoding arrays from raw bytes; build per-font char-code→text remap;
      expand ligature glyphs with proportionally divided bboxes. Validated on arxiv-2004.12832v2.pdf.

---

## Medium-term

- [ ] **Wheel packaging** — bundle pdfium `.dylib`/`.so`/`.dll` so `pip install rlpaca` needs no
      extra step
- [ ] **`ParseOptions` in Rust** — thread options through the pipeline (currently all implicit)
- [ ] **Criterion benchmarks** — micro-benchmarks for each pipeline stage

---

## Phase 2 — Scanned PDF / OCR

- [ ] Detect scanned pages (no text layer or very few chars per page)
- [ ] Page-to-image via pdfium (`PdfPage::render_with_config`)
- [ ] Call Tesseract via `tesseract-sys` crate (direct C API, no subprocess)
- [ ] Parallel OCR per page with rayon (Tesseract is thread-safe with separate `TessBaseAPI`)
- [ ] Merge OCR output back into the same `Page`/`Block` type

---

## Phase 3 — Tables (ML, if heuristic proves insufficient)

- [ ] Evaluate LayoutParser + Detectron2 for table boundary detection (~95% accuracy, +200 MB model)
- [ ] Gate behind an optional feature flag so the lean default build stays dependency-free
