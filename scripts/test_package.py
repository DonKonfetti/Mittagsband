import unittest

import package


class PackageTests(unittest.TestCase):
    def test_programs_of_different_versions_are_rejected(self):
        packages = [{"name": name, "version": "1.0.0"} for name in package.PROGRAMS]
        self.assertEqual(package.common_version(packages + [{"name": "other", "version": "2.0.0"}]), "1.0.0")
        packages[0]["version"] = "1.0.1"
        with self.assertRaisesRegex(ValueError, "different versions"):
            package.common_version(packages)

    def test_prereleases_sort_before_their_release(self):
        self.assertEqual(package.linux_version("1.2.3"), "1.2.3")
        self.assertEqual(package.linux_version("1.2.3-beta.1"), "1.2.3~beta.1")
        with self.assertRaisesRegex(ValueError, "only one hyphen"):
            package.linux_version("1.2.3-beta-1")

    def test_missing_library_dependencies_are_an_error(self):
        self.assertEqual(package.shared_library_dependencies("x\nshlibs:Depends=libc6 (>= 2.35), b\n"), "libc6 (>= 2.35), b")
        with self.assertRaises(ValueError):
            package.shared_library_dependencies("")


if __name__ == "__main__":
    unittest.main()
