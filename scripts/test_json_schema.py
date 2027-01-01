import json
from pathlib import Path
import tempfile
import unittest

import json_schema


class JsonSchemaTests(unittest.TestCase):
    def schema(self, schema, **others):
        with tempfile.TemporaryDirectory() as name:
            for file, content in {"main": schema, **others}.items():
                (Path(name) / f"{file}.json").write_text(json.dumps(content))
            return json_schema.Schema(Path(name), "main.json")

    def test_every_keyword_accepts_and_rejects(self):
        for schema, valid, invalid in [
            ({"type": "integer"}, [1, 1.0, -2], [True, "1", 1.5, None]),
            ({"type": ["string", "null"]}, ["", None], [0, []]),
            ({"enum": ["a", 1]}, ["a", 1], ["b", True]),
            ({"const": False}, [False], [0, None]),
            ({"required": ["a"]}, [{"a": None}, "no object"], [{}, {"b": 1}]),
            ({"properties": {"a": {"type": "string"}}}, [{"a": ""}, {"b": 1}], [{"a": 1}]),
            ({"properties": {"a": {}}, "additionalProperties": False}, [{}, {"a": 1}], [{"b": 1}]),
            ({"properties": {"a": {}}, "additionalProperties": {"type": "null"}}, [{"a": 1, "b": None}], [{"b": 1}]),
            ({"items": {"type": "string"}}, [[], ["a"]], [["a", 1]]),
            ({"uniqueItems": True}, [[1, True, "1"]], [[{"a": 1, "b": 2}, {"b": 2, "a": 1}]]),
            ({"minItems": 1}, [[1]], [[]]),
            ({"minLength": 1, "maxLength": 2}, ["a", "ab"], ["", "abc"]),
            ({"minimum": 0, "maximum": 1}, [0, 0.5, 1], [-1, 1.1]),
            ({"pattern": "^a+$"}, ["aa"], ["b", "aa\n"]),
            ({"format": "date-time"}, ["2027-01-01T12:00:00Z", "2027-01-01T12:00:00.5+01:00"], ["2027-01-01"]),
            ({"format": "iri-reference"}, ["https://example.org/ä#b", "a/b"], ["a b", "C:\\a"]),
            ({"format": "uri"}, ["urn:a"], ["a/b"]),
            ({"allOf": [{"minimum": 1}, {"maximum": 2}]}, [1, 2], [0, 3]),
            ({"anyOf": [{"type": "null"}, {"minimum": 1}]}, [None, 1], [0]),
            ({"oneOf": [{"minimum": 1}, {"maximum": 2}]}, [0, 3], [1.5]),
            ({"not": {"required": ["a", "b"]}}, [{"a": 1}], [{"a": 1, "b": 1}]),
            ({"if": {"const": 1}, "then": False, "else": True}, [2], [1]),
        ]:
            checker = self.schema(schema)
            for value in valid:
                with self.subTest(schema=schema, valid=value):
                    self.assertEqual(checker.errors(value), [])
            for value in invalid:
                with self.subTest(schema=schema, invalid=value):
                    self.assertTrue(checker.errors(value))

    def test_references_lead_into_other_files_and_replace_their_neighbours(self):
        checker = self.schema({"properties": {"a": {"$ref": "other.json#/definitions/x", "type": "null"}}},
                              other={"definitions": {"x": {"$ref": "#/definitions/y"}, "y": {"type": "string"}}})
        self.assertEqual(checker.errors({"a": "text"}), [])
        self.assertEqual(checker.errors({"a": None}), ["$.a: not of type string"])

    def test_unknown_keywords_are_not_ignored(self):
        with self.assertRaisesRegex(NotImplementedError, "main.json: keyword contains"):
            self.schema({"contains": {}}).errors([])


if __name__ == "__main__":
    unittest.main()
