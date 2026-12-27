import importlib.util
import json
from pathlib import Path
import tempfile
import unittest
import zipfile

SPEC = importlib.util.spec_from_file_location("mcpb", Path(__file__).with_name("mcpb.py"))
mcpb = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(mcpb)


class ExtensionTest(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.package = Path(folder.name) / "test.mcpb"
        server = Path(folder.name) / "mittagsband-mcp.exe"
        server.write_bytes(b"program")
        mcpb.pack(server, "1.2.3", "win32", self.package)

    def test_contains_the_program_and_all_notices(self):
        with zipfile.ZipFile(self.package) as archive:
            self.assertEqual(archive.read("server/mittagsband-mcp.exe"), b"program")
            for name, source in mcpb.FILES.items():
                self.assertEqual(archive.read(name), source.read_bytes())
            modes = {info.filename: info.external_attr >> 16 & 0o777 for info in archive.infolist()}
        self.assertEqual(modes.pop("server/mittagsband-mcp.exe"), 0o755)
        self.assertEqual(set(modes.values()), {0o644})

    def test_manifest_starts_the_packed_program(self):
        with zipfile.ZipFile(self.package) as archive:
            manifest = json.loads(archive.read("manifest.json"))
            self.assertIn(manifest["server"]["entry_point"], archive.namelist())
        self.assertEqual((manifest["version"], manifest["compatibility"]["platforms"]), ("1.2.3", ["win32"]))
        self.assertIn("muss die Schule vorher klären", manifest["long_description"])
        self.assertEqual(mcpb.command("X", manifest), ["X/server/mittagsband-mcp.exe", "--data-dir="])
        self.assertEqual(mcpb.command("X", manifest, "C:\\Meine Planung")[1], "--data-dir=C:\\Meine Planung")


if __name__ == "__main__":
    unittest.main()
