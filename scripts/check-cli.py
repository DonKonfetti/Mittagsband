#!/usr/bin/env python3
"""Exercise standalone CLI imports, SQLite and exact backup roundtrips offline."""
import argparse
from contextlib import closing
import json
from pathlib import Path
import sqlite3
import subprocess
import tempfile

from acceptance import ROOT, Runner, Oracle, fixture, require, same_data, decode_json, write_json


def document(data):
    # Preserve number spelling and distinguish numeric tokens from JSON strings.
    return json.loads(data, parse_int=lambda x: ("number", x), parse_float=lambda x: ("number", x))


def tables(path):
    with closing(sqlite3.connect(path)) as db:
        names = db.execute("SELECT name,sql FROM sqlite_schema WHERE type='table' ORDER BY name").fetchall()
        return [(name, sql, sorted(db.execute(f'SELECT * FROM "{name}"').fetchall(), key=repr)) for name, sql in names]


def check_schema(path):
    with closing(sqlite3.connect(path)) as db:
        require(db.execute("SELECT version FROM schema_migrations").fetchall() == [(1,)], "schema version")
        require(not db.execute("PRAGMA foreign_key_check").fetchall(), "foreign key integrity")
        columns = {row[1] for row in db.execute("PRAGMA table_info(students)")}
        require({"first_name", "last_name"}.issubset(columns) and "name" not in columns, "separate student names")
        require(not db.execute("SELECT 1 FROM student_years WHERE typeof(status)!='integer' OR status NOT IN(1,2,3)").fetchall(), "numeric status codes")


def impossible(bottleneck):
    offers = [("a", [{"max_participants": {"value": 1}}])]
    if bottleneck:
        offers.append(("b", [{"max_participants": {"value": 10}}, {"attribute": {"attribute": "haus", "value": 2}}]))
    return {"schema_version": 1,
            "school_years": [{"start_year": 2025}],
            "periods": [{"id": "p", "start_year": 2025, "name": "Negativ", "start": "2026-01-01", "end": "2026-06-30", "max_wishes": 1, "scores": ["1"]}],
            "days": [{"id": "d", "period_id": "p", "weekday": 2}],
            "students": [{"id": f"s{i}", "first_name": "Synthetisch", "last_name": str(i), "gender": "female"} for i in range(2)],
            "student_years": [{"start_year": 2025, "student_id": f"s{i}", "grade": 6, "status": "active", "attributes": {"haus": 1}} for i in range(2)],
            "participations": [{"period_id": "p", "student_id": f"s{i}"} for i in range(2)],
            "courses": [{"id": "c", "name": "Kurs"}],
            "offers": [{"id": oid, "day_id": "d", "course_id": "c"} for oid, _ in offers],
            "restrictions": [{"offer_id": oid, "condition": condition} for oid, conditions in offers for condition in conditions]}


def check_workflow(r, root):
    directory = root / "workflow"
    r.init(directory)
    source = ROOT / "examples/planning.json"
    imported = r.command(directory, "import", "--input", str(source), "--strict")
    require("Teilnehmerliste" not in imported.stderr, "initial import notice noise")
    def plan(*args):
        output = r.command(directory, *args, "--dry-run=true")
        require("\x1b" not in output.stdout, "decorated plan")
        return json.loads(output.stdout)
    def apply(value, yes=True, success=True):
        path = root / "workflow-plan.json"
        write_json(path, value)
        return r.command(directory, "apply", "--input", str(path), *(["--yes"] if yes else []), "--json", success=success)
    year = plan("school-year", "create", "--year", "2027", "--copy-previous")
    before = r.export(directory)
    apply(year, yes=False, success=False)
    r.unchanged(directory, before)
    apply(year)
    require({y["start_year"]: y["home_group"] for y in r.export(directory)["student_years"]} == {2026: "Koalas", 2027: "Koalas"}, "home group not carried over")
    apply(year, success=False)
    period = plan("period", "create", "--year", "2027", "--name", "Neu", "--start", "2027-09-01", "--end", "2027-12-01", "--source", "p1")
    result = json.loads(apply(period).stdout)
    pid = result["created_periods"][0]
    require(pid in {p["id"] for p in period["plan"]["target"]["input"]["periods"]}, "plan IDs changed")
    r.command(directory, "analyze", "--period", pid, "--json")
    for action in ("remove", "add"):
        r.command(directory, "participant", action, "--period", pid, "--student", "s1", "--yes")
    unresolved = ("period", "create", "--year", "2027", "--name", "Andere Tage", "--start", "2028-01-01", "--end", "2028-03-01", "--source", "p1", "--days", "4")
    r.command(directory, *unresolved, "--dry-run", success=False)
    offers = root / "offers.json"
    write_json(offers, [{"source_offer_id":"o1", "weekday":4}])
    reassigned = json.loads(apply(plan(*unresolved, "--offers", str(offers))).stdout)["created_periods"][0]
    r.command(directory, "period", "delete", "--period", reassigned, "--yes")
    replacement = root / "replacement.json"
    r.command(directory, "export", "--input-only", "--output", str(replacement))
    r.command(directory, "replace-input", "--input", str(replacement), "--yes", success=False)
    replacement_plan = plan("replace-input", "--input", str(replacement))
    apply(replacement_plan)
    invalid = json.loads(replacement.read_text())
    invalid["wishes"].append({"student_id":"s1", "day_id":"d1", "offer_id":"absent", "priority":2})
    write_json(replacement, invalid)
    r.command(directory, "replace-input", "--input", str(replacement), "--dry-run", success=False)
    manipulated = replacement_plan
    manipulated["plan"]["target"]["input"] = invalid
    apply(manipulated, success=False)
    saved = root / "workflow-backup.json"
    r.command(directory, "export", "--output", str(saved))
    restore = plan("restore", "--input", str(saved))
    require(restore["effects"]["replacement"] and "allocation_runs" in restore["effects"]["before"], "restore effects missing")
    r.command(directory, "period", "delete", "--period", pid, "--yes")
    apply(restore, success=False)
    r.command(directory, "school-year", "delete", "--year", "2027", "--yes")
    apply(plan("restore", "--input", str(saved)))
    for command, path in (("import", saved), ("restore", source)):
        r.command(directory, command, "--input", str(path), "--yes", success=False)
    for value in ({"schema_version":2}, {"schema_version":1,"unknown":True}):
        write_json(replacement, value)
        r.command(directory, "import", "--input", str(replacement), "--yes", success=False)
    # A field the file does not mention keeps its value; losing one needs confirmation.
    before = r.export(directory)
    named = {k: v for k, v in before["students"][0].items() if k != "attributes"}
    write_json(replacement, {"schema_version":1,"students":[{**named, "first_name":"Neu"}]})
    r.command(directory, "import", "--input", str(replacement), "--strict")
    before["students"][0]["first_name"] = "Neu"
    require(before["students"][0]["attributes"] and same_data(before, r.export(directory)), "unmentioned attributes changed")
    write_json(replacement, {"schema_version":1,"students":[{**named, "attributes":{}}]})
    r.command(directory, "import", "--input", str(replacement), "--strict", success=False)
    r.unchanged(directory, before)
    write_json(replacement, {"schema_version":1,"restrictions":[{"offer_id":"o1","condition":{"genders":{"value":["male"]}}}]})
    before = r.export(directory)
    r.command(directory, "import", "--input", str(replacement), "--strict", success=False)
    r.command(directory, "import", "--input", str(replacement), success=False)
    r.unchanged(directory, before)
    r.command(directory, "import", "--input", str(replacement), "--yes")
    require(not any(w["day_id"] == "d1" for w in r.export(directory)["wishes"]), "invalid existing wish not removed")


def check(binary):
    with tempfile.TemporaryDirectory(prefix="mittagsband-cli-") as temporary:
        root = Path(temporary)
        r = Runner(binary, root / "missing-solver", root)
        check_workflow(r, root)
        inputs = [ROOT / "examples/two-periods.json", *sorted((ROOT / "examples/evaluation").glob("[0-9]*.json"))]
        for n in (300, 500):
            data = fixture(n)
            directory = root / f"cohort-{n}"
            r.init(directory)
            r.import_data(directory, data)
            data["wishes"] = Oracle(data, "previous").wishes() + Oracle(data, "current").wishes()
            require(same_data(data, r.export(directory)), f"cohort {n} expected input")
            path = root / f"cohort-{n}.json"
            write_json(path, data)
            inputs.append(path)
        original = (ROOT / "examples/two-periods.json").read_text(encoding="utf-8")
        for label, value in (("numeric", '[5e0,5E+00,-0,0.123456789012345678901234567890,9007199254740993]'),
                             ("deep", '{"nested":'*300+'"Synthetisch"'+'}'*300)):
            data = decode_json(original)
            data["input"]["students"][0].setdefault("attributes", {})["exact_test"] = "RAW_TOKEN"
            path = root / f"{label}.json"
            write_json(path, data)
            path.write_text(path.read_text(encoding="utf-8").replace('"RAW_TOKEN"', value), encoding="utf-8")
            inputs.append(path)
        for i, path in enumerate(inputs):
            a, b = root / f"a{i}", root / f"b{i}"
            r.init(a)
            is_backup = "input" in decode_json(path.read_text(encoding="utf-8"))
            r.command(a, "restore" if is_backup else "import", "--input", str(path), "--yes")
            check_schema(a / "mittagsband.sqlite")
            first = r.command(a, "export", "--output", "-").stdout
            saved_backup = root / f"backup-{i}.json"
            saved_backup.write_text(first, encoding="utf-8")
            r.init(b)
            r.command(b, "restore", "--input", str(saved_backup), "--yes")
            second = r.command(b, "export", "--output", "-").stdout
            require(document(first) == document(second), f"exact roundtrip {path.name}")
            require(tables(a / "mittagsband.sqlite") == tables(b / "mittagsband.sqlite"), f"SQLite roundtrip {path.name}")
            if path.stem in ("numeric", "deep"):
                before = document(path.read_text(encoding="utf-8"))["input"]["students"][0]["attributes"]["exact_test"]
                after = document(first)["input"]["students"][0]["attributes"]["exact_test"]
                require(before == after, "attribute representation changed")
            for period in json.loads(first)["input"]["periods"]:
                for command in ("analyze", "results"):
                    # Both valid and infeasible/unallocated reports must be stable.
                    args = (command, "--period", period["id"], "--json")
                    def execute(directory):
                        return subprocess.run([str(binary), "--data-dir", str(directory), *args], capture_output=True, timeout=30, env=r.env)
                    x, y = execute(a), execute(b)
                    require(x.returncode == y.returncode and bool(x.stdout) == bool(y.stdout), "report status roundtrip")
                    if x.stdout:
                        require(document(x.stdout) == document(y.stdout), "report roundtrip")
            require(not (a / "solvers").exists() and not (b / "solvers").exists(), "unexpected solver cache")
        for bottleneck in (False, True):
            directory = root / f"negative-{bottleneck}"
            r.init(directory)
            r.import_data(directory, impossible(bottleneck), strict=True)
            before = r.export(directory)
            p = r.command(directory, "analyze", "--period", "p", "--json", success=False)
            analysis = json.loads(p.stdout)
            require(not analysis["feasible"] and sum(x["missing_seats"] for x in analysis["diagnostics"]) == 1, "negative diagnosis")
            p = r.command(directory, "allocate", "--period", "p", success=False)
            require("unmöglich" in p.stderr, "solver invoked despite proven bottleneck")
            r.unchanged(directory, before)
        print(f"{len(inputs)} synthetic inputs: exact JSON/SQLite/report roundtrips; planning workflow and negative formats; two infeasibility cases; no solver download")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", required=True, type=Path)
    check(parser.parse_args().binary.resolve(strict=True))
