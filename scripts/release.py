#!/usr/bin/env python3
"""Checks of the release workflow: the tag before the build, the complete set of files after it."""
import argparse
import hashlib
from pathlib import Path
import sys

import mcpb
import package
import sbom

SUMS = "SHA256SUMS"


def check_tag(tag, version):
    if tag != f"v{version}":
        raise ValueError(f"tag {tag} does not match version {version} in Cargo.toml, expected v{version}")


def expected_files(version):
    packages = {f"Mittagsband-{version}-{system}.{name}"
                for system, formats in package.SYSTEMS.values() for name in formats}
    return (packages | {f"Mittagsband-{version}-{system}.mcpb" for system, _ in mcpb.SYSTEMS.values()}
            | {sbom.file_name(version, system) for system in sbom.TARGETS})


def write_sums(folder, version):
    """Nothing may be missing, and nothing else may be published."""
    found, expected = {path.name for path in folder.iterdir()}, expected_files(version)
    if found != expected:
        raise ValueError(f"missing: {sorted(expected - found)}, unexpected: {sorted(found - expected)}")
    lines = [f"{hashlib.sha256((folder / name).read_bytes()).hexdigest()}  {name}\n" for name in sorted(found)]
    (folder / SUMS).write_text("".join(lines), encoding="utf-8", newline="\n")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="command", required=True)
    commands.add_parser("check-tag", help="compare the tag with the version in Cargo.toml").add_argument("tag")
    commands.add_parser("sums", help=f"check the files of all systems and write {SUMS}").add_argument("folder", type=Path)
    arguments = parser.parse_args()
    try:
        if arguments.command == "check-tag":
            check_tag(arguments.tag, mcpb.workspace_version())
        else:
            write_sums(arguments.folder, mcpb.workspace_version())
            print((arguments.folder / SUMS).read_text(encoding="utf-8"), end="")
    except ValueError as error:
        sys.exit(str(error))


if __name__ == "__main__":
    main()
