#!/usr/bin/env python3
"""Write the coverage of the workspace and of each crate as a Markdown table.

Reads the summary of cargo-llvm-cov: cargo llvm-cov report --json --summary-only
"""
import argparse
import json
import sys
from pathlib import Path, PurePosixPath

ROOT = Path(__file__).resolve().parent.parent
KINDS = {"lines": "Zeilen", "functions": "Funktionen", "regions": "Regionen"}


def crate(file, root):
    """The folder below crates/. Anything else means that the report covers foreign code."""
    parts = PurePosixPath(file).relative_to(PurePosixPath(root)).parts
    if len(parts) < 3 or parts[0] != "crates":
        raise ValueError(f"{file} belongs to no crate of the workspace")
    return parts[1]


def add(files):
    return {kind: tuple(sum(file["summary"][kind][key] for file in files) for key in ("covered", "count"))
            for kind in KINDS}


def collect(report, root, crates):
    """Covered and existing lines, functions and regions: for each crate and for all files."""
    (data,) = report["data"]
    groups = {name: [] for name in sorted(crates)}
    for file in data["files"]:
        name = crate(file["filename"], root)
        if name not in groups:
            raise ValueError(f"{file['filename']} belongs to no crate of the workspace")
        groups[name].append(file)
    missing = [name for name, files in groups.items() if not files]
    if missing:
        raise ValueError(f"no coverage for {', '.join(missing)}")
    total = add(data["files"])
    # A file that is counted twice or left out would go unnoticed otherwise.
    expected = {kind: (data["totals"][kind]["covered"], data["totals"][kind]["count"]) for kind in KINDS}
    if total != expected:
        raise ValueError(f"the files add up to {total}, the report says {expected}")
    return {name: add(files) for name, files in groups.items()}, total


def share(covered, count):
    """Rounded down, so that 100 % means that nothing is missing."""
    if not count:
        return "–"
    tenths = covered * 1000 // count
    return f"{tenths // 10},{tenths % 10} % ({covered} / {count})"


def table(crates, total):
    lines = ["| Crate | " + " | ".join(KINDS.values()) + " |", "| --- |" + " ---: |" * len(KINDS)]
    for name, values in [*((f"`{name}`", values) for name, values in crates.items()), ("**Gesamt**", total)]:
        lines.append(f"| {name} | " + " | ".join(share(*values[kind]) for kind in KINDS) + " |")
    return "\n".join(lines)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("summary", type=Path)
    arguments = parser.parse_args()
    report = json.loads(arguments.summary.read_text(encoding="utf-8"))
    names = [manifest.parent.name for manifest in ROOT.glob("crates/*/Cargo.toml")]
    try:
        crates, total = collect(report, ROOT.as_posix(), names)
    except ValueError as error:
        sys.exit(f"Unexpected coverage report: {error}")
    sys.stdout.reconfigure(encoding="utf-8")
    print("## Testabdeckung (Rust, Linux)\n")
    print(table(crates, total))
    print("\nUmfang und Grenzen stehen in `docs/Entwicklung.md` unter „Testabdeckung“. "
          "Der Bericht je Datei liegt als Artefakt am Lauf.")


if __name__ == "__main__":
    main()
