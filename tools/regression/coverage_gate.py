#!/usr/bin/env python3
"""Summarise cargo-llvm-cov / coverage.py JSON and enforce coverage-thresholds.json.

Usage: coverage_gate.py OUT_DIR   (reads OUT_DIR/{server,core}.json and python.json if present)
Writes OUT_DIR/summary.md and exits 1 if any measured metric falls below its threshold.
Stable Rust has no branch coverage, so `regions` stands in for branches.
"""
import json
import sys
from pathlib import Path

THRESHOLDS = json.loads(Path(__file__).with_name("coverage-thresholds.json").read_text())


def rust(path):
    totals = json.loads(path.read_text())["data"][0]["totals"]
    return {k: (totals[k]["covered"], totals[k]["count"], totals[k]["percent"]) for k in ("lines", "regions", "functions")}


def python(path):
    totals = json.loads(path.read_text())["totals"]
    out = {"lines": (totals["covered_lines"], totals["num_statements"], totals["percent_covered"])}
    if totals.get("num_branches"):
        out["branches"] = (totals["covered_branches"], totals["num_branches"],
                           100.0 * totals["covered_branches"] / totals["num_branches"])
    return out


def main(out):
    out = Path(out)
    rows, failures = [], []
    for name, reader in (("server", rust), ("core", rust), ("python", python)):
        path = out / f"{name}.json"
        if not path.exists():
            rows.append(f"| {name} | not measured | | | |")
            if name in THRESHOLDS and THRESHOLDS[name].get("required", True):
                failures.append(f"{name}: no coverage data")
            continue
        for metric, (covered, count, pct) in reader(path).items():
            floor = THRESHOLDS.get(name, {}).get(metric)
            ok = floor is None or pct + 1e-9 >= floor
            if not ok:
                failures.append(f"{name} {metric} {pct:.2f}% < {floor}%")
            rows.append(f"| {name} | {metric} | {covered}/{count} | {pct:.2f}% | {'' if floor is None else f'≥ {floor}%'} {'' if ok else 'FAIL'} |")
    text = "\n".join(["# Coverage summary", "", "| Crate | Metric | Covered | Percent | Threshold |",
                      "| --- | --- | ---: | ---: | --- |", *rows, "",
                      "Regions stand in for branches (stable Rust has no branch coverage).", ""])
    (out / "summary.md").write_text(text)
    print(text)
    for f in failures:
        print("COVERAGE FAIL:", f, file=sys.stderr)
    return 1 if failures else 0


if __name__ == "__main__":
    raise SystemExit(main(sys.argv[1]))
