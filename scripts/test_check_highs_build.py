import importlib.util
from pathlib import Path
import unittest

SPEC = importlib.util.spec_from_file_location("check_highs_build", Path(__file__).with_name("check-highs-build.py"))
check = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(check)


def group(name, *options):
    return (f"""<ItemDefinitionGroup Condition="'$(Configuration)|$(Platform)'=='{name}|x64'"><ClCompile>"""
            + "".join(f"<{key}>{value}</{key}>" for key, value in options) + "</ClCompile></ItemDefinitionGroup>")


def project(*groups):
    return f'<Project xmlns="{check.NAMESPACE["m"]}">{"".join(groups)}</Project>'


GOOD = (("Optimization", "MaxSpeed"), ("ExceptionHandling", "Sync"),
        ("PreprocessorDefinitions", "%(PreprocessorDefinitions);WIN32;NDEBUG"))


class HighsBuildTest(unittest.TestCase):
    def test_complete_release_options_pass(self):
        self.assertEqual(check.problems(project(group("Debug"), group("Release", *GOOD))), [])

    def test_missing_options_are_found_despite_another_optimized_configuration(self):
        for missing in range(3):
            options = [o for i, o in enumerate(GOOD) if i != missing]
            text = project(group("Release", *options), group("RelWithDebInfo", *GOOD))
            self.assertEqual(len(check.problems(text)), 1)

    def test_missing_release_configuration_is_found(self):
        self.assertTrue(check.problems(project(group("RelWithDebInfo", *GOOD))))


if __name__ == "__main__":
    unittest.main()
