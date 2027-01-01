import contextlib
import copy
import io
import json
from pathlib import Path
import tempfile
import unittest
from unittest import mock

import json_schema
import mcpb
import package
import sbom

COMMIT, TIME = "0123456789abcdef0123456789abcdef01234567", "2027-01-01T12:00:00Z"


class CommittedStateTests(unittest.TestCase):
    """The real files of this commit for all systems; the locked crates have to be there."""

    @classmethod
    def setUpClass(cls):
        cls.locked = sbom.read_packages()
        cls.schema = json_schema.Schema(sbom.SCHEMA, "bom-1.7.schema.json")
        cls.boms = {system: sbom.generate(system, COMMIT, TIME, *cls.locked) for system in sbom.TARGETS}

    def users(self, system):
        return {(component["name"], component.get("version")):
                {entry["value"] for entry in component["properties"] if entry["name"] == "mittagsband:program"}
                for component in self.boms[system]["components"]}

    def names(self, system):
        return {name for name, _ in self.users(system)}

    def test_files_are_valid_and_name_version_and_commit(self):
        for system, bom in self.boms.items():
            with self.subTest(system):
                self.assertEqual(sbom.check(bom, self.schema), [])
                main = bom["metadata"]["component"]
                self.assertEqual(main["version"], mcpb.workspace_version())
                self.assertIn({"name": "mittagsband:commit", "value": COMMIT}, main["properties"])
                self.assertEqual(bom["metadata"]["timestamp"], TIME)

    def test_same_commit_gives_the_same_bytes_and_another_commit_another_number(self):
        again = sbom.generate("linux-x64", COMMIT, TIME, *self.locked)
        self.assertEqual(sbom.serialize(again), sbom.serialize(self.boms["linux-x64"]))
        numbers = {bom["serialNumber"] for bom in self.boms.values()}
        numbers.add(sbom.generate("linux-x64", COMMIT[::-1], TIME, *self.locked)["serialNumber"])
        self.assertEqual(len(numbers), 4)

    def test_nothing_about_the_machine_is_in_the_files(self):
        for system, bom in self.boms.items():
            text = sbom.serialize(bom).decode()
            for private in [str(sbom.ROOT), sbom.ROOT.as_posix(), str(Path.home()), Path.home().as_posix(), "file:"]:
                with self.subTest(system=system, private=private):
                    self.assertNotIn(private, text)

    def test_every_crate_has_checksum_origin_license_and_a_program(self):
        for bom in self.boms.values():
            crates = [component for component in bom["components"] if component["bom-ref"].startswith("pkg:cargo/")]
            self.assertGreater(len(crates), 100)
            for crate in crates:
                with self.subTest(crate["name"]):
                    self.assertRegex(crate["hashes"][0]["content"], "^[0-9a-f]{64}$")
                    self.assertNotIn("/", crate["licenses"][0]["expression"])
            for component in bom["components"]:
                with self.subTest(component["name"]):
                    self.assertTrue(any(entry["name"] == "mittagsband:program" for entry in component["properties"]))

    def test_programs_keep_their_own_features(self):
        """Resolved together, the CLI would get the schemas of the server."""
        for system in sbom.TARGETS:
            users = {name: programs for (name, _), programs in self.users(system).items()}
            self.assertEqual(users["schemars"], {sbom.MCP})
            self.assertEqual(users["rmcp"], {sbom.MCP})
            self.assertEqual(users["tauri"], {sbom.DESKTOP})
            self.assertEqual(users["mittagsband-core"], set(sbom.PROGRAMS))
            self.assertEqual(users["HiGHS"], set(sbom.PROGRAMS))

    def test_build_and_test_dependencies_and_macros_are_left_out(self):
        for system in sbom.TARGETS:
            self.assertFalse(self.names(system) & {"cc", "cmake", "bindgen", "tauri-build", "serde_derive", "syn",
                                                   "proc-macro2"})

    def test_systems_have_only_their_own_components(self):
        linux, windows, macos = (self.names(system) for system in ("linux-x64", "windows-x64", "macos-arm64"))
        for name, expected in [("WebView2-Loader", windows), ("libcmt.lib", windows), ("webkit2gtk-sys", linux),
                               ("glibc", linux), ("objc2", macos)]:
            for names in (linux, windows, macos):
                with self.subTest(name):
                    self.assertEqual(name in names, names is expected)
        # Rust reads debug information on Windows with a library of the system.
        self.assertIn("gimli", linux & macos)
        self.assertNotIn("gimli", windows)

    def test_embedded_components_are_those_of_the_license_review(self):
        review = (sbom.ROOT / "docs/Lizenzprüfung-HiGHS.md").read_text(encoding="utf-8")
        for system in sbom.TARGETS:
            users = self.users(system)
            versions = {name: version for name, version in users}
            for name in ("HiGHS", "SQLite", "Rust-Standardbibliothek"):
                with self.subTest(system=system, component=name):
                    self.assertIn(f"{name} {versions[name]}", review)
            for name in ("HiGHS", "IPX", "BASICLU", "cuPDLP-C", "pdqsort", "SQLite", "Rust-Standardbibliothek"):
                with self.subTest(system=system, component=name):
                    self.assertEqual(users[name, versions[name]], set(sbom.PROGRAMS))
        users = self.users("windows-x64")
        [loader] = [version for name, version in users if name == "WebView2-Loader"]
        self.assertIn(f"SDK [{loader}]", review)
        self.assertEqual(users["WebView2-Loader", loader], {sbom.DESKTOP})
        self.assertEqual(users["libucrt.lib", None], {sbom.CLI, sbom.MCP})
        self.assertEqual(users["Universal CRT", None], {sbom.DESKTOP})

    def test_missing_versions_and_libraries_of_the_system_are_marked(self):
        for system, bom in self.boms.items():
            for component in bom["components"]:
                gaps = [entry for entry in component["properties"] if entry["name"] == "mittagsband:gap"]
                with self.subTest(system=system, component=component["name"]):
                    self.assertEqual("version" not in component, bool(gaps))
                    self.assertEqual(component["bom-ref"].startswith("system:"), component.get("isExternal", False))
            self.assertTrue(any(component.get("isExternal") for component in bom["components"]))

    def test_programs_name_their_packages(self):
        version = mcpb.workspace_version()
        packages = {component["name"]: {entry["value"] for entry in component["properties"]
                                        if entry["name"] == "mittagsband:package"}
                    for component in self.boms["linux-x64"]["components"] if component["type"] == "application"}
        both = {f"Mittagsband-{version}-linux-x64.rpm", f"Mittagsband-{version}-linux-x64.deb"}
        self.assertEqual(packages, {sbom.CLI: both, sbom.DESKTOP: both,
                                    sbom.MCP: both | {f"Mittagsband-{version}-linux-x64.mcpb"}})

    def test_invalid_files_and_private_data_are_rejected(self):
        def broken(change):
            bom = copy.deepcopy(self.boms["macos-arm64"])
            change(bom)
            return "\n".join(sbom.check(bom, self.schema))

        self.assertIn("specVersion", broken(lambda bom: bom.update(specVersion=1.7)))
        self.assertIn("$.components[0].type", broken(lambda bom: bom["components"][0].update(type="crate")))
        self.assertIn("not unique", broken(lambda bom: bom["components"].append(dict(bom["components"][0], name="x"))))
        self.assertIn("unknown reference x", broken(lambda bom: bom["dependencies"][0]["dependsOn"].append("x")))
        self.assertIn("nothing uses: x", broken(lambda bom: bom["components"].append(
            {"type": "library", "name": "x", "bom-ref": "x"})))
        for text in ["/home/user/file", "C:/Users/user", "(d:/a)", "https://example.org/a?access_token=geheim", "siehe /Users/user", "file:///etc", "C:\\Users\\user", "~/planung",
                     "https://user:token@example.org/", "https://token@example.org/", "someone@example.org"]:
            with self.subTest(text):
                # The message must not repeat the text.
                self.assertEqual("$.components[0].description: local path or access data", broken(
                    lambda bom: bom["components"][0].update(description=text)))
        # Also if the same text violates the schema.
        self.assertEqual("$.metadata.supplier.url[0]: local path or access data", broken(
            lambda bom: bom["metadata"].update(supplier={"url": ["https://example.org/a b?token=geheim"]})))


class SbomTests(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.root = Path(directory.name)

    def write(self, path, text=""):
        path = self.root / path
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text, encoding="utf-8")

    def crate(self, name, version="1.0.0", builds=()):
        self.write(f"{name}-{version}/Cargo.toml")
        return {"name": name, "version": version, "manifest_path": str(self.root / f"{name}-{version}/Cargo.toml"),
                "dependencies": [{"name": build, "kind": "build"} for build in builds]}

    def test_tree_is_read_with_repeated_packages_and_paths(self):
        edges, features = sbom.parse_tree(
            "0|app v0.1.0 (/home/user/my app (1))|\n1|a v1.0.0|default,std\n2|b v2.0.0+x|\n1|c v3.0.0|\n"
            "2|a v1.0.0|default,std (*)\n2|b v2.0.0+x| (*)\n")
        a, b, c = ("a", "1.0.0"), ("b", "2.0.0+x"), ("c", "3.0.0")
        self.assertEqual(edges, {("app", "0.1.0"): {a, c}, a: {b}, b: set(), c: {a, b}})
        self.assertEqual(features[a], {"default", "std"})
        self.assertEqual(features[b], set())
        with self.assertRaisesRegex(RuntimeError, "cargo tree"):
            sbom.parse_tree("something else")

    def test_checksums_come_from_the_lock_file(self):
        digest = "a" * 64
        self.assertEqual(sbom.read_checksums(
            '[[package]]\nname = "own"\nversion = "1.0.0"\n\n[[package]]\nname = "a"\nversion = "2.0.0"\n'
            f'source = "registry+x"\nchecksum = "{digest}"\ndependencies = [\n "b",\n]\n'), {("a", "2.0.0"): digest})

    def test_old_license_notation_becomes_an_expression(self):
        for text, expected in [("MIT/Apache-2.0", "MIT OR Apache-2.0"), ("Apache-2.0 / MIT", "Apache-2.0 OR MIT"),
                               ("(MIT OR Apache-2.0) AND Unicode-3.0", "(MIT OR Apache-2.0) AND Unicode-3.0")]:
            self.assertEqual(sbom.license_choice(text), [{"expression": expected}])

    def test_new_native_code_needs_a_review(self):
        plain = self.crate("plain", builds=["autocfg"])
        sbom.check_native_code([plain, self.crate("wayland-backend", builds=["cc"])])
        with self.assertRaisesRegex(RuntimeError, "other 1.0.0 enthält nativen Code"):
            sbom.check_native_code([plain, self.crate("other", builds=["cc"])])
        self.write("plain-1.0.0/lib/x64/Foreign.LIB")
        with self.assertRaisesRegex(RuntimeError, "plain 1.0.0 enthält nativen Code"):
            sbom.check_native_code([plain])

    def test_new_version_of_a_reviewed_crate_needs_a_new_review(self):
        with mock.patch.object(sbom.notices, "SOURCES", self.root / "sources"):
            (self.root / "sources/highs-sys-1.0.0").mkdir(parents=True)
            sbom.check_native_code([self.crate("highs-sys", builds=["cmake"])])
            with self.assertRaisesRegex(RuntimeError, "highs-sys 1.0.1: eingebettete Bestandteile neu prüfen"):
                sbom.check_native_code([self.crate("highs-sys", "1.0.1", builds=["cmake"])])

    def highs(self, notices=sbom.HIGHS_NOTICES, features=("build",), **files):
        link = f"https://github.com/COPT-Public/cuPDLP-C/tree/{'a' * 40}"
        for path, text in {
            "THIRD_PARTY_NOTICES.md": "".join(f"## {name}\n\n * {link}\n" for name in sorted(notices)),
            "Version.txt": "HIGHS_MAJOR=2\nHIGHS_MINOR=3\nHIGHS_PATCH=4\n",
            "cmake/sources.cmake": "  ipm/ipx/a.cc\n  ipm/basiclu/b.c\n",
            "highs/ipm/ipx/lp_solver.cc": 'log("IPX version 1.5\\n");\n',
            "highs/pdlp/cupdlp/glbopts.h": '#define cupdlp_VERSION \\\n  ("1.2.0") /* text */\n', **files}.items():
            self.write(f"HiGHS/{path}", text)
        return sbom.highs(self.root, set(features), "highs-sys 9")

    def test_versions_of_highs_come_from_its_source_code(self):
        found = self.highs()
        self.assertEqual(found["version"], "2.3.4")
        self.assertEqual({part["name"]: part.get("version") for part in found["parts"]},
                         {"IPX": "1.5", "BASICLU": None, "cuPDLP-C": "1.2.0", "pdqsort": None})

    def test_other_parts_of_highs_are_noticed(self):
        with self.assertRaisesRegex(RuntimeError, r"\['New'\]"):
            self.highs(notices={*sbom.HIGHS_NOTICES, "New"})
        with self.assertRaisesRegex(RuntimeError, "hipo"):
            self.highs(features=["build", "hipo"])
        for path, text in [("Version.txt", ""), ("cmake/sources.cmake", "  ipm/ipx/a.cc\n"),
                           ("highs/ipm/ipx/lp_solver.cc", "")]:
            with self.subTest(path), self.assertRaisesRegex(RuntimeError, f"{path}: Angabe"):
                self.highs(**{path: text})

    def test_only_the_sqlite_of_the_crate_is_described(self):
        self.write("sqlite3/sqlite3.h", '#define SQLITE_VERSION        "3.99.1"\n')
        self.assertEqual(sbom.sqlite(self.root, {"bundled"}, "")["version"], "3.99.1")
        for features in [set(), {"bundled", "bundled-sqlcipher"}]:
            with self.assertRaisesRegex(RuntimeError, "mitgelieferte SQLite"):
                sbom.sqlite(self.root, features, "")

    def test_another_webview2_loader_is_noticed(self):
        directory = self.root / "webview2-com-sys-1.0.0"
        self.write("webview2-com-sys-1.0.0/x64/WebView2LoaderStatic.lib", "other")
        self.write("sources/webview2-com-sys-1.0.0/SOURCE.txt",
                   f"https://www.nuget.org/packages/Microsoft.Web.WebView2/1.2.3\n{'0' * 64}\n")
        with mock.patch.object(sbom.notices, "SOURCES", self.root / "sources"):
            with self.assertRaisesRegex(RuntimeError, "nicht mehr der geprüfte"):
                sbom.webview2(directory, set(), "")

    def test_linked_libraries_are_compared_in_both_directions(self):
        linux = {"libc.so.6", "libstdc++.so.6", "libgcc_s.so.1"}
        self.assertEqual(sbom.linked_errors("linux-x64", sbom.CLI, linux), [])
        self.assertEqual(sbom.linked_errors("linux-x64", sbom.CLI, linux | {"libssl.so.3"}),
                         ["mittagsband: libssl.so.3 fehlt in der SBOM"])
        self.assertEqual(sbom.linked_errors("linux-x64", sbom.CLI, linux - {"libgcc_s.so.1"}),
                         ["mittagsband verwendet libgcc_s.so.1 nicht"])
        # The libraries of the log of 2027-01-01.
        runtime = {"libcmt", "libcpmt", "libvcruntime", "libhighs_sys-3cb625e22c9fa38f"}
        self.assertEqual(sbom.linked_errors("windows-x64", sbom.MCP, runtime | {"libucrt"}), [])
        self.assertEqual(sbom.linked_errors("windows-x64", sbom.DESKTOP,
                                            runtime | {"libwebview2_com_sys-dd5c411b418be2e5"}), [])
        self.assertEqual(sbom.linked_errors("windows-x64", sbom.DESKTOP, runtime | {"libucrt"}),
                         ["mittagsband-desktop: libucrt fehlt in der SBOM"])
        macos = {"/usr/lib/libSystem.B.dylib", "/System/Library/Frameworks/WebKit.framework/Versions/A/WebKit"}
        self.assertEqual(sbom.linked_errors("macos-arm64", sbom.DESKTOP, macos), [])
        self.assertEqual(len(sbom.linked_errors("macos-arm64", sbom.DESKTOP, {"/opt/homebrew/lib/a.dylib"})), 1)
        self.assertEqual(sbom.linked_errors("macos-arm64", sbom.CLI, {"/usr/lib/libsqlite3.dylib"}),
                         ["mittagsband: /usr/lib/libsqlite3.dylib statt des eingebetteten SQLite"])

    def test_changed_checkout_is_rejected(self):
        with mock.patch.object(sbom, "output", return_value=" M Cargo.lock\n"):
            with self.assertRaisesRegex(RuntimeError, "zuerst committen:\n M Cargo.lock"):
                sbom.read_commit()

    def test_only_the_wanted_files_are_written_and_none_with_errors(self):
        bom = {"system": "x"}
        with (mock.patch.object(sbom, "read_commit", return_value=(COMMIT, TIME)),
              mock.patch.object(sbom, "read_packages", return_value=({}, {})),
              mock.patch.object(sbom, "generate", return_value=bom),
              mock.patch.object(sbom, "check", return_value=[]) as check,
              contextlib.redirect_stdout(io.StringIO()) as log):
            sbom.write(self.root / "dist", {"windows-x64"})
            [written] = (self.root / "dist").iterdir()
            self.assertEqual(written.name, f"Mittagsband-{mcpb.workspace_version()}-windows-x64.cdx.json")
            self.assertEqual(json.loads(written.read_text(encoding="utf-8")), bom)
            self.assertEqual(log.getvalue().count(".cdx.json"), 3)
            check.return_value = ["wrong"]
            with self.assertRaisesRegex(RuntimeError, "fehlerhaft:\nwrong"):
                sbom.write(self.root / "other", set(sbom.TARGETS))
            self.assertFalse((self.root / "other").exists())

    def test_systems_are_those_of_the_packages(self):
        self.assertEqual(set(sbom.TARGETS), {name for name, _ in package.SYSTEMS.values()})
        self.assertEqual(set(sbom.TARGETS), set(sbom.SYSTEM_LIBRARIES))


if __name__ == "__main__":
    unittest.main()
