import contextlib
import io
import json
import tempfile
import unittest
from pathlib import Path
from unittest import mock

import coverage_summary

ROOT = "/work/Mittagsband"


def file(name, lines, functions=(1, 1), regions=(1, 1)):
    values = zip(coverage_summary.KINDS, (lines, functions, regions))
    return {"filename": name, "summary": {kind: {"covered": covered, "count": count, "percent": 0.0}
                                          for kind, (covered, count) in values}}


def report(*files):
    totals = {kind: {key: sum(entry["summary"][kind][key] for entry in files) for key in ("covered", "count")}
              for kind in coverage_summary.KINDS}
    return {"type": "llvm.coverage.json.export", "data": [{"files": list(files), "totals": totals}]}


class CoverageTest(unittest.TestCase):
    def setUp(self):
        self.report = report(
            file(f"{ROOT}/crates/core/src/lib.rs", (8, 10), (1, 2), (3, 4)),
            file(f"{ROOT}/crates/core/src/store/mod.rs", (0, 20), (0, 3), (0, 6)),
            file(f"{ROOT}/crates/cli/src/main.rs", (5, 5)),
        )

    def test_adds_up_files_instead_of_averaging_percentages(self):
        crates, total = coverage_summary.collect(self.report, ROOT, ["core", "cli"])
        self.assertEqual(crates, {
            "cli": {"lines": (5, 5), "functions": (1, 1), "regions": (1, 1)},
            "core": {"lines": (8, 30), "functions": (1, 5), "regions": (3, 10)},
        })
        self.assertEqual(total, {"lines": (13, 35), "functions": (2, 6), "regions": (4, 11)})

    def test_rejects_files_outside_the_crates(self):
        for name in (f"{ROOT}/target/debug/build/generated.rs", f"{ROOT}/crates/lib.rs",
                     f"{ROOT}/crates/other/src/lib.rs", "/elsewhere/crates/core/src/lib.rs"):
            with self.subTest(name), self.assertRaises(ValueError):
                files = [*self.report["data"][0]["files"], file(name, (1, 1))]
                coverage_summary.collect(report(*files), ROOT, ["core", "cli"])

    def test_rejects_a_crate_without_coverage(self):
        with self.assertRaisesRegex(ValueError, "desktop, mcp"):
            coverage_summary.collect(self.report, ROOT, ["core", "cli", "mcp", "desktop"])

    def test_rejects_totals_that_do_not_match_the_files(self):
        self.report["data"][0]["totals"]["lines"]["count"] += 1
        with self.assertRaisesRegex(ValueError, "add up"):
            coverage_summary.collect(self.report, ROOT, ["core", "cli"])

    def test_rounds_down_and_shows_counts(self):
        self.assertEqual(coverage_summary.share(1999, 2000), "99,9 % (1999 / 2000)")
        self.assertEqual(coverage_summary.share(2000, 2000), "100,0 % (2000 / 2000)")
        self.assertEqual(coverage_summary.share(0, 3), "0,0 % (0 / 3)")
        self.assertEqual(coverage_summary.share(0, 0), "–")

    def run_main(self, content):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder).resolve()
            for name in ("core", "cli"):
                (root / "crates" / name).mkdir(parents=True)
                (root / "crates" / name / "Cargo.toml").touch()
            for entry in content["data"][0]["files"]:
                entry["filename"] = entry["filename"].replace(ROOT, root.as_posix())
            summary = root / "summary.json"
            summary.write_text(json.dumps(content), encoding="utf-8")
            output = io.TextIOWrapper(io.BytesIO(), encoding="ascii")
            with (mock.patch.object(coverage_summary, "ROOT", root),
                  mock.patch("sys.argv", ["coverage_summary.py", str(summary)]),
                  contextlib.redirect_stdout(output)):
                coverage_summary.main()
            output.flush()
            return output.buffer.getvalue().decode("utf-8").replace("\r\n", "\n")

    def test_writes_a_table_for_the_job_summary(self):
        self.assertIn("""
| Crate | Zeilen | Funktionen | Regionen |
| --- | ---: | ---: | ---: |
| `cli` | 100,0 % (5 / 5) | 100,0 % (1 / 1) | 100,0 % (1 / 1) |
| `core` | 26,6 % (8 / 30) | 20,0 % (1 / 5) | 30,0 % (3 / 10) |
| **Gesamt** | 37,1 % (13 / 35) | 33,3 % (2 / 6) | 36,3 % (4 / 11) |
""", self.run_main(self.report))

    def test_ends_with_an_error_for_an_unexpected_report(self):
        self.report["data"][0]["files"].pop()
        with self.assertRaisesRegex(SystemExit, "no coverage for cli"):
            self.run_main(self.report)


if __name__ == "__main__":
    unittest.main()
