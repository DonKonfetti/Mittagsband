#!/usr/bin/env python3
"""Pack a built MCP server with its license notices as extension for Claude Desktop (.mcpb) into dist/."""
import argparse
import json
import os
from pathlib import Path
import platform
import re
import subprocess
import sys
import tempfile
import zipfile

ROOT = Path(__file__).resolve().parent.parent
SYSTEMS = {("Linux", "x86_64"): ("linux-x64", "linux"),
           ("Windows", "AMD64"): ("windows-x64", "win32"),
           ("Darwin", "arm64"): ("macos-arm64", "darwin")}
FILES = {"icon.png": ROOT / "crates/mittagsband-desktop/icons/icon.png",
         "LICENSE": ROOT / "LICENSE",
         "rust-THIRD_PARTY_NOTICES.txt": ROOT / "licenses/rust-THIRD_PARTY_NOTICES.txt"}


def privacy():
    """The same text as in CLI and desktop."""
    source = (ROOT / "crates/mittagsband-core/src/agents.rs").read_text(encoding="utf-8")
    return re.search(r'pub const PRIVACY: &str = "([^"]+)";', source)[1]


def workspace_version():
    # tomllib needs Python 3.11, the scripts run with 3.10.
    return re.search(r'(?ms)^\[workspace\.package\]$.*?^version = "([^"]+)"$',
                     (ROOT / "Cargo.toml").read_text(encoding="utf-8"))[1]


def manifest(version, system, server):
    return {
        "manifest_version": "0.3",
        "name": "mittagsband",
        "display_name": "Mittagsband",
        "version": version,
        "description": "Kursplanung einer Schule auswerten, pflegen und verteilen",
        "long_description": f"Claude liest und ändert die Planung von Mittagsband auf diesem Rechner. {privacy()}",
        "author": {"name": "DonKonfetti", "url": "https://github.com/DonKonfetti"},
        "homepage": "https://github.com/DonKonfetti/Mittagsband",
        "icon": "icon.png",
        "license": "MIT",
        "server": {
            "type": "binary",
            "entry_point": server,
            # One argument: Claude Desktop replaces an empty value only inside a longer text.
            "mcp_config": {"command": "${__dirname}/" + server, "args": ["--data-dir=${user_config.data_dir}"], "env": {}},
        },
        "tools_generated": True,
        "compatibility": {"platforms": [system]},
        "user_config": {"data_dir": {
            "type": "directory",
            "title": "Ordner mit der Planung",
            "description": "Leer lassen für den üblichen Ordner „.mittagsband“ im Benutzerverzeichnis.",
            "required": False,
            "default": "",
        }},
    }


def pack(server, version, system, package):
    name = f"server/{server.name}"
    entries = {"manifest.json": json.dumps(manifest(version, system, name), ensure_ascii=False, indent=2).encode(),
               name: server.read_bytes(),
               **{target: source.read_bytes() for target, source in FILES.items()}}
    with zipfile.ZipFile(package, "w", zipfile.ZIP_DEFLATED, compresslevel=9) as archive:
        for target, content in entries.items():
            info = zipfile.ZipInfo(target)
            info.compress_type = zipfile.ZIP_DEFLATED
            info.create_system = 3  # Unix, also when packed on Windows: only then the mode counts.
            info.external_attr = (0o100755 if target == name else 0o100644) << 16
            archive.writestr(info, content)


def command(folder, content, chosen=""):
    """The command line Claude Desktop builds from the manifest."""
    config = content["server"]["mcp_config"]
    values = {"__dirname": str(folder), "user_config.data_dir": chosen}
    return [re.sub(r"\$\{([^}]+)\}", lambda match: values[match[1]], word)
            for word in [config["command"], *config["args"]]]


def verify(package, version):
    """Unpack the extension and start the server with and without a chosen folder."""
    request = {"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
        "protocolVersion": "2025-11-25", "capabilities": {}, "clientInfo": {"name": "mcpb", "version": "1"}}}
    with tempfile.TemporaryDirectory() as root:
        folder, home = Path(root) / "extension", Path(root) / "home"
        home.mkdir()
        with zipfile.ZipFile(package) as archive:
            archive.extractall(folder)
            for info in archive.infolist():
                (folder / info.filename).chmod(info.external_attr >> 16 & 0o777)
        content = json.loads((folder / "manifest.json").read_text(encoding="utf-8"))
        environment = {**os.environ, "HOME": str(home), "USERPROFILE": str(home)}
        for chosen in ["", str(home / "Meine Planung")]:
            answer = subprocess.run(command(folder, content, chosen), input=json.dumps(request) + "\n",
                                    stdout=subprocess.PIPE, encoding="utf-8", env=environment, timeout=60, check=True)
            info = json.loads(answer.stdout)["result"]["serverInfo"]
            if info["version"] != version:
                raise ValueError(f"server has version {info['version']}, not {version}")
        if created := list(home.iterdir()):
            raise ValueError(f"server created {created} without consent")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("server", type=Path, help="release build of mittagsband-mcp for this system")
    server = parser.parse_args().server
    names = SYSTEMS.get((platform.system(), platform.machine()))
    if names is None:
        sys.exit(f"No extension for {platform.system()} {platform.machine()}")
    version = workspace_version()
    package = ROOT / "dist" / f"Mittagsband-{version}-{names[0]}.mcpb"
    package.parent.mkdir(exist_ok=True)
    pack(server, version, names[1], package)
    verify(package, version)
    print(f"{package} ({package.stat().st_size / 1e6:.1f} MB)")


if __name__ == "__main__":
    main()
