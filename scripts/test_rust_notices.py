import importlib.util
import json
from pathlib import Path
import tempfile
import unittest

SPEC = importlib.util.spec_from_file_location("rust_notices", Path(__file__).with_name("rust-notices.py"))
notices = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(notices)


class RustNoticesTest(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.root = Path(directory.name)
        self.sources = self.root / "sources"
        self.sources.mkdir()

    def write(self, path, text="Text\n"):
        path = self.root / path
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text, encoding="utf-8")

    def package(self, name="demo", version="1.0.0", **values):
        self.write(f"{name}/Cargo.toml")
        return {"name": name, "version": version, "manifest_path": str(self.root / name / "Cargo.toml"),
                "license": "MIT", "source": notices.CRATES_IO, **values}

    def crate(self, package):
        return "".join(notices.crate_sections(package, self.sources))

    def std(self, components):
        self.write("sources/rust-std-1.2.3/components.json", json.dumps(components))
        return "".join(notices.std_sections("1.2.3", self.sources))

    def test_mpl_crates_name_the_source_code_of_their_version(self):
        self.write("demo/LICENSE")
        url = "https://static.crates.io/crates/demo/demo-1.0.0%2B7.crate"
        self.assertIn(url, self.crate(self.package(version="1.0.0+7", license="MPL-2.0")))
        self.assertIn(url, self.crate(self.package(version="1.0.0+7", license="MIT AND MPL-2.0")))
        self.assertNotIn("Quellcode", self.crate(self.package()))
        self.assertNotIn("Quellcode", self.crate(self.package(license=None)))

    def test_mpl_crate_from_another_place_is_rejected(self):
        self.write("demo/LICENSE")
        for source in (None, "git+https://example.org/demo"):
            with self.assertRaisesRegex(RuntimeError, "Fundort"):
                self.crate(self.package(license="MPL-2.0", source=source))

    def test_nested_licenses_are_included_with_their_path_but_code_is_not(self):
        for path in ("LICENSE", "src/tables/LICENSE-UNICODE", "src/copying.rs", "src/license.json"):
            self.write(f"demo/{path}", f"Inhalt {path}\n")
        text = self.crate(self.package())
        self.assertIn("--- LICENSE ---\nInhalt LICENSE\n", text)
        self.assertIn("--- src/tables/LICENSE-UNICODE ---\n", text)
        self.assertNotIn("copying.rs", text)
        self.assertNotIn("license.json", text)

    def test_crate_without_license_is_rejected(self):
        with self.assertRaisesRegex(RuntimeError, "Kein Lizenztext"):
            self.crate(self.package())
        self.write("sources/demo-1.0.0/LICENSE")
        self.assertIn("--- LICENSE ---", self.crate(self.package()))

    def test_reviewed_crate_needs_a_review_of_exactly_its_version(self):
        self.write("libsqlite3-sys/LICENSE")
        self.write("sources/libsqlite3-sys-1.0.0/NOTICE-SQLite.txt")
        self.assertIn("NOTICE-SQLite.txt", self.crate(self.package("libsqlite3-sys")))
        with self.assertRaisesRegex(RuntimeError, "fremden Code"):
            self.crate(self.package("libsqlite3-sys", "1.0.1"))
        self.write("sources/libsqlite3-sys-1.0.1/SOURCE.txt")
        with self.assertRaisesRegex(RuntimeError, "NOTICE-SQLite.txt"):
            self.crate(self.package("libsqlite3-sys", "1.0.1"))

    def test_empty_license_is_rejected(self):
        self.write("demo/LICENSE", " \n")
        with self.assertRaisesRegex(RuntimeError, "leer"):
            self.crate(self.package())

    def test_components_are_bound_to_crate_versions(self):
        self.write("data/tables/LICENSE")
        self.write("data/components.json", json.dumps([{
            "directory": "tables", "name": "Tabellen", "license": "MIT", "platforms": "Windows",
            "source": "https://example.org", "crates": ["demo 1.0.0"], "files": ["LICENSE"]}]))
        self.assertTrue(notices.component_sections(self.root / "data", ["demo 1.0.0", "other 1.0.0"]))
        for crates, changed in ((["demo 1.0.1"], "demo 1.0.0, demo 1.0.1"), ([], "demo 1.0.0"),
                                (["demo 1.0.0", "demo 1.0.1"], "demo 1.0.1")):
            with self.assertRaisesRegex(RuntimeError, f"Tabellen neu prüfen.*: {changed}$"):
                notices.component_sections(self.root / "data", crates)

    def test_parts_of_highs_that_are_not_built_are_left_out(self):
        self.write("highs-sys/HiGHS/extern/metis/LICENSE")
        for file in notices.REVIEWED_CRATES["highs-sys"]:
            self.write(f"sources/highs-sys-1.0.0/{file}")
        text = self.crate(self.package("highs-sys"))
        self.assertIn("LICENSE-HiGHS.txt", text)
        self.assertNotIn("metis", text)

    def test_notices_in_source_files_are_extracted_without_comment_signs(self):
        self.write("futures-channel/LICENSE")
        path = "futures-channel/src/mpsc/queue.rs"
        self.write(path, "//! Doku\n/* Copyright Dmitry Vyukov. All rights reserved.\n *\n *    1. Bedingung\n"
                         " * by Dmitry Vyukov. And\n * implied, of Dmitry Vyukov.\n */\nfn code() {}\n")
        text = self.crate(self.package("futures-channel"))
        self.assertTrue(text.endswith("--- Vermerk aus src/mpsc/queue.rs ---\nCopyright Dmitry Vyukov. All rights "
                                      "reserved.\n\n   1. Bedingung\nby Dmitry Vyukov. And\nimplied, of Dmitry Vyukov.\n"))
        self.write(path, "/* Copyright Dmitry Vyukov. All rights reserved. */\n")
        with self.assertRaisesRegex(RuntimeError, "SOURCE_NOTICES"):
            self.crate(self.package("futures-channel"))
        (self.root / path).unlink()
        with self.assertRaisesRegex(RuntimeError, "SOURCE_NOTICES"):
            self.crate(self.package("futures-channel"))

    def test_source_notices_apply_only_to_the_named_version(self):
        self.write("schemars/LICENSE")
        self.assertNotIn("Vermerk aus", self.crate(self.package("schemars", "0.8.22")))
        with self.assertRaisesRegex(RuntimeError, "SOURCE_NOTICES"):
            self.crate(self.package("schemars", "1.2.3"))

    def test_standard_library_lists_every_component(self):
        self.write("sources/rust-std-1.2.3/core/LICENSE-MIT", "Lizenztext\n")
        component = {"directory": "core", "name": "Kern 1.2.3", "license": "MIT",
                     "platforms": "Windows", "source": "https://example.org", "files": ["LICENSE-MIT"]}
        self.assertEqual(self.std([component]),
                         f"\n{'=' * 72}\nKern 1.2.3\nLizenzangabe: MIT\nEnthalten unter: Windows\n"
                         "Projekt: https://example.org\n\n--- LICENSE-MIT ---\nLizenztext\n")
        for files in (["LICENSE-MIT", "LICENSE-APACHE"], []):
            with self.assertRaisesRegex(RuntimeError, "Kern 1.2.3"):
                self.std([{**component, "files": files}])
        self.write("sources/rust-std-1.2.3/libm/LICENSE")
        with self.assertRaisesRegex(RuntimeError, "components.json"):
            self.std([component])

    def test_other_toolchain_needs_its_own_texts(self):
        self.write("rust-toolchain.toml", '[toolchain]\nchannel = "1.2.4"\n')
        version = notices.toolchain(self.root)
        self.assertEqual(version, "1.2.4")
        with self.assertRaisesRegex(RuntimeError, "Rust-Standardbibliothek 1.2.4 fehlen"):
            notices.std_sections(version, self.sources)
        self.write("rust-toolchain.toml", '[toolchain]\nchannel = "stable"\n')
        with self.assertRaisesRegex(RuntimeError, "genaue Version"):
            notices.toolchain(self.root)

    def test_committed_texts_fit_the_toolchain(self):
        text = "".join(notices.std_sections(notices.toolchain(notices.ROOT), notices.SOURCES))
        for name in ("Rust-Standardbibliothek", "compiler_builtins", "libm", "LLVM compiler-rt", "object"):
            self.assertIn(f"\n{name} ", text)


if __name__ == "__main__":
    unittest.main()
