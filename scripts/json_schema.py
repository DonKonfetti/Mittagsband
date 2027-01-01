"""Check JSON against the part of JSON Schema draft 7 that the official CycloneDX schema uses.

Python has no validator of its own, and the scripts need no further packages. An unknown keyword is an
error, so that a newer schema cannot be checked only in part without anyone noticing.
"""
import json
import re

ANNOTATIONS = {"$schema", "$id", "$comment", "title", "description", "default", "examples", "deprecated",
               "definitions", "meta:enum"}
TYPES = {"object": dict, "array": list, "string": str, "boolean": bool, "null": type(None)}
FORMATS = {
    "date": r"\d{4}-\d\d-\d\d",
    "date-time": r"\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d(\.\d+)?(Z|[+-]\d\d:\d\d)",
    "iri-reference": r"[^\s<>\"{}|\\^`]*",
    "uri": r"[A-Za-z][A-Za-z0-9+.-]*:[^\s<>\"{}|\\^`]*",
    "idn-email": r"[^\s@]+@[^\s@]+",
}


def has_type(value, name):
    if name in ("number", "integer"):
        return (isinstance(value, (int, float)) and not isinstance(value, bool)
                and (name == "number" or value == int(value)))
    return isinstance(value, TYPES[name])


def same(left, right):
    """Unlike in Python, true is not 1 in JSON."""
    return json.dumps(left, sort_keys=True) == json.dumps(right, sort_keys=True)


class Schema:
    def __init__(self, folder, name):
        self.files = {path.name: json.loads(path.read_text(encoding="utf-8")) for path in folder.glob("*.json")}
        self.name = name

    def errors(self, value):
        return list(self.check(value, self.files[self.name], self.name, "$"))

    def resolve(self, reference, file):
        name, _, pointer = reference.partition("#")
        file = name or file
        schema = self.files[file]
        for part in pointer.split("/")[1:]:
            schema = schema[part]
        return schema, file

    def valid(self, value, schema, file):
        return next(self.check(value, schema, file, ""), None) is None

    def check(self, value, schema, file, path):
        if isinstance(schema, bool):
            if not schema:
                yield f"{path}: not allowed"
            return
        if "$ref" in schema:
            # Draft 7 ignores everything next to a reference.
            target, file = self.resolve(schema["$ref"], file)
            yield from self.check(value, target, file, path)
            return
        for keyword, rule in schema.items():
            if keyword in ANNOTATIONS or keyword in ("then", "else"):
                continue
            method = getattr(self, f"check_{keyword}", None)
            if method is None:
                raise NotImplementedError(f"{file}: keyword {keyword}")
            yield from method(value, rule, schema, file, path)

    def check_type(self, value, rule, _schema, _file, path):
        if not any(has_type(value, name) for name in ([rule] if isinstance(rule, str) else rule)):
            yield f"{path}: not of type {rule}"

    def check_enum(self, value, rule, _schema, _file, path):
        if not any(same(value, allowed) for allowed in rule):
            yield f"{path}: {value!r} is not an allowed value"

    def check_const(self, value, rule, _schema, _file, path):
        if not same(value, rule):
            yield f"{path}: not {rule!r}"

    def check_required(self, value, rule, _schema, _file, path):
        if isinstance(value, dict):
            yield from (f"{path}: {name} is missing" for name in rule if name not in value)

    def check_properties(self, value, rule, _schema, file, path):
        if isinstance(value, dict):
            for name in rule.keys() & value.keys():
                yield from self.check(value[name], rule[name], file, f"{path}.{name}")

    def check_additionalProperties(self, value, rule, schema, file, path):
        if isinstance(value, dict):
            for name in value.keys() - schema.get("properties", {}).keys():
                yield from self.check(value[name], rule, file, f"{path}.{name}")

    def check_items(self, value, rule, _schema, file, path):
        if isinstance(value, list):
            # A list of schemas would mean something else in draft 7; CycloneDX does not use it.
            for index, item in enumerate(value):
                yield from self.check(item, rule, file, f"{path}[{index}]")

    def check_uniqueItems(self, value, rule, _schema, _file, path):
        if rule and isinstance(value, list):
            if len({json.dumps(item, sort_keys=True) for item in value}) != len(value):
                yield f"{path}: repeated entries"

    def check_minItems(self, value, rule, _schema, _file, path):
        if isinstance(value, list) and len(value) < rule:
            yield f"{path}: fewer than {rule} entries"

    def check_minLength(self, value, rule, _schema, _file, path):
        if isinstance(value, str) and len(value) < rule:
            yield f"{path}: shorter than {rule} characters"

    def check_maxLength(self, value, rule, _schema, _file, path):
        if isinstance(value, str) and len(value) > rule:
            yield f"{path}: longer than {rule} characters"

    def check_minimum(self, value, rule, _schema, _file, path):
        if has_type(value, "number") and value < rule:
            yield f"{path}: less than {rule}"

    def check_maximum(self, value, rule, _schema, _file, path):
        if has_type(value, "number") and value > rule:
            yield f"{path}: more than {rule}"

    def check_pattern(self, value, rule, _schema, _file, path):
        # In Python, $ would also match before a line break at the end.
        if isinstance(value, str) and not re.search(re.sub(r"\$$", r"\\Z", rule), value):
            yield f"{path}: {value!r} does not match {rule}"

    def check_format(self, value, rule, _schema, _file, path):
        if isinstance(value, str) and not re.fullmatch(FORMATS[rule], value):
            yield f"{path}: {value!r} is no {rule}"

    def check_allOf(self, value, rule, _schema, file, path):
        for schema in rule:
            yield from self.check(value, schema, file, path)

    def check_anyOf(self, value, rule, _schema, file, path):
        if not any(self.valid(value, schema, file) for schema in rule):
            yield f"{path}: matches no alternative"

    def check_oneOf(self, value, rule, _schema, file, path):
        matches = sum(self.valid(value, schema, file) for schema in rule)
        if matches != 1:
            yield f"{path}: matches {matches} alternatives instead of 1"

    def check_not(self, value, rule, _schema, file, path):
        if self.valid(value, rule, file):
            yield f"{path}: matches what is excluded"

    def check_if(self, value, rule, schema, file, path):
        yield from self.check(value, schema.get("then" if self.valid(value, rule, file) else "else", True), file, path)
