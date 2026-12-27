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

    def test_linker_map_names_objects_of_static_libraries_once(self):
        text = (" 0001:00000000  a  0000000140001000 f  libcmt:chkstk.obj\r\n"
                " 0001:00000010  b  0000000140001010 f  libcmt:chkstk.obj\r\n"
                " 0001:00000020  c  0000000140001020 f i libucrt:strlen.obj\r\n"
                " 0001:00000030  d  0000000140001030 f  main.o\r\n")
        self.assertEqual(package.linked_objects(text), [("libcmt", 1), ("libucrt", 1)])
        with self.assertRaises(ValueError):
            package.linked_objects("")


if __name__ == "__main__":
    unittest.main()
