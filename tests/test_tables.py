#!/usr/bin/env python3
"""
Table detection smoke tests.

Usage:
    ~/miniconda3/bin/python3 tests/test_tables.py
    ~/miniconda3/bin/python3 tests/test_tables.py --verbose
    ~/miniconda3/bin/python3 tests/test_tables.py --file ~/Downloads/arxiv-2604.06986v1.pdf

Checks:
  - drylab.pdf  : expect 0 tables (newsletter, no real tables)
  - arxiv PDFs  : report table count + preview first 2 tables per file
"""

import argparse
import glob
import os
import sys

import rlpaca


def check_file(path: str, verbose: bool = False) -> dict:
    doc = rlpaca.parse_pdf(path)
    tables = [b for p in doc.pages for b in p.blocks if b.block_type == "table"]

    result = {
        "file": os.path.basename(path),
        "pages": doc.page_count,
        "tables": len(tables),
        "table_info": [],
    }

    for i, t in enumerate(tables[:5]):
        rows = len(t.table_cells) if t.table_cells else 0
        cols = len(t.table_cells[0]) if t.table_cells else 0
        # compute cell density
        total = rows * cols
        filled = sum(1 for r in (t.table_cells or []) for c in r if c.strip())
        density = filled / total if total > 0 else 0.0
        info = {
            "index": i,
            "rows": rows,
            "cols": cols,
            "density": density,
            "text_preview": t.text[:120].replace("\n", " / "),
        }
        result["table_info"].append(info)

    if verbose:
        print(f"\n{'='*60}")
        print(f"File : {result['file']}")
        print(f"Pages: {result['pages']}   Tables: {result['tables']}")
        for info in result["table_info"]:
            print(f"  Table {info['index']}: {info['rows']}×{info['cols']}  "
                  f"density={info['density']:.0%}")
            print(f"    {info['text_preview']}")

    return result


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--verbose", "-v", action="store_true")
    parser.add_argument("--file", help="Test a single file")
    args = parser.parse_args()

    if args.file:
        check_file(args.file, verbose=True)
        return

    downloads = os.path.expanduser("~/Downloads")
    files = [os.path.join(downloads, "drylab.pdf")] + sorted(
        glob.glob(os.path.join(downloads, "arxiv-*.pdf"))
    )

    print(f"{'File':<40} {'Pages':>5} {'Tables':>6}")
    print("-" * 55)

    total_tables = 0
    for path in files:
        if not os.path.exists(path):
            continue
        result = check_file(path, verbose=args.verbose)
        flag = ""
        # drylab is a newsletter — no tables expected
        if result["file"] == "drylab.pdf" and result["tables"] > 0:
            flag = "  ← FALSE POSITIVE?"
        print(f"{result['file']:<40} {result['pages']:>5} {result['tables']:>6}{flag}")
        total_tables += result["tables"]

    print("-" * 55)
    print(f"{'TOTAL':<40} {'':>5} {total_tables:>6}")


if __name__ == "__main__":
    main()
