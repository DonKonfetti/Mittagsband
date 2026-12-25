#!/usr/bin/env python3
"""Independent native CLI acceptance; synthetic data, exact fractions, no downloads.

Uses only the Python standard library and the public JSON/CLI contract. It never
imports application code. Large cases verify validity and solver evidence, not
mathematical optimality; small cases additionally use hand-derived expectations.
"""
import argparse
from collections import Counter, defaultdict
from copy import deepcopy
from decimal import Decimal
from fractions import Fraction
import json
import os
from pathlib import Path
import platform
import signal
import subprocess
import sys
import time

ROOT = Path(__file__).resolve().parents[1]
RESULT_FIELDS = ("allocations", "period_results", "allocation_runs")


def require(condition, message):
    if not condition:
        raise AssertionError(message)


def check_warnings(diagnostics, expected):
    require(sum(line.startswith("Warnung:") for line in diagnostics.splitlines()) == expected,
            "import warning count")


def decode_json(text):
    # JSON decimal numbers must never pass through binary floating point.
    return json.loads(text, parse_float=Decimal)


def canonical(value):
    # Preserve exact numeric tokens when synthetic inputs/backups are written.
    if isinstance(value, Decimal):
        require(value.is_finite(), "non-finite JSON number")
        return str(value)
    if isinstance(value, dict):
        return "{" + ",".join(json.dumps(k, ensure_ascii=False) + ":" + canonical(v)
                              for k, v in sorted(value.items())) + "}"
    if isinstance(value, list):
        return "[" + ",".join(map(canonical, value)) + "]"
    return json.dumps(value, ensure_ascii=False, allow_nan=False)


def backup(flat):
    """Split planning data and results the way complete backups store them."""
    return {"input": {k: v for k, v in flat.items() if k not in RESULT_FIELDS},
            **{field: flat.get(field, []) for field in RESULT_FIELDS}}


def flatten(document):
    """Planning data of an input file or backup together with any results."""
    if "input" not in document:
        return document
    return {**document["input"], **{field: document[field] for field in RESULT_FIELDS}}


def same_data(a, b):
    def normalized(d):
        return {k: sorted(map(canonical, v)) if isinstance(v, list) else v
                for k, v in d.items() if v != []}
    return normalized(a) == normalized(b)


def fixture(n):
    d = {k: [] for k in ("school_years", "periods", "days", "courses", "offers", "restrictions",
                         "students", "student_years", "participations", "wishes")}
    d["schema_version"] = 1
    for p, pid in enumerate(("previous", "current")):
        d["school_years"].append({"start_year": 2024+p})
        d["periods"].append({"id": pid, "start_year": 2024+p, "name": "Synthetisch " + pid,
                             "start": f"202{5+p}-01-01", "end": f"202{5+p}-06-30",
                             "max_wishes": 3, "scores": ["1", "1/2", "1/4"]})
        for day in range(2+p):
            did = f"{pid}-{day}"
            d["days"].append({"id": did, "period_id": pid, "weekday": day+2})
            for c in range(41):
                oid = f"{did}-o{c:02}"
                d["offers"].append({"id": oid, "day_id": did, "course_id": f"c{c%40:02}",
                                     "variant": f"Gruppe {c//40+1}"})
                cap = 10+5*day if c == 0 else 7 if c == 40 else 15
                conditions = [{"max_participants": {"value": cap}}]
                if c in (0, 40):
                    conditions.append({"grades": {"value": [5+p+day%2]}})
                elif c == 1:
                    conditions += [{"genders": {"value": ["male"]}}, {"attribute": {"attribute": "haus", "value": 2}}]
                elif c in (2, 3):
                    conditions.append({"attribute": {"attribute": "team" if c == 2 else "access", "value": True}})
                d["restrictions"] += [{"offer_id": oid, "condition": condition} for condition in conditions]
    for oid in ("closed-first", "closed-second"):
        d["offers"].append({"id": oid, "day_id": "current-0", "course_id": "c00", "variant": oid})
        d["restrictions"].append({"offer_id": oid, "condition": {"max_participants": {"value": 0}}})
    for c in range(40):
        cid = f"c{c:02}"
        d["courses"].append({"id": cid, "name": f"Synthetischer Kurs {c:02}", "leader": ""})
    for i in range(n):
        sid = f"s{i:03}"
        d["students"].append({"id": sid, "first_name": "Testperson", "last_name": f"{i:03}",
                               "gender": "male" if i%2 else "female",
                               "attributes": {"team": i%2 == 0, "access": False}})
        for p, pid in enumerate(("previous", "current")):
            if p == 0 and i%10 == 0:
                continue
            d["student_years"].append({"start_year": 2024+p, "student_id": sid, "grade": 5+p+i%2, "home_group": ("Koalas", "Eulen", "")[(i+p)%3], "status": "active",
                                       "attributes": {"access": True, "haus": 1+i%2}})
            d["participations"].append({"period_id": pid, "student_id": sid})
            for day in d["days"]:
                if day["period_id"] != pid or i%23 == 0:
                    continue
                if day["id"] == "previous-1" and i%7 == 5:
                    continue  # Wishes on some days only.
                first = 40 if i%80 == 40 else i%40
                if first in (0, 40) and day["weekday"]%2:
                    first = 4
                for rank in range(1, 4):
                    c = first if rank == 1 else 4+(i+rank)%36
                    if rank > 1 and c == first:
                        c = 4+(c-3)%36
                    if p == 1 and i == 1 and day["weekday"] == 2 and rank == 1:
                        c = 0
                    oid = f'{day["id"]}-o{c:02}'
                    if i == 2 and day["id"] == "current-0" and rank < 3:
                        oid = "closed-first" if rank == 1 else "closed-second"
                    d["wishes"].append({"student_id": sid, "day_id": day["id"], "priority": rank, "offer_id": oid})
    return d


class Oracle:
    """Reconstruct rules from raw inputs, independently of the production core."""
    def __init__(self, data, pid):
        self.data = data
        self.pid = pid
        self.period = next(p for p in data["periods"] if p["id"] == pid)
        self.students = {s["id"]: s for s in data["students"]}
        years = {y["student_id"]: y for y in data["student_years"] if y["start_year"] == self.period["start_year"]}
        self.enrolled = {p["student_id"]: years.get(p["student_id"]) for p in data["participations"] if p["period_id"] == pid}
        require(all(self.enrolled.values()), "missing school year of a participant")
        self.days = {d["id"]: d for d in data["days"] if d["period_id"] == pid}
        self.offers = {o["id"]: o for o in data["offers"] if o["day_id"] in self.days}
        self.restrictions = defaultdict(list)
        for r in data.get("restrictions", []):
            self.restrictions[r["offer_id"]].append(r)
        require(self.days and self.enrolled, "empty period")

    def eligible(self, sid, oid):
        if sid not in self.enrolled or oid not in self.offers:
            return False
        e, s = self.enrolled[sid], self.students[sid]
        for r in self.restrictions[oid]:
            (kind, condition), = r["condition"].items()
            value = condition["value"]
            if kind == "max_participants":
                continue  # A closed/full offer is still a valid wish.
            if kind == "grades":
                if e["grade"] not in value:
                    return False
            elif kind == "genders":
                if s["gender"] not in value:
                    return False
            elif kind == "attribute":
                # Attributes of the school year take precedence over those of the student.
                attrs = {**s.get("attributes", {}), **e.get("attributes", {})}
                name = condition["attribute"]
                if name not in attrs or canonical(attrs[name]) != canonical(value):
                    return False
            else:
                return False
        return True

    def wishes(self):
        best = {}
        for w in self.data.get("wishes", []):
            sid, did, oid, rank = (w[k] for k in ("student_id", "day_id", "offer_id", "priority"))
            if (did not in self.days or not self.eligible(sid, oid)
                    or self.offers[oid]["day_id"] != did or not 1 <= rank <= self.period["max_wishes"]):
                continue
            key = (sid, did, oid)
            if key not in best or rank < best[key]["priority"]:
                best[key] = w
        by_day = defaultdict(lambda: defaultdict(list))
        for w in best.values():
            by_day[w["student_id"], w["day_id"]][w["priority"]].append(w)
        result = []
        for ranks in by_day.values():
            kept = [items[0] for _, items in sorted(ranks.items()) if len(items) == 1]
            result += [{**w, "priority": i+1} for i, w in enumerate(kept)]
        return sorted(result, key=lambda w: (w["student_id"], w["day_id"], w["priority"]))

    def recompute(self, output):
        """Check the stored allocations and means of the period against its wishes."""
        pid = self.pid
        wishes = {(w["student_id"], w["day_id"], w["offer_id"]): w for w in self.wishes()}
        allocations = [a for a in output.get("allocations", []) if a["day_id"] in self.days]
        assigned, uses, sums, fulfilled = {}, Counter(), dict.fromkeys(self.enrolled, Fraction(0)), Counter()
        for a in allocations:
            sid, did, oid = (a[k] for k in ("student_id", "day_id", "offer_id"))
            require(self.eligible(sid, oid) and self.offers[oid]["day_id"] == did
                    and (sid, did) not in assigned, "invalid/duplicate allocation")
            assigned[sid, did] = a
            uses[oid] += 1
            for r in self.restrictions[oid]:
                if "max_participants" in r["condition"]:
                    require(uses[oid] <= r["condition"]["max_participants"]["value"], "capacity")
            w = wishes.get((sid, did, oid))
            require(a.get("priority") == (w["priority"] if w else None), "normalized priority")
            score = Fraction(self.period["scores"][w["priority"]-1]) if w else Fraction(0)
            require(Fraction(a["score"]) == score, "day score")
            sums[sid] += score
            fulfilled[sid] += w is not None
        require(len(assigned) == len(self.enrolled)*len(self.days), "incomplete allocations")
        means = {sid: score/len(self.days) for sid, score in sums.items()}
        results = [r for r in output.get("period_results", []) if r["period_id"] == pid]
        require(len(results) == len(means) and {r["student_id"] for r in results} == set(means), "period result identities")
        for r in results:
            require(Fraction(r["score"]) == means[r["student_id"]], "period mean")
        return wishes, allocations, assigned, sums, fulfilled, means, results

    def wished_means(self):
        """Mean day score per student over the days with a valid wish; without any there is none."""
        wishes, _, assigned, *_ = self.recompute(self.data)
        scores = defaultdict(list)
        for sid, did in {(sid, did) for sid, did, _ in wishes}:
            scores[sid].append(Fraction(assigned[sid, did]["score"]))
        return {sid: sum(values)/len(values) for sid, values in scores.items()}

    def verify(self, output, report):
        pid = self.pid
        wishes, allocations, assigned, sums, fulfilled, means, results = self.recompute(output)
        ends = {p["id"]: p["end"] for p in self.data["periods"]}
        valid = {r["period_id"] for r in self.data.get("allocation_runs", []) if r["result_state"] == "valid"}
        def former_states(document):
            return {r["period_id"]: r["result_state"] for r in document.get("allocation_runs", [])
                    if ends.get(r["period_id"], "9999") < self.period["start"]}
        require(former_states(self.data) == former_states(output), "former run state changed")
        past = defaultdict(list)
        for former in valid:
            if ends.get(former, "9999") < self.period["start"]:
                days = {d["id"] for d in self.data["days"] if d["period_id"] == former}
                def results_of(document):
                    def exact(entry):
                        return {**entry, "score": str(Fraction(entry["score"]))}
                    return {"a": [exact(a) for a in document["allocations"] if a["day_id"] in days],
                            "r": [exact(r) for r in document["period_results"] if r["period_id"] == former]}
                require(same_data(results_of(self.data), results_of(output)), "former results changed")
                for sid, mean in Oracle(self.data, former).wished_means().items():
                    if sid in self.enrolled:
                        past[sid].append(mean)
        history = {sid: sum(values)/len(values) for sid, values in past.items()}
        average = sum(history.values(), Fraction(0))/len(history) if history else Fraction(0)
        weights = {sid: average-history[sid] if sid in history else Fraction(0) for sid in self.enrolled}
        runs = [r for r in output.get("allocation_runs", []) if r["period_id"] == pid]
        require(len(runs) == 1, "missing/duplicate run")
        run = runs[0]
        scores_match = list(map(Fraction, run["scores"])) == list(map(Fraction, self.period["scores"]))
        require(run["objective_policy"] == "coverage-history-score-v2" and run["result_state"] == "valid"
                and scores_match and run["max_wishes"] == self.period["max_wishes"], "run configuration")
        value = run["value"]
        unfulfilled = sum(fulfilled[sid] == 0 for sid in means)
        require(value["students_without_fulfilled_wish"] == unfulfilled
                and Fraction(value["total_score"]) == sum(sums.values())
                and Fraction(value["weighted_fairness"]) == sum((weights[sid] for sid in means if fulfilled[sid]), Fraction(0)), "objectives")
        records = run["history"]
        require(len(records) == len(means) and {h["student_id"] for h in records} == set(means), "history identities")
        for h in records:
            sid = h["student_id"]
            require(Fraction(h["weight"]) == weights[sid] and
                    (Fraction(h["mean"]) if h.get("mean") is not None else None) == history.get(sid), "history mean/weight")
        proof, stages = run["proven_stages"], run["stage_statuses"]
        require(run["status"] in ("optimal", "feasible") and len(proof) <= len(stages) <= 3
                and proof == list(range(1, len(proof)+1))
                and all(stages[i] in ("Optimal", "constant objective") for i in range(len(proof)))
                and (run["status"] == "optimal") == (len(proof) == 3)
                and not (run["status"] == "optimal" and run["timed_out"]), "solver evidence")
        require(report["period_id"] == pid and report["result_state"] == "valid" and report["allocation_run"] == run, "report run")
        for field in ("value", "history", "status", "timed_out", "proven_stages", "stage_statuses"):
            require(report[field] == run[field], "report metadata " + field)
        require(same_data({"a": allocations}, {"a": report["allocations"]}) and
                same_data({"r": results}, {"r": report["period_results"]}), "report/export mismatch")
        stats = report["statistics"]
        has = {w[0] for w in wishes}
        require(stats["students"] == len(means) and stats["students_without_fulfilled_wish"] == unfulfilled
                and stats["students_without_valid_wishes"] == len(set(means)-has)
                and stats["students_with_valid_wishes_but_none_fulfilled"] == sum(not fulfilled[sid] for sid in has), "wish statistics")
        require(Fraction(stats["average_score"]) == sum(means.values())/len(means)
                and Fraction(stats["lowest_score"]) == min(means.values()), "score statistics")
        histogram = stats["score_histogram"]
        require(len(histogram) == len(set(Fraction(h["score"]) for h in histogram))
                and {Fraction(h["score"]): h["students"] for h in histogram} == dict(Counter(means.values())), "histogram")
        courses = {c["id"]: c for c in self.data["courses"]}
        def labels(item, sid):
            first, last = self.students[sid]["first_name"], self.students[sid]["last_name"]
            require(item["first_name"] == first and item["last_name"] == last
                    and item["name"] == first + " " + last and "group" not in item, "student labels")
        personal = report["student_lists"]
        require(len(personal) == len(means) and {s["student_id"] for s in personal} == set(means), "personal identities")
        for s in personal:
            sid = s["student_id"]
            labels(s, sid)
            require(s.get("home_group", "") == self.enrolled[sid].get("home_group", ""), "personal home group")
            require(Fraction(s["period_score"]) == means[sid]
                    and s["fulfilled_wishes"] == fulfilled[sid], "personal score")
            require(len(s["allocations"]) == len(self.days) and {a["day_id"] for a in s["allocations"]} == set(self.days), "personal days")
            for a in s["allocations"]:
                raw = assigned[sid, a["day_id"]]
                require(all(a.get(k) == v for k, v in raw.items()), "personal allocation")
                o = self.offers[a["offer_id"]]
                require(a["course_id"] == o["course_id"] and a["course_name"] == courses[o["course_id"]]["name"]
                        and a.get("variant", "") == o.get("variant", "") and a["weekday"] == self.days[a["day_id"]]["weekday"], "personal course")
        course_lists = report["course_lists"]
        require(len(course_lists) == len(self.offers) and {c["offer_id"] for c in course_lists} == set(self.offers), "course identities")
        seen = set()
        for c in course_lists:
            o = self.offers[c["offer_id"]]
            course = courses[o["course_id"]]
            require(c["day_id"] == o["day_id"] and c["course_id"] == o["course_id"] and c["course_name"] == course["name"]
                    and c.get("leader", "") == course.get("leader", "") and c.get("variant", "") == o.get("variant", "")
                    and c["weekday"] == self.days[o["day_id"]]["weekday"], "course labels")
            for s in c["students"]:
                key = s["student_id"], c["day_id"]
                require(key in assigned and key not in seen, "course participant identity")
                a = assigned[key]
                require(a["offer_id"] == o["id"] and s.get("priority") == a.get("priority")
                        and s["score"] == a["score"], "course participant result")
                labels(s, s["student_id"])
                seen.add(key)
        require(seen == set(assigned), "incomplete course participants")


def write_json(path, value):
    Path(path).write_text(canonical(value)+"\n", encoding="utf-8")


def keep_history(source, saved):
    """Later periods depend on the results and on the run that makes them valid."""
    for field in ("allocations", "period_results", "allocation_runs"):
        source[field] = deepcopy(saved[field])


class Runner:
    def __init__(self, binary, solver, root):
        self.binary, self.solver, self.root = binary, solver, root
        self.sequence = 0
        self.env = {**os.environ, "HTTP_PROXY": "http://127.0.0.1:1", "HTTPS_PROXY": "http://127.0.0.1:1",
                    "ALL_PROXY": "http://127.0.0.1:1", "NO_PROXY": ""}

    def command(self, directory, *args, success=True, stdin=""):
        p = subprocess.run([str(self.binary), "--no-color", "--no-progress", "--data-dir", str(directory), *args],
                           input=stdin, capture_output=True, text=True, encoding="utf-8", env=self.env, timeout=90)
        require((p.returncode == 0) == success, f"{args}: unexpected exit {p.returncode}: {p.stdout} {p.stderr}")
        require("\x1b" not in p.stdout+p.stderr, "terminal escapes in machine output")
        return p

    def init(self, directory):
        self.command(directory, "init")
        self.config(directory)

    def config(self, directory, solver=None):
        path = solver or self.solver
        write_json(directory / "config.json", {"time_budget_seconds": 60, **({"solver_path": str(path)} if path else {})})

    def import_data(self, directory, data, strict=False, success=True):
        self.sequence += 1
        path = self.root / f"input-{self.sequence}.json"
        if any(field in data for field in RESULT_FIELDS):
            write_json(path, backup(data))
            return self.command(directory, "restore", "--input", str(path), "--yes", success=success)
        write_json(path, data)
        return self.command(directory, "import", "--input", str(path), "--yes", *(["--strict"] if strict else []), success=success)

    def export(self, directory):
        return flatten(decode_json(self.command(directory, "export", "--output", "-").stdout))

    def unchanged(self, directory, before):
        require(self.export(directory) == before, "failed operation changed stored data")

    def allocate(self, directory, pid):
        start = time.monotonic()
        report = decode_json(self.command(directory, "allocate", "--period", pid, "--json").stdout)
        return report, time.monotonic()-start

    def abort(self, directory):
        args = [str(self.binary), "--data-dir", str(directory), "allocate", "--period", "current"]
        if os.name == "nt":
            args += ["--time-budget", "1"]
        flags = subprocess.CREATE_NEW_PROCESS_GROUP if os.name == "nt" else 0
        with subprocess.Popen(args, stdout=subprocess.PIPE, stderr=subprocess.PIPE, env=self.env, creationflags=flags) as p:
            try:
                time.sleep(0.2)
                require(p.poll() is None, "allocation finished before abort")
                method = "CTRL_BREAK_EVENT" if os.name == "nt" else "SIGINT"
                try:
                    p.send_signal(signal.CTRL_BREAK_EVENT if os.name == "nt" else signal.SIGINT)
                except OSError:
                    if os.name != "nt":
                        raise
                    method = "process termination (no shared console)"
                    p.kill()
                _, stderr = p.communicate(timeout=10)
                require(p.returncode != 0, "abort unexpectedly succeeded")
                require(method == "process termination (no shared console)" or "Vorgang abgebrochen" in stderr.decode("utf-8"), "missing cancellation diagnostic")
                return method
            finally:
                if p.poll() is None:
                    p.kill()
                    p.communicate()

    def scenario(self, n):
        directory = self.root / f"n{n}"
        self.init(directory)
        raw = fixture(n)
        empty = self.export(directory)
        self.import_data(directory, raw, strict=True, success=False)
        self.unchanged(directory, empty)
        imported = self.import_data(directory, raw)
        check_warnings(imported.stderr, 1)
        require("s001" in imported.stderr and "current-0" in imported.stderr, "missing wish diagnostic")
        source = deepcopy(raw)
        source["wishes"] = Oracle(raw, "previous").wishes() + Oracle(raw, "current").wishes()
        require(len(raw["wishes"])-len(source["wishes"]) == 1, "fixture invalid wish count")
        require(same_data(source, self.export(directory)), "import changed expected fixture")
        measurement = {"students": n}
        for pid in ("previous", "current"):
            analysis = decode_json(self.command(directory, "analyze", "--period", pid, "--json").stdout)
            require(analysis["feasible"], "analysis unexpectedly infeasible")
            report, seconds = self.allocate(directory, pid)
            saved = self.export(directory)
            Oracle(source, pid).verify(saved, report)
            loaded = decode_json(self.command(directory, "results", "--period", pid, "--json").stdout)
            require(report == loaded, "allocate/results disagree")
            measurement[pid] = {"seconds": seconds, **{k: report[k] for k in ("status", "timed_out", "proven_stages", "value", "statistics")}}
            if pid == "previous":
                keep_history(source, saved)
        before = self.export(directory)
        measurement["abort_method"] = self.abort(directory)
        self.unchanged(directory, before)
        self.config(directory, directory / "missing-solver")
        self.command(directory, "allocate", "--period", "current", success=False)
        self.unchanged(directory, before)
        self.config(directory)
        self.import_data(directory, raw, strict=True, success=False)
        self.unchanged(directory, before)
        restore = self.root / f"n{n}-restore"
        self.init(restore)
        self.import_data(restore, before, strict=True)
        require(self.export(restore) == before, "backup/restore mismatch")
        repeated, _ = self.allocate(restore, "current")
        restored = self.export(restore)
        Oracle(source, "current").verify(restored, repeated)
        require(len(restored["period_results"]) == len(before["period_results"])
                and [r for r in restored["period_results"] if r["period_id"] == "previous"] ==
                [r for r in before["period_results"] if r["period_id"] == "previous"], "reallocation changed history")
        text = self.command(directory, "results", "--period", "current").stdout
        require("s001" in text and "current-0" in text, "missing text lists")
        patch = {"schema_version": 1, "restrictions": [{"offer_id": o["id"], "condition": {"max_participants": {"value": 0}}}
                                                        for o in before["offers"] if o["day_id"].startswith("current-")]}
        self.import_data(directory, patch)
        stale = self.export(directory)
        require([r["result_state"] for r in stale["allocation_runs"] if r["period_id"] == "current"] == ["stale"], "missing stale state")
        self.command(directory, "allocate", "--period", "current", success=False)
        self.unchanged(directory, stale)
        return measurement

    def evaluation(self):
        checks = []
        cases = decode_json((ROOT / "examples/evaluation/cases.json").read_text(encoding="utf-8"))
        for case in cases:
            print(f"Native evaluation: {case['id']}", file=sys.stderr, flush=True)
            directory = self.root / case["id"]
            raw = flatten(decode_json((ROOT / "examples/evaluation" / (case["id"]+".json")).read_text(encoding="utf-8")))
            self.init(directory)
            expected, pid = case["expected"], case["period_id"]
            if expected["warnings"]:
                empty = self.export(directory)
                self.import_data(directory, raw, strict=True, success=False)
                self.unchanged(directory, empty)
            imported = self.import_data(directory, raw, strict=not expected["warnings"])
            check_warnings(imported.stderr, expected["warnings"])
            if expected.get("infeasible"):
                before = self.export(directory)
                analysis = decode_json(self.command(directory, "analyze", "--period", pid, "--json", success=False).stdout)
                require(not analysis["feasible"] and sum(x["missing_seats"] for x in analysis["diagnostics"]) == expected["missing_seats"], "expected bottleneck")
                self.command(directory, "allocate", "--period", pid, success=False)
                self.unchanged(directory, before)
            else:
                report, _ = self.allocate(directory, pid)
                Oracle(raw, pid).verify(self.export(directory), report)
                require(report["status"] == "optimal" and report["proven_stages"] == [1, 2, 3], "small case optimality")
                for key, want in (("total_score", "score"), ("weighted_fairness", "fairness")):
                    require(Fraction(report["value"][key]) == Fraction(expected[want]), "hand-derived " + want)
                require(report["value"]["students_without_fulfilled_wish"] == expected["unfulfilled"], "hand-derived coverage")
                stats = report["statistics"]
                for key, want in (("average_score", "average"), ("lowest_score", "lowest")):
                    require(Fraction(stats[key]) == Fraction(expected[want]), "hand-derived " + want)
                for key, want in (("students_without_valid_wishes", "without_valid_wishes"), ("students_with_valid_wishes_but_none_fulfilled", "with_valid_wishes_none_fulfilled")):
                    require(stats[key] == expected[want], "hand-derived " + want)
                scores = {s["student_id"]: Fraction(s["score"]) for s in report["period_results"]}
                require(all(scores[sid] == Fraction(score) for sid, score in expected.get("student_scores", {}).items()), "hand-derived student scores")
                history = {h["student_id"]: {"mean": Fraction(h["mean"]) if h.get("mean") is not None else None,
                                              "weight": Fraction(h["weight"])} for h in report["history"]}
                require(history == {sid: {"mean": Fraction(h["mean"]) if h["mean"] is not None else None,
                                         "weight": Fraction(h["weight"])} for sid, h in expected["history"].items()}, "hand-derived history")
            checks.append(case["id"])
        return checks


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", required=True, type=Path)
    parser.add_argument("--solver-path", type=Path, help="external HiGHS; the embedded one by default")
    parser.add_argument("--work-dir", required=True, type=Path, help="new isolated directory; existing directories are rejected")
    parser.add_argument("--output", required=True, type=Path)
    args = parser.parse_args()
    binary = args.binary.resolve(strict=True)
    solver = args.solver_path.resolve(strict=True) if args.solver_path else None
    args.work_dir.mkdir(mode=0o700, parents=False, exist_ok=False)
    r = Runner(binary, solver, args.work_dir.resolve())
    for i, answer in enumerate(("", "n\n", "j\n")):
        directory = r.root / f"consent-{i}"
        p = r.command(directory, "solver", "install", success=False, stdin=answer)
        require("Zustimmung" in p.stdout+p.stderr and not (directory / "solvers").exists(), "noninteractive consent")
    report = {"platform": platform.system()+"/"+platform.machine(), "python_version": platform.python_version(),
              "solver": "external" if solver else "embedded", "evaluation_cases": r.evaluation(), "measurements": []}
    for n in (300, 500):
        print(f"Native CLI acceptance: {n} synthetic students", file=sys.stderr, flush=True)
        report["measurements"].append(r.scenario(n))
    args.output.parent.mkdir(parents=True, exist_ok=True)
    write_json(args.output, report)
    print(f"Acceptance passed; report: {args.output}")


if __name__ == "__main__":
    main()
