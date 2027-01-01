#!/usr/bin/env python3
"""Write the software bill of materials (SBOM) of a system as CycloneDX into dist/ and check it.

Everything comes from the checked out commit and the locked crates, nothing from the machine: the same
commit gives the same files everywhere. See "Stückliste (SBOM)" in docs/Entwicklung.md.
"""
import argparse
from datetime import datetime, timezone
import hashlib
import importlib.util
import json
from pathlib import Path
import platform
import re
import subprocess
import sys
from urllib.parse import quote
import uuid

import json_schema
import mcpb
import package

ROOT = package.ROOT
REPOSITORY = "https://github.com/DonKonfetti/Mittagsband"
AUTHOR = {"name": "DonKonfetti", "url": [REPOSITORY]}
REVIEW = f"{REPOSITORY}/blob/main/docs/Lizenzpr%C3%BCfung-HiGHS.md"
SCHEMA = ROOT / "scripts/cyclonedx"
TARGETS = {"linux-x64": "x86_64-unknown-linux-gnu", "windows-x64": "x86_64-pc-windows-msvc",
           "macos-arm64": "aarch64-apple-darwin"}
CLI, MCP, DESKTOP = package.PROGRAMS.values()
PROGRAMS = (CLI, MCP, DESKTOP)

# Crates that compile C, C++ or Objective-C or bring compiled libraries. Cargo knows nothing about
# what is inside, so each one has to be looked at: does it contain foreign components? Those with
# their own entries in embedded() are bound to the version reviewed in licenses/sources.
WITH_COMPONENTS = {"highs-sys", "libsqlite3-sys", "webview2-com-sys"}
OWN_CODE = {"objc2-exception-helper", "wayland-backend",
            "windows_x86_64_msvc"}  # Only an import library for DLLs of Windows.
NATIVE_BUILD = {"cc", "cmake", "nasm-rs", "cxx-build", "autotools", "meson"}
NATIVE_FILES = {".a", ".lib", ".o", ".obj"}
# Sections of HiGHS/THIRD_PARTY_NOTICES.md. Only the first two are built.
HIGHS_NOTICES = {"cuPDLP-C", "pdqsort", "amd", "catch", "cli", "metis", "OpenBLAS", "QDLDL", "rcm", "zstr",
                 "Apache License 2.0"}

# Static libraries of Microsoft and the programs that contain them; linked() compares this with the
# linker maps. The versions depend on the build machine and are therefore not in the files.
MSVC_RUNTIME = {
    "libcmt": ("Start- und Laufzeitcode von Visual C++", PROGRAMS),
    "libvcruntime": ("Visual-C++-Laufzeit", PROGRAMS),
    "libcpmt": ("C++-Standardbibliothek von Visual C++", PROGRAMS),
    "libucrt": ("Universal CRT aus dem Windows SDK", (CLI, MCP)),
}
# Provided by the system: name, programs and the libraries that linked() finds in the programs.
SYSTEM_LIBRARIES = {
    "linux-x64": [
        ("glibc", PROGRAMS, {"libc.so.6", "libm.so.6", "ld-linux-x86-64.so.2"}),
        ("libstdc++", PROGRAMS, {"libstdc++.so.6"}),
        ("libgcc", PROGRAMS, {"libgcc_s.so.1"}),
        ("WebKitGTK 4.1", (DESKTOP,), {"libwebkit2gtk-4.1.so.0", "libjavascriptcoregtk-4.1.so.0"}),
        ("GTK 3", (DESKTOP,), {"libgtk-3.so.0", "libgdk-3.so.0"}),
        ("GDK-Pixbuf", (DESKTOP,), {"libgdk_pixbuf-2.0.so.0"}),
        ("GLib", (DESKTOP,), {"libglib-2.0.so.0", "libgobject-2.0.so.0", "libgio-2.0.so.0"}),
        ("cairo", (DESKTOP,), {"libcairo.so.2"}),
        ("libsoup 3", (DESKTOP,), {"libsoup-3.0.so.0"}),
        ("Wayland-Client", (DESKTOP,), {"libwayland-client.so.0"}),
    ],
    "windows-x64": [
        ("Windows-Systembibliotheken", PROGRAMS, set()),
        # The other programs contain it, see libucrt above.
        ("Universal CRT", (DESKTOP,), set()),
        ("Microsoft Edge WebView2 Runtime", (DESKTOP,), set()),
    ],
    "macos-arm64": [("macOS-Systembibliotheken und Frameworks", PROGRAMS, set())],
}

SCOPE = ("Aufgenommen sind die Bestandteile der ausgelieferten Programme: alle direkten und indirekten normalen "
         "Abhängigkeiten aus Cargo.lock mit den Features des jeweiligen Programms und Zielsystems, dazu die "
         "eingebetteten Bestandteile, die Cargo nicht kennt. Nicht enthalten sind Build- und Testabhängigkeiten "
         "und Prozedurmakros; sie laufen nur beim Bauen, auch wenn von ihnen erzeugter Code im Programm steht.")
GRAPH = ("Die Abhängigkeiten gelten für alle Programme zusammen. Welches Programm einen Bestandteil enthält, sagt "
         "allein dessen Eigenschaft mittagsband:program. Die Erweiterung für Claude Desktop (.mcpb) enthält nur "
         f"{MCP}.")
GAPS = [
    "Bibliotheken des Systems (isExternal) stehen ohne Version da, denn sie liefert das System des Benutzers. "
    "Bibliotheken, die ein Programm erst zur Laufzeit nachlädt, sind nicht einzeln aufgeführt.",
    "Code, den die C- und C++-Compiler aus eigenen Startdateien, Hilfsbibliotheken und Headern übernehmen, ist nicht "
    "einzeln aufgeführt, ebenso die Versionen dieser Compiler.",
    "Fremder Code und Unicode-Tabellen, die Autoren in ihre Crates übernommen haben, sind nicht als eigene Bestandteile "
    "aufgeführt. Die bekannten Fälle stehen in den Lizenzhinweisen.",
]
NO_VERSION = "Version im Quelltext nicht angegeben; der Stand ist der aus dem Crate {}."


def load_notices():
    spec = importlib.util.spec_from_file_location("rust_notices", ROOT / "scripts/rust-notices.py")
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


notices = load_notices()


def output(*command):
    return subprocess.run(command, cwd=ROOT, check=True, stdout=subprocess.PIPE, encoding="utf-8").stdout


def read_commit():
    """The commit and its time. A changed checkout would give a file that names the wrong commit."""
    if changed := output("git", "status", "--porcelain", "--untracked-files=no").rstrip():
        raise RuntimeError(f"Die SBOM nennt den Commit; Änderungen zuerst committen:\n{changed}")
    commit, seconds = output("git", "show", "-s", "--format=%H %ct", "HEAD").split()
    return commit, datetime.fromtimestamp(int(seconds), timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")


def read_packages():
    """All locked packages by name and version, and the checksums of their archives on crates.io."""
    metadata = json.loads(output("cargo", "metadata", "--locked", "--offline", "--format-version", "1"))
    packages = {(item["name"], item["version"]): item for item in metadata["packages"]}
    if len(packages) != len(metadata["packages"]):
        raise RuntimeError("Cargo.lock enthält ein Paket in derselben Version aus zwei Quellen")
    for item in packages.values():
        if item["source"] not in (None, notices.CRATES_IO):
            raise RuntimeError(f"{item['name']} {item['version']} stammt nicht von crates.io; Herkunft ergänzen")
    return packages, read_checksums((ROOT / "Cargo.lock").read_text(encoding="utf-8"))


def read_checksums(lock):
    # tomllib needs Python 3.11, the scripts run with 3.10.
    entries = re.findall(r'^name = "([^"]+)"\nversion = "([^"]+)"\nsource = "[^"]+"\nchecksum = "([0-9a-f]{64})"$',
                         lock, re.MULTILINE)
    return {(name, version): checksum for name, version, checksum in entries}


def parse_tree(text):
    """Direct dependencies and features of every package in the output of cargo tree, as (name, version)."""
    edges, features, parents = {}, {}, []
    for line in text.splitlines():
        # Path and "proc-macro" follow the version in brackets, (*) marks a package listed before.
        match = re.fullmatch(r"(\d+)\|(\S+) v(\S+)(?: \(.*\))?\|(\S*)(?: \(\*\))?", line)
        if not match:
            raise RuntimeError(f"Unbekannte Ausgabe von cargo tree: {line}")
        depth, key = int(match[1]), (match[2], match[3])
        edges.setdefault(key, set())
        features.setdefault(key, set()).update(filter(None, match[4].split(",")))
        del parents[depth:]
        if parents:
            edges[parents[-1]].add(key)
        parents.append(key)
    return edges, features


def dependencies(crate, target):
    """Crates in a program. Each program is resolved alone, because package.py builds it alone."""
    return parse_tree(output("cargo", "tree", "--locked", "--offline", "--edges", "normal,no-proc-macro",
                             "--target", target, "--package", crate, "--prefix", "depth", "--format", "|{p}|{f}"))


def properties(programs=(), gap=None, **values):
    entries = [("gap", gap)] if gap else []
    entries += [("program", program) for program in PROGRAMS if program in programs]
    return [{"name": f"mittagsband:{name}", "value": value} for name, value in [*entries, *values.items()]]


def link(kind, url):
    return {"type": kind, "url": url}


def license_choice(text):
    """Cargo still accepts a slash for OR, SPDX does not."""
    return [{"expression": re.sub(r"\s*/\s*", " OR ", text)}]


def crate_url(name, version):
    return f"pkg:cargo/{name}@{quote(version, safe='')}"


def crate_component(item, checksum, programs):
    name, version = item["name"], item["version"]
    component = {"type": "library", "bom-ref": reference(item), "name": name, "version": version}
    if item["source"] is None:
        component["type"] = "application" if name in package.PROGRAMS else "library"
        component["name"] = package.PROGRAMS.get(name, name)
    else:
        component["hashes"] = [{"alg": "SHA-256", "content": checksum}]
        component["purl"] = crate_url(name, version)
    if not item["license"]:
        raise RuntimeError(f"{name} {version} nennt keine Lizenz; Angabe ergänzen")
    component["licenses"] = license_choice(item["license"])
    if item["source"] and re.match(r"https?://", item["repository"] or ""):
        component["externalReferences"] = [link("vcs", item["repository"])]
    component["properties"] = properties(programs)
    return component


def reference(item):
    if item["source"] is None:
        return package.PROGRAMS.get(item["name"], item["name"])
    return crate_url(item["name"], item["version"])


def find(directory, file, pattern):
    """A fact from the locked source code. If it is no longer there, the component needs a new review."""
    match = re.search(pattern, (directory / file).read_text(encoding="utf-8"), re.MULTILINE)
    if not match:
        raise RuntimeError(f"{directory.name}/{file}: Angabe für die SBOM nicht gefunden; Bestandteil neu prüfen")
    return match[1]


def check_native_code(crates):
    """Foreign code compiled into a crate must not appear or change without a review."""
    for item in crates:
        name, directory = item["name"], Path(item["manifest_path"]).parent
        builds = {dependency["name"] for dependency in item["dependencies"] if dependency["kind"] == "build"}
        native = builds & NATIVE_BUILD or any(path.suffix.lower() in NATIVE_FILES for path in directory.rglob("*"))
        if native and name not in WITH_COMPONENTS | OWN_CODE:
            raise RuntimeError(f"{name} {item['version']} enthält nativen Code; auf fremde Bestandteile prüfen und in "
                               "scripts/sbom.py eintragen")
        if name in WITH_COMPONENTS and not (notices.SOURCES / f"{name}-{item['version']}").is_dir():
            raise RuntimeError(f"{name} {item['version']}: eingebettete Bestandteile neu prüfen, siehe licenses/sources")


def highs(directory, features, origin):
    if other := features - {"build", "default", "highs_release"}:
        raise RuntimeError(f"highs-sys baut mit {sorted(other)} weitere Bestandteile; SBOM ergänzen")
    found = set(re.findall(r"^## (.+?)\s*$", (directory / "HiGHS/THIRD_PARTY_NOTICES.md").read_text(encoding="utf-8"),
                           re.MULTILINE))
    if found != HIGHS_NOTICES:
        raise RuntimeError(f"HiGHS nennt andere fremde Bestandteile: {sorted(found ^ HIGHS_NOTICES)}; neu prüfen")
    version = ".".join(find(directory, "HiGHS/Version.txt", rf"^HIGHS_{part}=(\d+)$") for part in ("MAJOR", "MINOR", "PATCH"))
    for part in ("ipx", "basiclu"):
        find(directory, "HiGHS/cmake/sources.cmake", rf"(ipm/{part}/\w+\.cc?)$")
    pdlp = "HiGHS/highs/pdlp/cupdlp/glbopts.h"
    revision = find(directory, "HiGHS/THIRD_PARTY_NOTICES.md", r"(https://github\.com/COPT-Public/cuPDLP-C/tree/[0-9a-f]{40})$")
    parts = [
        {"name": "IPX", "version": find(directory, "HiGHS/highs/ipm/ipx/lp_solver.cc", r'"IPX version ([\d.]+)\\n"'),
         "licenses": license_choice("MIT"), "externalReferences": [link("vcs", "https://github.com/ERGO-Code/ipx")]},
        {"name": "BASICLU", "gap": NO_VERSION.format(origin), "licenses": license_choice("MIT"),
         "externalReferences": [link("vcs", "https://github.com/ERGO-Code/basiclu")]},
        {"name": "cuPDLP-C", "version": find(directory, pdlp, r'^#define cupdlp_VERSION \\\n\s*\("([\d.]+)"\)'),
         "description": "Für HiGHS angepasst; der Verweis nennt den übernommenen Stand.",
         "licenses": license_choice("MIT"), "externalReferences": [link("vcs", revision)]},
        {"name": "pdqsort", "gap": NO_VERSION.format(origin), "licenses": license_choice("Zlib"),
         "externalReferences": [link("vcs", "https://github.com/orlp/pdqsort")]},
    ]
    return {"name": "HiGHS", "version": version, "purl": f"pkg:github/ergo-code/highs@v{version}",
             "licenses": license_choice("MIT"), "parts": parts,
             "externalReferences": [link("vcs", "https://github.com/ERGO-Code/HiGHS")]}


def sqlite(directory, features, _origin):
    if "bundled" not in features or any("sqlcipher" in feature for feature in features):
        raise RuntimeError("libsqlite3-sys enthält nicht mehr das mitgelieferte SQLite; SBOM anpassen")
    version = find(directory, "sqlite3/sqlite3.h", r'^#define SQLITE_VERSION +"([\d.]+)"$')
    return {"name": "SQLite", "version": version, "purl": f"pkg:generic/sqlite@{version}",
             "cpe": f"cpe:2.3:a:sqlite:sqlite:{version}:*:*:*:*:*:*:*",
             "licenses": [{"license": {"name": "Public Domain", "url": "https://sqlite.org/copyright.html"}}],
             "externalReferences": [link("website", "https://sqlite.org/")]}


def webview2(directory, _features, _origin):
    """The crate names no version of the loader. licenses/sources holds the one with the same bytes."""
    source = notices.SOURCES / directory.name
    version = find(source, "SOURCE.txt", r"^https://www\.nuget\.org/packages/Microsoft\.Web\.WebView2/([\d.]+)$")
    checksum = find(source, "SOURCE.txt", r"^([0-9a-f]{64})$")
    if hashlib.sha256((directory / "x64/WebView2LoaderStatic.lib").read_bytes()).hexdigest() != checksum:
        raise RuntimeError("Der WebView2-Loader ist nicht mehr der geprüfte; licenses/sources anpassen")
    return {"name": "WebView2-Loader", "version": version, "supplier": {"name": "Microsoft"},
             "description": "Statische Bibliothek WebView2LoaderStatic.lib aus dem WebView2 SDK",
             "purl": f"pkg:nuget/Microsoft.Web.WebView2@{version}",
             "hashes": [{"alg": "SHA-256", "content": checksum}], "licenses": license_choice("BSD-3-Clause")}


EMBEDDED = {"highs-sys": highs, "libsqlite3-sys": sqlite, "webview2-com-sys": webview2}


def standard_library(system):
    """The standard library and what it contains on this system, from the reviewed license texts."""
    version = notices.toolchain(ROOT)
    root = notices.SOURCES / f"rust-std-{version}"
    if not root.is_dir():
        raise RuntimeError(f"Bestandteile der Rust-Standardbibliothek {version} prüfen, siehe licenses/sources")
    name = {"linux-x64": "Linux", "windows-x64": "Windows", "macos-arm64": "macOS"}[system]
    main, parts = None, []
    for entry in json.loads((root / "components.json").read_text(encoding="utf-8")):
        if name not in entry["platforms"].split(", "):
            continue
        part = {"licenses": license_choice(entry["license"])}
        if entry["name"] == f"Rust-Standardbibliothek {version}":
            main = {**part, "name": "Rust-Standardbibliothek", "version": version,
                    "purl": f"pkg:github/rust-lang/rust@{version}",
                    "cpe": f"cpe:2.3:a:rust-lang:rust:{version}:*:*:*:*:*:*:*",
                    "externalReferences": [link("vcs", entry["source"])]}
            continue
        match = re.fullmatch(rf"(.+?)(?: (\d\S*))? \(Rust-Standardbibliothek {re.escape(version)}\)", entry["name"])
        if not match:
            raise RuntimeError(f"components.json: unerwarteter Name {entry['name']}")
        part.update({"name": match[1], "externalReferences": [link("vcs", entry["source"])]})
        if match[2]:
            part["version"] = match[2]
            if entry["source"] == f"https://crates.io/crates/{match[1]}/{match[2]}":
                part.update({"purl": crate_url(match[1], match[2]),
                             "externalReferences": [link("distribution", entry["source"])]})
        else:
            part["gap"] = f"Ohne eigene Versionsangabe; der Stand ist der aus Rust {version}, siehe Verweis."
        parts.append(part)
    return {**main, "parts": parts}


class Bom:
    def __init__(self):
        self.components, self.edges = {}, {}

    def add(self, component, parents=()):
        name = component["bom-ref"]
        if name in self.components:
            raise RuntimeError(f"{name} steht zweimal in der SBOM")
        self.components[name] = component
        for parent in parents:
            self.edges.setdefault(parent, set()).add(name)

    def embed(self, part, parents, programs, prefix="embedded:"):
        """A component Cargo does not know, with its own parts."""
        part = dict(part)
        name, parts, gap = prefix + part["name"], part.pop("parts", []), part.pop("gap", None)
        self.add({"type": "library", "bom-ref": name, **part, "properties": properties(programs, gap)}, parents)
        for inner in parts:
            self.embed(inner, [name], programs, f"{name}/")


def system_parts(bom, system):
    if system == "windows-x64":
        for name, (description, programs) in MSVC_RUNTIME.items():
            bom.embed({"name": f"{name}.lib", "description": f"{description}, statisch gelinkt",
                       "supplier": {"name": "Microsoft"}, "externalReferences": [link("documentation", REVIEW)],
                       "gap": "Die Version bestimmt der Build-Rechner; sie steht im Protokoll des Paketbaus. Was zu den "
                              "Lizenzbedingungen belegt ist, sagt der Verweis."}, programs, programs)
    for name, programs, _ in SYSTEM_LIBRARIES[system]:
        bom.embed({"name": name, "isExternal": True,
                   "gap": "Nicht im Paket enthalten; Version und Herkunft bestimmt das System des Benutzers."},
                  programs, programs, "system:")


def files(version, system):
    """Programs of each package and extension."""
    formats = next(formats for name, formats in package.SYSTEMS.values() if name == system)
    return {**{f"Mittagsband-{version}-{system}.{name}": PROGRAMS for name in formats},
            f"Mittagsband-{version}-{system}.mcpb": (MCP,)}


def file_name(version, system):
    return f"Mittagsband-{version}-{system}.cdx.json"


def generate(system, commit, time, packages, checksums):
    target, version = TARGETS[system], mcpb.workspace_version()
    bom, users, features = Bom(), {}, {}
    for crate, program in package.PROGRAMS.items():
        edges, enabled = dependencies(crate, target)
        for key, direct in edges.items():
            users.setdefault(key, set()).add(program)
            features.setdefault(key, set()).update(enabled[key])
            bom.edges.setdefault(reference(packages[key]), set()).update(reference(packages[item]) for item in direct)
    check_native_code(packages[key] for key in users if packages[key]["source"])
    for key, programs in users.items():
        item = packages[key]
        bom.add(crate_component(item, checksums.get(key), programs))
        if item["source"] is None and item["name"] in package.PROGRAMS:
            bom.components[reference(item)]["properties"] += [
                {"name": "mittagsband:package", "value": name}
                for name, contents in files(version, system).items() if program_of(item) in contents]
        if item["name"] in EMBEDDED:
            directory = Path(item["manifest_path"]).parent
            part = EMBEDDED[item["name"]](directory, features[key], f"{item['name']} {item['version']}")
            bom.embed(part, [reference(item)], programs)
    bom.embed(standard_library(system), PROGRAMS, PROGRAMS)
    system_parts(bom, system)
    bom.edges["Mittagsband"] = set(PROGRAMS)
    return {
        "$schema": "http://cyclonedx.org/schema/bom-1.7.schema.json",
        "bomFormat": "CycloneDX",
        "specVersion": "1.7",
        # Repeatable, unlike a random number: it stands for this commit and system.
        "serialNumber": f"urn:uuid:{uuid.uuid5(uuid.NAMESPACE_URL, f'{REPOSITORY}/commit/{commit}#{system}')}",
        "version": 1,
        "metadata": {
            # The time of the commit: the time of the run would change the file.
            "timestamp": time,
            "lifecycles": [{"phase": "pre-build"}],
            "tools": {"components": [{"type": "application", "name": "scripts/sbom.py", "version": commit}]},
            "supplier": AUTHOR,
            "manufacturer": AUTHOR,
            "component": {
                "type": "application", "bom-ref": "Mittagsband", "name": "Mittagsband", "version": version,
                "description": f"Lokale Kursplanung für Schulen, Programme für {target}",
                "licenses": license_choice("MIT"),
                "purl": f"pkg:github/donkonfetti/mittagsband@{commit}",
                "externalReferences": [link("vcs", f"{REPOSITORY}/tree/{commit}")],
                "properties": properties(commit=commit, target=target),
            },
            "properties": [*properties(scope=SCOPE), *properties(dependencies=GRAPH),
                           *(entry for gap in GAPS for entry in properties(gap=gap))],
        },
        "components": [bom.components[name] for name in sorted(bom.components)],
        "dependencies": [{"ref": name, "dependsOn": sorted(bom.edges[name])} for name in sorted(bom.edges)],
        # See the gaps: what the programs take from the system and the compilers is not listed completely.
        "compositions": [{"aggregate": "incomplete", "dependencies": sorted(PROGRAMS)}],
    }


def program_of(item):
    return package.PROGRAMS[item["name"]]


def strings(value, path="$"):
    """All texts with their place in the file."""
    if isinstance(value, dict):
        for name, item in value.items():
            yield from strings(item, f"{path}.{name}")
    elif isinstance(value, list):
        for index, item in enumerate(value):
            yield from strings(item, f"{path}[{index}]")
    elif isinstance(value, str):
        yield path, value


# Nothing about the machine or its user: absolute paths of all systems, e-mail addresses, and URLs with a
# user or a query, which may hold access data.
PRIVATE = re.compile(r"\\|file:|(^|[\s\"'(=])[~/]/?\w|(?<![a-z])[a-z]:/|://[^/\s]*@|://.*\?"
                     r"|[\w.+-]+@[\w-]+\.[a-z]{2,}", re.IGNORECASE)


def check(bom, schema):
    """Errors against the official schema and what it cannot express."""
    # Alone and without the text, which the other messages would put into a public log.
    if private := [path for path, text in strings(bom) if PRIVATE.search(text)]:
        return [f"{path}: local path or access data" for path in private]
    errors = schema.errors(bom)
    names = [bom["metadata"]["component"]["bom-ref"], *(component["bom-ref"] for component in bom["components"])]
    if len(set(names)) != len(names):
        errors.append("bom-ref is not unique")
    used = {name for entry in bom["dependencies"] for name in entry["dependsOn"]}
    unknown = used.union(entry["ref"] for entry in bom["dependencies"]) - set(names)
    errors += [f"unknown reference {name}" for name in sorted(unknown)]
    return errors + [f"component that nothing uses: {name}" for name in sorted(set(names[1:]) - used)]


def serialize(bom):
    return (json.dumps(bom, ensure_ascii=False, indent=2) + "\n").encode("utf-8")


def write(folder, systems):
    """Create and check all systems everywhere, so that the logs of different machines can be compared."""
    (commit, time), (packages, checksums) = read_commit(), read_packages()
    schema, version = json_schema.Schema(SCHEMA, "bom-1.7.schema.json"), mcpb.workspace_version()
    contents = {}
    for system in TARGETS:
        bom = generate(system, commit, time, packages, checksums)
        if errors := check(bom, schema):
            raise RuntimeError(f"SBOM für {system} ist fehlerhaft:\n" + "\n".join(errors))
        contents[system] = serialize(bom)
    folder.mkdir(parents=True, exist_ok=True)
    print(f"Commit {commit}")
    for system, content in contents.items():
        written = system in systems
        if written:
            (folder / file_name(version, system)).write_bytes(content)
        print(f"{hashlib.sha256(content).hexdigest()}  {file_name(version, system)}{'' if written else ' (only checked)'}")


def linked_errors(system, program, found):
    """Compare the libraries found in a program with those in the file."""
    if system == "macos-arm64":
        foreign = {name for name in found if not name.startswith(("/usr/lib/", "/System/Library/"))}
        # macOS has its own SQLite; libsqlite3-sys takes it if an environment variable asks for that.
        own = {name for name in found if "sqlite" in name.lower()}
        return ([f"{program}: {name} gehört nicht zu macOS" for name in sorted(foreign)]
                + [f"{program}: {name} statt des eingebetteten SQLite" for name in sorted(own)])
    if system == "windows-x64":
        crates = {f"lib{name.replace('-', '_')}" for name in WITH_COMPONENTS}
        found = {re.sub(r"-[0-9a-f]{16}$", "", name.lower()) for name in found} - crates
        groups = [{name} for name, (_, programs) in MSVC_RUNTIME.items() if program in programs]
    else:
        groups = [libraries for _, programs, libraries in SYSTEM_LIBRARIES[system] if program in programs]
    return ([f"{program}: {name} fehlt in der SBOM" for name in sorted(found - set().union(*groups))]
            + [f"{program} verwendet {' und '.join(sorted(group))} nicht" for group in groups if not group & found])


def linked(system, release):
    """The libraries of the built programs, to notice when the lists above are outdated."""
    errors = []
    for program in PROGRAMS:
        if system == "windows-x64":
            text = (release / "maps" / f"{program}.map").read_text(encoding="utf-8", errors="replace")
            found = {name for name, _ in package.linked_objects(text)}
        elif system == "linux-x64":
            found = set(re.findall(r"\(NEEDED\).*\[(.+)\]", output("readelf", "--dynamic", "--wide", str(release / program))))
        else:
            found = set(re.findall(r"^\s+(\S+) \(", output("otool", "-L", str(release / program)), re.MULTILINE))
        if not found:
            raise RuntimeError(f"{program}: keine Bibliotheken gefunden")
        print(f"{program}:", *sorted(found))
        errors += linked_errors(system, program, found)
    if errors:
        raise RuntimeError("Die Angaben in scripts/sbom.py passen nicht zu den Programmen:\n" + "\n".join(errors))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="command", required=True)
    create = commands.add_parser("write", help="create and check the files; needs the locked crates, but no build")
    create.add_argument("--all", action="store_true", help="write the files of all systems, not only of this one")
    create.add_argument("--output", type=Path, default=ROOT / "dist", help="folder, default: dist")
    compare = commands.add_parser("linked", help="compare the lists of libraries with the programs of this system")
    compare.add_argument("release", type=Path, help="folder with the programs built by package.py")
    arguments = parser.parse_args()
    system, _ = package.SYSTEMS.get((platform.system(), platform.machine()), (None, []))
    if system is None and not getattr(arguments, "all", False):
        sys.exit(f"No package for {platform.system()} {platform.machine()}")
    try:
        if arguments.command == "write":
            write(arguments.output, set(TARGETS) if arguments.all else {system})
        else:
            linked(system, arguments.release.resolve())
    except RuntimeError as error:
        sys.exit(str(error))


if __name__ == "__main__":
    main()
