#!/usr/bin/env python3
"""Generate license notices from the locked Cargo dependency tree and the Rust standard library."""
import argparse
import json
from pathlib import Path
import re
import subprocess
import sys
from urllib.parse import quote

ROOT = Path(__file__).resolve().parents[1]
OUTPUT = ROOT / "licenses/rust-THIRD_PARTY_NOTICES.txt"
SOURCES = ROOT / "licenses/sources"
CRATES_IO = "registry+https://github.com/rust-lang/crates.io-index"
LICENSE_NAMES = ("license", "licence", "copying", "copyright", "notice", "unlicense", "authors")
# Nested files with these endings are code, for example objc2-foundation/src/copying.rs.
CODE_SUFFIXES = (".rs", ".c", ".h", ".cpp", ".hpp", ".js", ".py", ".sh", ".json", ".toml")
# These crates bundle foreign code that their own files do not cover completely. licenses/sources
# must hold these files for exactly the locked version, so that an update cannot drop them silently.
REVIEWED_CRATES = {
    "brotli-decompressor": {"LICENSE.MIT"},
    "highs-sys": {"LICENSE-APACHE-2.0-highs-sys.txt", "LICENSE-BASICLU.txt", "LICENSE-HiGHS.txt",
                  "LICENSE-IPX.txt", "LICENSE-cuPDLP-C.txt", "LICENSE-pdqsort.txt"},
    "libsqlite3-sys": {"NOTICE-SQLite.txt"},
    "webview2-com-sys": {"LICENSE", "LICENSE-Microsoft-WebView2.txt", "NOTICE-Microsoft-WebView2.txt"},
}
# Only a part of these directories is built; licenses/sources names the texts that apply.
IGNORED_DIRECTORIES = {"highs-sys": "HiGHS"}

# Foreign code whose notice stands only in a source file: beginning of crate name and version, file,
# text in the first line and at the end of the last line of the notice. Comment signs are removed.
SOURCE_NOTICES = (
    ("brotli ", "src/enc/entropy_encode.rs", "Google Inc.", "opensource.org/licenses/MIT"),
    ("brotli-decompressor ", "src/context.rs", "Google Inc.", "opensource.org/licenses/MIT"),
    ("cookie ", "src/secure/macros.rs", "courtesty of `static_assertions`", "for more."),
    ("dtoa ", "src/diyfp.rs", "The C++ implementation preserved here", "the License."),
    ("futures-channel ", "src/mpsc/queue.rs", "Dmitry Vyukov. All rights reserved", "of Dmitry Vyukov."),
    ("glib ", "src/lib.rs", "Based on the stdext crate", "Igor Aleksanov"),
    ("memoffset ", "src/raw_field.rs", "Gilad Naaman, Ralf Jung", "SOFTWARE."),
    ("muda ", "src/platform_impl/gtk/icon.rs", "The winit contributors", "The Commons Conservancy"),
    ("schemars 1.", "src/_private/regex_syntax.rs", "Copied from regex_syntax", "DEALINGS IN THE SOFTWARE."),
    ("tao ", "src/keyboard.rs", "The winit contributors", "END OF W3C SHORT NOTICE"),
    ("tauri ", "src/resources/mod.rs", "the Deno authors", "MIT license."),
    ("tracing-subscriber ", "src/fmt/time/datetime.rs", "musl as a whole", "that text has been removed."),
    ("urlpattern ", "src/lib.rs", "the Deno authors", "MIT license."),
)


def toolchain(root):
    text = (root / "rust-toolchain.toml").read_text(encoding="utf-8")
    match = re.search(r'^channel\s*=\s*"(\d+\.\d+\.\d+)"', text, re.MULTILINE)
    if not match:
        raise RuntimeError("rust-toolchain.toml nennt keine genaue Version")
    return match.group(1)


def is_license(path):
    return path.is_file() and path.name.lower().startswith(LICENSE_NAMES)


def crate_licenses(package, directory):
    """License files of a crate, including those of foreign code in subdirectories."""
    licenses = {path for path in directory.iterdir() if is_license(path)}
    ignored = IGNORED_DIRECTORIES.get(package["name"])
    for path in directory.rglob("*"):
        parts = path.relative_to(directory).parts
        if (len(parts) > 1 and parts[0] != ignored and is_license(path)
                and not path.name.lower().endswith(CODE_SUFFIXES)):
            licenses.add(path)
    if package.get("license_file"):
        licenses.add(directory / package["license_file"])
    return licenses


def embedded_notices(package, directory):
    """Notices from SOURCE_NOTICES, taken from the locked version itself."""
    name = f"{package['name']} {package['version']}"
    sections = []
    for crate, file, first, last in SOURCE_NOTICES:
        if not name.startswith(crate):
            continue
        path = directory / file
        lines = path.read_text(encoding="utf-8").splitlines() if path.is_file() else []
        start = next((i for i, line in enumerate(lines) if first in line), None)
        end = next((i for i, line in enumerate(lines)
                    if start is not None and i >= start and line.rstrip(" -*/").endswith(last)), None)
        if end is None:
            raise RuntimeError(f"Vermerk in {name}, {file} nicht gefunden; SOURCE_NOTICES prüfen")
        text = "\n".join(re.sub(r"^\s*(//[/!]?|/\*|\*/?) ?", "", line) for line in lines[start:end + 1])
        sections.append(f"\n--- Vermerk aus {file} ---\n{text.rstrip()}\n")
    return sections


def source_notice(package):
    """MPL-2.0, section 3.2: tell recipients of the program where to get the source code."""
    if not re.search(r"\bMPL-", package.get("license") or ""):
        return ""
    name, version = package["name"], package["version"]
    if package.get("source") != CRATES_IO:
        raise RuntimeError(f"Quellcode von {name} {version} liegt nicht auf crates.io; Fundort ergänzen")
    file = quote(f"{name}-{version}.crate")
    return (f"Quellcode dieser Version, unverändert verwendet: https://static.crates.io/crates/{name}/{file}\n"
            "(gepacktes Archiv im Format .tar.gz)\n")


def license_text(name, path):
    text = path.read_text(encoding="utf-8-sig").rstrip()
    if not text:
        raise RuntimeError(f"Lizenzdatei ist leer: {path}")
    return f"\n--- {name} ---\n{text}\n"


def heading(name, license):
    return f"\n{'=' * 72}\n{name}\nLizenzangabe: {license}\n"


def std_sections(version, sources):
    """Parts of the standard library linked into the programs; Cargo does not know them."""
    root = sources / f"rust-std-{version}"
    if not root.is_dir():
        raise RuntimeError(f"Lizenztexte der Rust-Standardbibliothek {version} fehlen; "
                           f"{root.name} nach dem Muster der bisherigen Version anlegen")
    return component_sections(root, ())


def component_sections(root, crates):
    """Components described by hand in components.json, for exactly the crate versions named there."""
    components = json.loads((root / "components.json").read_text(encoding="utf-8"))
    listed = {component["directory"] for component in components}
    if listed != {path.name for path in root.iterdir() if path.is_dir()}:
        raise RuntimeError(f"components.json passt nicht zu den Verzeichnissen in {root.name}")
    sections = []
    for component in components:
        reviewed = set(component.get("crates", ()))
        names = {crate.split()[0] for crate in reviewed}
        changed = reviewed ^ {crate for crate in crates if crate.split()[0] in names}
        if changed:
            raise RuntimeError(f"{component['name']} neu prüfen, Versionen geändert: {', '.join(sorted(changed))}")
        paths = sorted((root / component["directory"]).iterdir(), key=lambda path: path.name)
        if not paths or {path.name for path in paths} != set(component["files"]):
            raise RuntimeError(f"Dateien für {component['name']} passen nicht zu components.json")
        sections.append(heading(component["name"], component["license"])
                        + f"Enthalten unter: {component['platforms']}\nProjekt: {component['source']}\n")
        sections.extend(license_text(path.name, path) for path in paths)
    return sections


def crate_sections(package, sources):
    name, version = package["name"], package["version"]
    directory = Path(package["manifest_path"]).parent
    licenses = crate_licenses(package, directory)
    extra = sources / f"{name}-{version}"
    if extra.exists():
        licenses.update(path for path in extra.iterdir() if path.is_file())
    missing = REVIEWED_CRATES.get(name, set()) - {path.name for path in licenses if path.parent == extra}
    if missing:
        raise RuntimeError(f"{name} {version} enthält fremden Code; Lizenzen prüfen und in {extra.name} "
                           f"ergänzen: {', '.join(sorted(missing))}")
    if not licenses:
        raise RuntimeError(f"Kein Lizenztext für {name} {version} gefunden")

    # pathlib sorts Windows paths case-insensitively. Use portable relative
    # string keys so embedded font notices have identical order on every OS.
    def license_key(path):
        if path.is_relative_to(directory):
            return (0, path.relative_to(directory).as_posix())
        return (1, path.relative_to(extra).as_posix())

    sections = [heading(f"{name} {version}", package.get("license") or "siehe Lizenzdatei")
                + f"Autoren laut Cargo-Metadaten: {', '.join(package.get('authors', []))}\n"
                f"Projekt: {package.get('repository') or package.get('homepage') or ''}\n"
                + source_notice(package)]
    sections.extend(license_text(license_key(path)[1], path) for path in sorted(licenses, key=license_key))
    return sections + embedded_notices(package, directory)


def generate():
    metadata = json.loads(subprocess.check_output(
        ["cargo", "metadata", "--locked", "--offline", "--format-version", "1"], cwd=ROOT
    ))
    packages = [package for package in sorted(metadata["packages"], key=lambda p: (p["name"], p["version"]))
                if package["id"] not in metadata["workspace_members"]]
    sections = ["Drittanbieter-Lizenzhinweise für Mittagsband\n"
                "Automatisch erzeugt mit scripts/rust-notices.py aus Cargo.lock und licenses/sources.\n"
                "Gilt gemeinsam für CLI, MCP-Server und Oberfläche und enthält auch\n"
                "plattformspezifische Abhängigkeiten aller Zielplattformen.\n"]
    names = [f"{package['name']} {package['version']}" for package in packages]
    for crate, file, *_ in SOURCE_NOTICES:
        if not any(name.startswith(crate) for name in names):
            raise RuntimeError(f"SOURCE_NOTICES nennt „{crate.strip()}“ ({file}), das nicht mehr verwendet wird")
    sections += std_sections(toolchain(ROOT), SOURCES)
    sections += component_sections(SOURCES / "unicode-data", names)
    for package in packages:
        sections += crate_sections(package, SOURCES)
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
