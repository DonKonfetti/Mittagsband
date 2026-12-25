#!/usr/bin/env python3
"""Check that Visual Studio builds the embedded HiGHS with the options from .cargo/msvc.cmake."""
from pathlib import Path
import sys
import xml.etree.ElementTree as ET

NAMESPACE = {"m": "http://schemas.microsoft.com/developer/msbuild/2003"}


def problems(project):
    """Only the release settings count: other configurations may be optimized, too."""
    groups = [g for g in ET.fromstring(project).findall("m:ItemDefinitionGroup", NAMESPACE)
              if "'Release|x64'" in g.get("Condition", "")]
    if len(groups) != 1:
        return [f"{len(groups)} release configurations"]

    def option(name):
        return (groups[0].findtext(f"m:ClCompile/m:{name}", "", NAMESPACE)).strip()

    found = [f"{name} is {option(name)!r} instead of {want!r}"
             for name, want in (("Optimization", "MaxSpeed"), ("ExceptionHandling", "Sync")) if option(name) != want]
    if "NDEBUG" not in option("PreprocessorDefinitions").split(";"):
        found.append("NDEBUG is not defined")
    return found


if __name__ == "__main__":
    projects = list(Path(sys.argv[1]).glob("build/highs-sys-*/out/build/**/highs.vcxproj"))
    if not projects:
        sys.exit("highs.vcxproj not found")
    for path in projects:
        if found := problems(path.read_bytes()):
            sys.exit(f"{path}: {'; '.join(found)}")
        print(f"{path}: release options are complete")
