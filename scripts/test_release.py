import hashlib
from pathlib import Path
import tempfile
import unittest

import release


class ReleaseTests(unittest.TestCase):
    def test_tag_must_be_exactly_the_version(self):
        release.check_tag("v1.2.3-rc.1", "1.2.3-rc.1")
        for tag in ["1.2.3", "v1.2", "v1.2.3-rc.1", "v1.2.30", "V1.2.3"]:
            with self.subTest(tag), self.assertRaisesRegex(ValueError, "expected v1.2.3"):
                release.check_tag(tag, "1.2.3")

    def test_release_has_a_package_an_extension_and_an_sbom_for_every_system(self):
        self.assertEqual(release.expected_files("1.2.3"), {
            "Mittagsband-1.2.3-linux-x64.rpm", "Mittagsband-1.2.3-linux-x64.deb", "Mittagsband-1.2.3-linux-x64.mcpb",
            "Mittagsband-1.2.3-windows-x64.zip", "Mittagsband-1.2.3-windows-x64.mcpb",
            "Mittagsband-1.2.3-macos-arm64.zip", "Mittagsband-1.2.3-macos-arm64.mcpb",
            "Mittagsband-1.2.3-linux-x64.cdx.json", "Mittagsband-1.2.3-windows-x64.cdx.json",
            "Mittagsband-1.2.3-macos-arm64.cdx.json"})

    def test_sums_cover_exactly_the_expected_files(self):
        with tempfile.TemporaryDirectory() as name:
            folder = Path(name)
            files = sorted(release.expected_files("1.2.3"))
            for file in files:
                (folder / file).write_text(file)
            release.write_sums(folder, "1.2.3")
            self.assertEqual((folder / release.SUMS).read_bytes().decode(), "".join(
                f"{hashlib.sha256(file.encode()).hexdigest()}  {file}\n" for file in files))

    def test_missing_foreign_and_outdated_files_are_rejected(self):
        with tempfile.TemporaryDirectory() as name:
            folder = Path(name)
            for file in release.expected_files("1.2.3"):
                (folder / file).touch()
            with self.assertRaisesRegex(ValueError, "missing: .*1.2.4.*unexpected: .*1.2.3"):
                release.write_sums(folder, "1.2.4")
            (folder / "other.txt").touch()
            with self.assertRaisesRegex(ValueError, r"missing: \[\], unexpected: \['other.txt'\]"):
                release.write_sums(folder, "1.2.3")
            (folder / "other.txt").unlink()
            for file in ["Mittagsband-1.2.3-windows-x64.mcpb", "Mittagsband-1.2.3-macos-arm64.cdx.json"]:
                (folder / file).unlink()
                with self.subTest(file), self.assertRaisesRegex(ValueError, f"missing: .*{file}"):
                    release.write_sums(folder, "1.2.3")
                (folder / file).touch()
            self.assertFalse((folder / release.SUMS).exists())


if __name__ == "__main__":
    unittest.main()
