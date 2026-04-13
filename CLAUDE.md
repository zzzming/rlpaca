# rlpaca — Project Memory for Claude

This file is committed to the repo so Claude has full context across sessions.

---

## What this project is

High-performance PDF parser written in Rust, with Python bindings via PyO3.
Goals: significantly faster than docling/unstructured, outputs clean Markdown and JSON,
usable from Python with `import rlpaca`.

Primary use case: RAG pipelines — clean structured text for chunking and embedding.

---

## Repo layout

```
rlpaca/
├── crates/
│   ├── rlpaca-core/      # Pure Rust — no PyO3. Core types, PDFium backend, layout pipeline.
│   └── rlpaca-py/        # PyO3 extension. Wraps core, exposes Python classes.
├── python/rlpaca/        # Python package. __init__.py locates pdfium, imports .so.
├── benchmarks/           # bench_vs_docling.py — comparison script vs docling.
├── README.md             # Public-facing README.
├── DESIGN.md             # Internal design notes and decision log.
├── TODO.md               # Prioritised todo list.
└── CLAUDE.md             # This file.
```

---

## Environment

- Python: `/Users/ming/miniconda3/bin/python` (conda base env, Python 3.12)
- Do NOT use the system `python3` — it resolves to Homebrew Python 3.13 which doesn't have rlpaca installed
- Build: `maturin develop --release` from the repo root
- Test PDF: `~/Downloads/drylab.pdf` — the only file in ~/Downloads that is OK to read. Other PDFs there contain personal data.
- The arxiv PDFs for benchmarking are also in `~/Downloads/` with `arxiv-` prefix — use explicit paths, never glob `~/Downloads/*.pdf`

---

## How to run things

```bash
# Build after Rust changes
~/miniconda3/bin/maturin develop --release

# Quick correctness check on a PDF
~/miniconda3/bin/python benchmarks/bench_vs_docling.py ~/Downloads/drylab.pdf --debug --rlpaca

# Full benchmark (rlpaca + docling) on multiple files
~/miniconda3/bin/python benchmarks/bench_vs_docling.py ~/Downloads/arxiv-XXX.pdf --runs 3
```

---

## Architecture decisions (summary — full detail in DESIGN.md)

- **PDFium** via `pdfium-render` crate (not MuPDF — AGPL; not lopdf — no per-char bbox)
- **Two crates**: `rlpaca-core` (pure Rust) + `rlpaca-py` (PyO3 only) — clean separation, core testable without Python
- **Coordinates**: top-left origin, points. Converted from PDFium's bottom-left at extraction time.
- **Layout pipeline**: `chars::clean` → `columns::detect` → `blocks::build` (calls `lines::group_into_lines`) → `heading::classify` → `cap_h1_headings` → `reading_order_sort`
- **Parallelism**: PDFium extraction is sequential (global lock); layout analysis runs in parallel via rayon
- **Bold detection**: `font_is_bold_reenforced()` OR font name contains "bold"/"heavy" OR starts with "cmbx" (LaTeX Computer Modern Bold Extended)
- **H1 cap**: only the topmost H1 per page is kept — prevents architecture diagram labels from being promoted to H1

---

## Known issues / active work (see TODO.md for full list)

1. **Missing headings** — bold-at-body-size in non-LaTeX fonts may still be missed (CMBX fixed, Word/InDesign fonts likely OK via "bold" substring, custom fonts at risk)
2. **False positive H2/H3** — figure labels that are 1-2 lines and larger than body text can still fire
3. **No table detection** — tables appear as jumbled text; largest quality gap for RAG use case
4. **No page band filtering** — running headers/footers included in text output, pollutes embeddings

---

## Benchmark observations

- rlpaca is typically 10–50× faster than docling on native-text PDFs
- docling segfaults on some PDFs (likely PyTorch/MPS inference crash); the benchmark script runs each file in a subprocess to isolate crashes
- When comparing output with `--debug`, check: heading structure, table rendering, reading order in multi-column layouts
