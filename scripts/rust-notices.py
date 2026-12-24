#!/usr/bin/env python3
"""Generate dependency license notices from the locked Cargo dependency tree."""
import argparse
import json
from pathlib import Path
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[1]
OUTPUT = ROOT / "licenses/rust-THIRD_PARTY_NOTICES.txt"


def generate():
    metadata = json.loads(subprocess.check_output(
        ["cargo", "metadata", "--locked", "--offline", "--format-version", "1"], cwd=ROOT
    ))
    sections = ["Drittanbieter-Lizenzhinweise für Mittagsband\n"
                "Automatisch erzeugt mit scripts/rust-notices.py aus Cargo.lock.\n"
                "Enthält auch plattformspezifische Abhängigkeiten aller Zielplattformen.\n"]
    for package in sorted(metadata["packages"], key=lambda p: (p["name"], p["version"])):
        if package["id"] in metadata["workspace_members"]:
            continue
        directory = Path(package["manifest_path"]).parent
        licenses = set()
        for path in directory.iterdir():
            if path.is_file() and path.name.lower().startswith(("license", "licence", "copying", "copyright", "notice", "unlicense", "authors")):
                licenses.add(path)
        if package.get("license_file"):
            licenses.add(directory / package["license_file"])
        extra = ROOT / "licenses/sources" / f"{package['name']}-{package['version']}"
        if extra.exists():
            licenses.update(path for path in extra.iterdir() if path.is_file())
        if not licenses:
            raise RuntimeError(f"Kein Lizenztext für {package['name']} {package['version']} gefunden")
        sections.append(f"\n{'=' * 72}\n{package['name']} {package['version']}\n"
                        f"Lizenzangabe: {package.get('license') or 'siehe Lizenzdatei'}\n"
                        f"Autoren laut Cargo-Metadaten: {', '.join(package.get('authors', []))}\n"
                        f"Projekt: {package.get('repository') or package.get('homepage') or ''}\n")
        # pathlib sorts Windows paths case-insensitively. Use portable relative
        # string keys so embedded font notices have identical order on every OS.
        def license_key(path):
            if path.is_relative_to(directory):
                return (0, path.relative_to(directory).as_posix())
            return (1, path.relative_to(extra).as_posix())

        for path in sorted(licenses, key=license_key):
            sections.append(f"\n--- {path.name} ---\n{path.read_text(encoding='utf-8').rstrip()}\n")
    return "\n".join(line.rstrip() for line in "".join(sections).splitlines()) + "\n"


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check", action="store_true")
    args = parser.parse_args()
    text = generate()
    if args.check:
        if not OUTPUT.exists() or OUTPUT.read_text(encoding="utf-8") != text:
            sys.exit("Rust-Lizenzhinweise sind veraltet; python3 scripts/rust-notices.py ausführen")
    else:
        OUTPUT.parent.mkdir(parents=True, exist_ok=True)
        OUTPUT.write_text(text, encoding="utf-8")
