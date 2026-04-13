"""
Benchmark: rlpaca vs docling — parse to Markdown + JSON.

Usage — single file:
    python benchmarks/bench_vs_docling.py file.pdf [--runs N]

Usage — multiple files:
    python benchmarks/bench_vs_docling.py file1.pdf file2.pdf file3.pdf [--runs N]

Usage — directory (benchmarks every .pdf in the directory):
    python benchmarks/bench_vs_docling.py /path/to/dir/ [--runs N]

Options:
    --runs N    Number of timed runs per file (default: 5)
    --rlpaca    Benchmark rlpaca only (skip docling)
    --docling   Benchmark docling only (skip rlpaca)

Each file is benchmarked in a subprocess so a crash on one PDF doesn't
abort the rest. Results are printed to stdout and appended to
benchmarks/results/results.jsonl.
"""

import argparse
import json
import multiprocessing
import os
import statistics
import sys
import time
import warnings
from datetime import datetime, timezone
from pathlib import Path

warnings.filterwarnings("ignore")

RESULTS_FILE = Path(__file__).parent / "results" / "results.jsonl"


# ---------------------------------------------------------------------------
# Per-library benchmarks  (run inside worker subprocesses)
# ---------------------------------------------------------------------------

def bench_rlpaca(path: str, runs: int) -> dict:
    import rlpaca

    _ = rlpaca.parse_pdf(path)  # warm-up

    times = []
    word_count = 0
    for _ in range(runs):
        t0 = time.perf_counter()
        doc = rlpaca.parse_pdf(path)
        doc.to_markdown()
        doc.to_json()
        times.append((time.perf_counter() - t0) * 1000)
        word_count = len(doc.text.split())

    return {
        "library":    "rlpaca",
        "median_ms":  round(statistics.median(times), 2),
        "min_ms":     round(min(times), 2),
        "max_ms":     round(max(times), 2),
        "runs":       runs,
        "words":      word_count,
    }


# Module-level singleton so weights are loaded once per worker process.
_docling_converter = None

def _get_docling_converter():
    global _docling_converter
    if _docling_converter is None:
        from docling.document_converter import DocumentConverter
        _docling_converter = DocumentConverter()
    return _docling_converter


def bench_docling(path: str, runs: int) -> dict:
    # NOTE: _get_docling_converter() is called here so model load time is
    # included in the first timed run, not hidden inside a warm-up call.
    # This gives a fair wall-clock cost that matches real-world usage.
    times = []
    word_count = 0
    for _ in range(runs):
        t0 = time.perf_counter()
        converter = _get_docling_converter()
        result = converter.convert(path)
        md = result.document.export_to_markdown()
        result.document.model_dump_json()
        times.append((time.perf_counter() - t0) * 1000)
        word_count = len(md.split())

    return {
        "library":    "docling",
        "median_ms":  round(statistics.median(times), 2),
        "min_ms":     round(min(times), 2),
        "max_ms":     round(max(times), 2),
        "runs":       runs,
        "words":      word_count,
    }


# ---------------------------------------------------------------------------
# Worker — runs in a subprocess, returns result dict via queue
# ---------------------------------------------------------------------------

def _worker(path: str, runs: int, do_rlpaca: bool, do_docling: bool,
            queue: multiprocessing.Queue) -> None:
    """Executed in a child process. Puts result or exception into queue."""
    warnings.filterwarnings("ignore")
    try:
        import rlpaca
        page_count = rlpaca.parse_pdf(path).page_count
        size_kb    = os.path.getsize(path) // 1024

        r = bench_rlpaca(path, runs) if do_rlpaca  else None
        d = bench_docling(path, runs) if do_docling else None

        speedup = (d["median_ms"] / r["median_ms"]) if (r and d) else None
        queue.put({
            "ok":        True,
            "file":      os.path.basename(path),
            "size_kb":   size_kb,
            "pages":     page_count,
            "rlpaca":    r,
            "docling":   d,
            "speedup_x": round(speedup, 1) if speedup else None,
        })
    except Exception as exc:  # noqa: BLE001
        queue.put({"ok": False, "file": os.path.basename(path), "error": str(exc)})


def run_one_isolated(path: str, runs: int, do_rlpaca: bool, do_docling: bool) -> dict:
    """Spawn a subprocess; return result dict (may contain ok=False on crash)."""
    ctx   = multiprocessing.get_context("spawn")
    queue = ctx.Queue()
    proc  = ctx.Process(target=_worker,
                        args=(path, runs, do_rlpaca, do_docling, queue))
    proc.start()
    proc.join()

    if proc.exitcode == 0 and not queue.empty():
        return queue.get()

    # Non-zero exit = crash (segfault, OOM, …)
    return {
        "ok":    False,
        "file":  os.path.basename(path),
        "error": f"subprocess exited with code {proc.exitcode} (likely segfault or OOM)",
    }


# ---------------------------------------------------------------------------
# Printing helpers
# ---------------------------------------------------------------------------

W = 68

def print_file_table(result: dict) -> None:
    r, d = result.get("rlpaca"), result.get("docling")
    print(f"\n  {result['file']}  ({result['size_kb']} KB, {result['pages']} pages)")
    print(f"  {'─'*W}")
    print(f"  {'Library':<12}  {'Median':>9}  {'Min':>9}  {'Max':>9}  {'Words':>7}")
    print(f"  {'─'*W}")
    if r:
        print(f"  {'rlpaca':<12}  {r['median_ms']:>8.1f}ms  "
              f"{r['min_ms']:>8.1f}ms  {r['max_ms']:>8.1f}ms  {r['words']:>7,}")
    if d:
        print(f"  {'docling':<12}  {d['median_ms']:>8.1f}ms  "
              f"{d['min_ms']:>8.1f}ms  {d['max_ms']:>8.1f}ms  {d['words']:>7,}")
    print(f"  {'─'*W}")
    if result.get("speedup_x"):
        print(f"  rlpaca is {result['speedup_x']:.0f}× faster  (median, parse+MD+JSON)")


def print_summary_table(results: list) -> None:
    ok = [r for r in results if r.get("ok")]
    failed = [r for r in results if not r.get("ok")]

    if failed:
        print(f"\n  ⚠  {len(failed)} file(s) failed:")
        for r in failed:
            print(f"     {r['file']}: {r['error']}")

    if len(ok) < 2:
        return

    print(f"\n{'═'*W}")
    print(f"  SUMMARY — {len(ok)} files")
    print(f"{'═'*W}")
    print(f"  {'File':<30}  {'Pages':>5}  {'rlpaca':>9}  {'docling':>9}  {'Speedup':>8}")
    print(f"  {'─'*W}")

    rlpaca_medians  = []
    docling_medians = []

    for res in ok:
        r_ms = f"{res['rlpaca']['median_ms']:.1f}ms"  if res.get("rlpaca")  else "—"
        d_ms = f"{res['docling']['median_ms']:.1f}ms" if res.get("docling") else "—"
        sx   = f"{res['speedup_x']:.0f}×"             if res.get("speedup_x") else "—"
        name = res["file"][:30]
        print(f"  {name:<30}  {res['pages']:>5}  {r_ms:>9}  {d_ms:>9}  {sx:>8}")
        if res.get("rlpaca"):  rlpaca_medians.append(res["rlpaca"]["median_ms"])
        if res.get("docling"): docling_medians.append(res["docling"]["median_ms"])

    print(f"  {'─'*W}")
    if rlpaca_medians and docling_medians:
        avg_r  = statistics.mean(rlpaca_medians)
        avg_d  = statistics.mean(docling_medians)
        avg_sx = avg_d / avg_r
        print(f"  {'AVERAGE':<30}         {avg_r:>8.1f}ms  {avg_d:>8.1f}ms  {avg_sx:>7.0f}×")
    print()


# ---------------------------------------------------------------------------
# CLI
# ---------------------------------------------------------------------------

def collect_pdfs(args_paths: list) -> list:
    pdfs = []
    for p in args_paths:
        path = Path(p).expanduser()
        if path.is_dir():
            pdfs.extend(sorted(path.glob("*.pdf")))
        else:
            pdfs.append(path)
    return [str(p) for p in pdfs]


def debug_one(path: str, show_rlpaca: bool = True, show_docling: bool = True) -> None:
    """Parse with rlpaca and/or docling and print markdown + JSON to stdout."""
    print(f"\n{'═'*72}")
    print(f"  DEBUG: {os.path.basename(path)}")
    print(f"{'═'*72}")

    if show_rlpaca:
        import rlpaca
        doc = rlpaca.parse_pdf(path)

        print(f"\n  Pages: {doc.page_count}  |  title: {doc.title!r}")
        print(f"\n{'─'*72}")
        print("  RLPACA — BLOCK TYPES:")
        print(f"{'─'*72}")
        for page in doc.pages:
            for block in page.blocks:
                preview = block.text[:80].replace("\n", "↵")
                print(f"  p{page.page_number:>3}  {block.block_type:<12}  {preview!r}")

        print(f"\n{'─'*72}")
        print("  RLPACA — MARKDOWN:")
        print(f"{'─'*72}\n")
        print(doc.to_markdown())

        print(f"\n{'─'*72}")
        print("  RLPACA — JSON (first 4000 chars):")
        print(f"{'─'*72}\n")
        j = doc.to_json()
        print(j[:4000])
        if len(j) > 4000:
            print(f"\n  … ({len(j) - 4000} more chars truncated)")

    if show_docling:
        converter = _get_docling_converter()
        result    = converter.convert(path)

        print(f"\n{'─'*72}")
        print("  DOCLING — MARKDOWN:")
        print(f"{'─'*72}\n")
        print(result.document.export_to_markdown())

        print(f"\n{'─'*72}")
        print("  DOCLING — JSON (first 4000 chars):")
        print(f"{'─'*72}\n")
        j = result.document.model_dump_json()
        print(j[:4000])
        if len(j) > 4000:
            print(f"\n  … ({len(j) - 4000} more chars truncated)")


def main() -> None:
    parser = argparse.ArgumentParser(description="Benchmark rlpaca vs docling")
    parser.add_argument("paths", nargs="+", metavar="PDF_OR_DIR")
    parser.add_argument("--runs",    type=int, default=5, metavar="N")
    parser.add_argument("--rlpaca",  action="store_true", help="rlpaca only")
    parser.add_argument("--docling", action="store_true", help="docling only")
    parser.add_argument("--debug",   action="store_true",
                        help="print rlpaca markdown + JSON output instead of benchmarking")
    args = parser.parse_args()

    do_rlpaca  = not args.docling
    do_docling = not args.rlpaca

    pdfs = collect_pdfs(args.paths)

    if args.debug:
        for pdf in pdfs:
            debug_one(pdf, show_rlpaca=do_rlpaca, show_docling=do_docling)
        return
    if not pdfs:
        print("No PDF files found.", file=sys.stderr)
        sys.exit(1)

    print(f"\nBenchmark — {len(pdfs)} file(s), {args.runs} runs each")

    all_results = []
    RESULTS_FILE.parent.mkdir(parents=True, exist_ok=True)

    for i, pdf in enumerate(pdfs, 1):
        print(f"\n[{i}/{len(pdfs)}] {os.path.basename(pdf)}")
        if do_rlpaca:  print("  Running rlpaca…")
        if do_docling: print("  Running docling…")

        result = run_one_isolated(pdf, args.runs, do_rlpaca, do_docling)

        if not result["ok"]:
            print(f"  ✗ FAILED: {result['error']}")
        else:
            print_file_table(result)

        all_results.append(result)

        record = {"timestamp": datetime.now(timezone.utc).isoformat(),
                  "runs": args.runs, **result}
        with RESULTS_FILE.open("a") as f:
            f.write(json.dumps(record) + "\n")

    print_summary_table(all_results)
    print(f"Results saved → {RESULTS_FILE}")


if __name__ == "__main__":
    main()
