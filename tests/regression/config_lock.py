"""Lock behaviour-critical Kconfig defaults and sdkconfig.defaults to tests/contract/budgets.json.

Standalone: python3 tests/regression/config_lock.py [--root DIR]. Never reads
the gitignored firmware/sdkconfig; firmware/build/config/sdkconfig.h is
cross-checked only when present.
"""
import argparse
import json
from pathlib import Path
import re
import sys

ROOT = Path(__file__).resolve().parents[2]


def parse_value(raw):
    raw = raw.strip()
    if raw.startswith('"'):
        return json.loads(raw)
    if raw in ("y", "n"):
        return raw == "y"
    return int(raw, 0)


def kconfig_defaults(root):
    """First unconditional `default` of every symbol in the project Kconfig files."""
    found = {}
    files = [*sorted((root / "firmware/components").glob("*/Kconfig")), root / "firmware/main/Kconfig.projbuild"]
    for path in files:
        symbol = None
        for line in path.read_text().splitlines():
            match = re.match(r"\s*config\s+(\w+)\s*$", line)
            if match:
                symbol = match.group(1)
                continue
            match = re.match(r"\s*default\s+(.+?)\s*$", line)
            if match and symbol and symbol not in found and not re.search(r"\sif\s", match.group(1)):
                found[symbol] = parse_value(match.group(1))
    return found


def sdkconfig_defaults(root):
    pins = {}
    for line in (root / "firmware/sdkconfig.defaults").read_text().splitlines():
        line = line.strip()
        match = re.match(r"CONFIG_(\w+)=(.+)$", line)
        if match:
            pins[match.group(1)] = parse_value(match.group(2))
        elif (match := re.match(r"# CONFIG_(\w+) is not set$", line)):
            pins[match.group(1)] = False
    return pins


def sdkconfig_header(path):
    values = {}
    for line in path.read_text().splitlines():
        match = re.match(r"#define CONFIG_(\w+) (.+)$", line)
        if match:
            try:
                values[match.group(1)] = parse_value(match.group(2))
            except ValueError:
                pass  # symbol-valued macros are not project budgets
    return values


def compare(label, expected, actual, errors):
    for key, want in expected.items():
        got = actual.get(key)
        if got != want or type(got) is not type(want):
            errors.append(f"{label}: {key} is {got!r}, budgets.json pins {want!r}")


def check(root=ROOT):
    """Returns {case: error list or None for not_run}."""
    budgets = json.loads((root / "tests/contract/budgets.json").read_text())
    defaults, pins = kconfig_defaults(root), sdkconfig_defaults(root)
    results = {}
    errors = []
    compare("Kconfig default", budgets["kconfig_defaults"], defaults, errors)
    results["kconfig-defaults"] = errors
    errors = []
    compare("sdkconfig.defaults", budgets["sdkconfig_defaults_pins"], pins, errors)
    errors += [f"sdkconfig.defaults: {key} is now pinned; budgets.json lists it as unpinned"
               for key in budgets["sdkconfig_defaults_unpinned"] if key in pins]
    results["sdkconfig-defaults"] = errors
    header = root / "firmware/build/config/sdkconfig.h"
    if not header.is_file():
        results["sdkconfig-h"] = None
        return results
    built = sdkconfig_header(header)
    errors = []
    effective = {key: pins.get(key, want) for key, want in budgets["kconfig_defaults"].items()}
    effective.update(budgets["sdkconfig_defaults_pins"])
    for key, want in effective.items():
        got = built.get(key)
        if isinstance(want, bool):
            got = got == 1  # bool symbols are `#define CONFIG_X 1` or absent
        if got != want or type(got) is not type(want):
            errors.append(f"sdkconfig.h: CONFIG_{key} is {got!r}, expected {want!r}")
    results["sdkconfig-h"] = errors
    return results


def main(argv=None):
    parser = argparse.ArgumentParser()
    parser.add_argument("--root", type=Path, default=ROOT)
    results = check(parser.parse_args(argv).root)
    failed = False
    for case, errors in results.items():
        if errors is None:
            print(f"REGRESSION_CASE config-lock/{case} not_run (firmware/build/config/sdkconfig.h absent)")
        elif errors:
            failed = True
            print("\n".join(errors), file=sys.stderr)
        else:
            print(f"REGRESSION_CASE config-lock/{case} passed")
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
