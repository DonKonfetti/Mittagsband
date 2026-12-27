#!/usr/bin/env python3
"""Build the programs and pack them with their license notices into dist/, one package per system."""
import argparse
from collections import Counter
import json
import os
from pathlib import Path
import platform
import re
import shutil
import subprocess
import sys
import zipfile

ROOT = Path(__file__).resolve().parent.parent
DESKTOP = ROOT / "crates/mittagsband-desktop"
PACKAGING = ROOT / "packaging"
# Crate and program. Each one is a separate build: together, Cargo would also build the CLI with
# the features of the server.
PROGRAMS = {"mittagsband-cli": "mittagsband", "mittagsband-mcp": "mittagsband-mcp",
            "mittagsband-desktop": "mittagsband-desktop"}
NOTICES = [ROOT / "LICENSE", ROOT / "licenses/rust-THIRD_PARTY_NOTICES.txt"]
SYSTEMS = {("Linux", "x86_64"): ("linux-x64", ["rpm", "deb"]),
           ("Windows", "AMD64"): ("windows-x64", ["zip"]),
           ("Darwin", "arm64"): ("macos-arm64", ["zip"])}


def run(*command, **options):
    print("+", *command, flush=True)
    return subprocess.run([str(part) for part in command], check=True, **options)


def output(*command, **options):
    return run(*command, stdout=subprocess.PIPE, text=True, encoding="utf-8", **options).stdout


def common_version(packages):
    """All programs share the database, so a package must not mix versions."""
    versions = {package["version"] for package in packages if package["name"] in PROGRAMS}
    if len(versions) != 1:
        raise ValueError(f"programs have different versions: {sorted(versions)}")
    return versions.pop()


def linux_version(version):
    """rpm and dpkg sort 1.0.0~rc.1 before 1.0.0; the hyphen separates their release number."""
    if version.count("-") > 1:
        raise ValueError(f"{version}: Linux packages allow only one hyphen, before the prerelease")
    return version.replace("-", "~")


def shared_library_dependencies(text):
    for line in text.splitlines():
        if line.startswith("shlibs:Depends="):
            return line.partition("=")[2]
    raise ValueError("dpkg-shlibdeps found no dependencies")


def linked_objects(text):
    """Static libraries in a linker map and how many of their objects the program contains."""
    objects = set(re.findall(r"\s([^\s:]+):([^\s:]+\.obj)\s*$", text, re.MULTILINE | re.IGNORECASE))
    if not objects:
        raise ValueError("the linker map names no libraries")
    return sorted(Counter(library for library, _ in objects).items())


def build(target):
    environment = dict(os.environ)
    if sys.platform == "darwin":
        # Also for HiGHS and SQLite, which otherwise require the system of the build machine.
        config = json.loads((DESKTOP / "tauri.conf.json").read_text(encoding="utf-8"))
        environment["MACOSX_DEPLOYMENT_TARGET"] = config["bundle"]["macOS"]["minimumSystemVersion"]
    programs = []
    for crate, name in PROGRAMS.items():
        command = ["cargo", "build", "--release", "--locked", "-p", crate]
        if sys.platform == "win32":
            # Record what the license review needs: VERBOSE names the versions of SDK and compiler,
            # the map lists what the linker takes from Microsoft's static libraries.
            # They stay next to the programs, because Cargo does not link an unchanged program again.
            maps = target / "release/maps"
            maps.mkdir(parents=True, exist_ok=True)
            command[1] = "rustc"
            command += ["--bin", name, "--", "-C", f"link-arg=/MAP:{maps / name}.map",
                        "-C", "link-arg=/VERBOSE:LIB", "-W", "linker-messages"]
        run(*command, cwd=ROOT, env=environment)
        if sys.platform == "win32":
            found = linked_objects((maps / f"{name}.map").read_text(encoding="utf-8", errors="replace"))
            print(f"{name}: linked objects:", *(f"{library}={count}" for library, count in found))
            name += ".exe"
        programs.append(target / "release" / name)
    return programs


def fresh(directory):
    shutil.rmtree(directory, ignore_errors=True)
    directory.mkdir(parents=True)
    return directory


def install(source, target, mode=0o644):
    target.parent.mkdir(parents=True, exist_ok=True)
    shutil.copyfile(source, target)
    target.chmod(mode)


def stage_linux(programs, root):
    for program in programs:
        install(program, root / "usr/bin" / program.name, 0o755)
    install(PACKAGING / "mittagsband-desktop.desktop", root / "usr/share/applications/mittagsband-desktop.desktop")
    install(DESKTOP / "icons/icon.png", root / "usr/share/icons/hicolor/256x256/apps/mittagsband-desktop.png")
    # Not below /usr/share/doc: minimal systems leave that directory out.
    for notice in NOTICES:
        install(notice, root / "usr/share/licenses/mittagsband" / notice.name)
    for directory in [root, *(path for path in root.rglob("*") if path.is_dir())]:
        directory.chmod(0o755)


def rpm(programs, version, work, package):
    stage_linux(programs, work / "root")
    run("rpmbuild", "-bb", "--target", "x86_64", "--define", f"_topdir {work / 'rpmbuild'}",
        "--define", f"staged {work / 'root'}", "--define", f"package_version {linux_version(version)}",
        PACKAGING / "mittagsband.spec")
    [built] = (work / "rpmbuild/RPMS/x86_64").glob("*.rpm")
    shutil.copyfile(built, package)


def deb(programs, version, work, package):
    root = work / "root"
    stage_linux(programs, root)
    # dpkg-shlibdeps insists on a source tree.
    (work / "debian").mkdir()
    (work / "debian/control").write_text("Source: mittagsband\n\nPackage: mittagsband\nArchitecture: amd64\n")
    libraries = shared_library_dependencies(
        output("dpkg-shlibdeps", "-O", *(root / "usr/bin" / program.name for program in programs), cwd=work))
    copyright_file = root / "usr/share/doc/mittagsband/copyright"
    install(ROOT / "LICENSE", copyright_file)
    with copyright_file.open("a", encoding="utf-8", newline="\n") as file:
        file.write("\nDrittanbieter-Hinweise: /usr/share/licenses/mittagsband/rust-THIRD_PARTY_NOTICES.txt\n")
    for directory in (root / "usr/share/doc", copyright_file.parent):
        directory.chmod(0o755)
    size = sum(path.stat().st_size for path in root.rglob("*") if path.is_file())
    control = root / "DEBIAN/control"
    control.parent.mkdir()
    control.parent.chmod(0o755)
    control.write_text(f"""\
Package: mittagsband
Version: {linux_version(version)}
Architecture: amd64
Maintainer: DonKonfetti <https://github.com/DonKonfetti/Mittagsband>
Homepage: https://github.com/DonKonfetti/Mittagsband
Section: education
Priority: optional
Installed-Size: {size // 1024}
Depends: {libraries}
Recommends: xdg-desktop-portal | zenity
Description: Lokale Kursplanung für Schulen
 Mittagsband verteilt Schüler auf Kurse und berücksichtigt Wünsche, Plätze,
 Teilnahmebedingungen und frühere Verteilungen. Das Paket enthält die
 Desktop-Oberfläche, die CLI und den MCP-Server für KI-Agenten.
""", encoding="utf-8", newline="\n")
    control.chmod(0o644)
    run("dpkg-deb", "--root-owner-group", "-Zxz", "--build", root, package)


def windows_zip(programs, _version, _work, package):
    with zipfile.ZipFile(package, "w", zipfile.ZIP_DEFLATED, compresslevel=9) as archive:
        for path in [*programs, *NOTICES]:
            archive.write(path, f"{package.stem}/{path.name}")


def macos_zip(programs, _version, work, package):
    host = "aarch64-apple-darwin"
    # The bundler expects additional programs with the target in their name and removes it again.
    # It signs them before the app.
    for program in programs[:2]:
        install(program, work / f"{program.name}-{host}", 0o755)
    config = {"bundle": {"externalBin": [str(work / program.name) for program in programs[:2]],
                         "resources": {str(notice): notice.name for notice in NOTICES}}}
    (work / "bundle.json").write_text(json.dumps(config), encoding="utf-8")
    run("cargo", "tauri", "bundle", "--bundles", "app", "--config", work / "bundle.json", cwd=DESKTOP)
    folder = fresh(work / package.stem)
    run("ditto", programs[0].parent / "bundle/macos/Mittagsband.app", folder / "Mittagsband.app")
    for notice in NOTICES:
        install(notice, folder / notice.name)
    # Without extended attributes: other programs unpack them as files, which breaks the signature.
    run("ditto", "-c", "-k", "--norsrc", "--noextattr", "--noacl", "--keepParent", folder, package)


def main():
    system, formats = SYSTEMS.get((platform.system(), platform.machine()), (None, []))
    if system is None:
        sys.exit(f"No package for {platform.system()} {platform.machine()}")
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("formats", nargs="*", metavar="format",
                        help=f"{' or '.join(formats)}; default: all of this system")
    chosen = parser.parse_args().formats or formats
    if unknown := set(chosen) - set(formats):
        parser.error(f"not available on this system: {', '.join(sorted(unknown))}")
    tools = {"rpm": ["rpmbuild"], "deb": ["dpkg-deb", "dpkg-shlibdeps"]}
    if missing := [tool for name in chosen for tool in tools.get(name, []) if not shutil.which(tool)]:
        parser.error(f"not installed: {', '.join(missing)}")

    metadata = json.loads(output("cargo", "metadata", "--no-deps", "--locked", "--format-version", "1", cwd=ROOT))
    version, target = common_version(metadata["packages"]), Path(metadata["target_directory"])
    if "rpm" in chosen and re.search(r"\s", str(target)):
        parser.error(f"rpmbuild cannot handle the spaces in {target}; choose another folder with CARGO_TARGET_DIR")
    work, dist = fresh(target / "package"), ROOT / "dist"
    dist.mkdir(exist_ok=True)
    programs = build(target)
    pack = {"rpm": rpm, "deb": deb, "zip": windows_zip if sys.platform == "win32" else macos_zip}
    for name in chosen:
        package = dist / f"Mittagsband-{version}-{system}.{name}"
        package.unlink(missing_ok=True)
        pack[name](programs, version, fresh(work / name), package)
        print(f"{package} ({package.stat().st_size / 1e6:.1f} MB)")


if __name__ == "__main__":
    main()
