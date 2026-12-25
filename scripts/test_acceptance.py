"""Regression tests for the independent oracle, including deliberately corrupt evidence."""
from copy import deepcopy
from fractions import Fraction
from pathlib import Path
import tempfile
import unittest

from acceptance import Oracle, backup, canonical, check_warnings, decode_json, fixture, flatten, keep_history, same_data, write_json


def labels(student):
    first, last = student["first_name"], student["last_name"]
    return {"first_name": first, "last_name": last, "name": f"{first} {last}"}


def allocate_former(data, ranks):
    """Results of the former period from the fulfilled priorities per student and day."""
    oracle = Oracle(data, "previous")
    wishes = {(w["student_id"], w["day_id"], w["priority"]): w["offer_id"] for w in oracle.wishes()}
    data["allocations"], data["period_results"] = [], []
    for sid, days in ranks.items():
        scores = [oracle.period["scores"][rank-1] if rank else "0" for rank in days]
        for day, (rank, score) in enumerate(zip(days, scores)):
            did = f"previous-{day}"
            data["allocations"].append({"student_id": sid, "day_id": did, "offer_id": wishes[sid, did, rank] if rank else did+"-o04",
                                        "priority": rank, "score": score})
        data["period_results"].append({"period_id": "previous", "student_id": sid, "score": str(sum(map(Fraction, scores))/len(scores))})


def export_former(data, output):
    """An export also contains the unchanged results of the former period."""
    output["allocations"] = [a for a in output["allocations"] if a["day_id"].startswith("current-")] + deepcopy(data["allocations"])
    output["period_results"] = [r for r in output["period_results"] if r["period_id"] == "current"] + deepcopy(data["period_results"])
    output["allocation_runs"] = [r for r in output["allocation_runs"] if r["period_id"] == "current"] + deepcopy(data["allocation_runs"])


FORMER = {"s001": (2, None), "s002": (1, 2), "s003": (2, 2)}


def example():
    data = fixture(4)
    data["wishes"] = Oracle(data, "previous").wishes()+Oracle(data, "current").wishes()
    allocate_former(data, FORMER)
    data["allocation_runs"] = [{"period_id": "previous", "result_state": "valid"}]
    oracle = Oracle(data, "current")
    output = {"allocations": [], "period_results": []}
    for sid in oracle.enrolled:
        for did in oracle.days:
            choices = [w for w in oracle.wishes() if w["student_id"] == sid and w["day_id"] == did and not w["offer_id"].startswith("closed-")]
            w = min(choices, key=lambda w: w["priority"]) if choices else None
            output["allocations"].append({"student_id": sid, "day_id": did, "offer_id": w["offer_id"] if w else did+"-o04",
                                          "priority": w["priority"] if w else None, "score": oracle.period["scores"][w["priority"]-1] if w else "0"})
    for i, score in enumerate(("0", "1", "3/4", "1")):
        output["period_results"].append({"period_id": "current", "student_id": f"s{i:03}", "score": score})
    run = {"period_id": "current", "objective_policy": "coverage-history-score-v2", "result_state": "valid",
           "scores": ["1", "1/2", "1/4"], "max_wishes": 3, "status": "optimal", "timed_out": False,
           "proven_stages": [1, 2, 3], "stage_statuses": ["Optimal"]*3,
           "value": {"students_without_fulfilled_wish": 1, "total_score": "33/4", "weighted_fairness": "0"},
           "history": [{"student_id": f"s{i:03}", "mean": mean, "weight": weight}
                       for i, (mean, weight) in enumerate(((None, "0"), ("1/4", "1/4"), ("3/4", "-1/4"), ("1/2", "0")))]}
    output["allocation_runs"] = [run]
    report = {"period_id": "current", "result_state": "valid", "allocation_run": deepcopy(run),
              **{key: deepcopy(run[key]) for key in ("value", "history", "status", "timed_out", "proven_stages", "stage_statuses")},
              "allocations": deepcopy(output["allocations"]), "period_results": deepcopy(output["period_results"]),
              "statistics": {"students": 4, "students_without_fulfilled_wish": 1, "students_without_valid_wishes": 1,
                             "students_with_valid_wishes_but_none_fulfilled": 0, "average_score": "11/16", "lowest_score": "0",
                             "score_histogram": [{"score": "0", "students": 1}, {"score": "3/4", "students": 1}, {"score": "1", "students": 2}]},
              "student_lists": [], "course_lists": []}
    for result in output["period_results"]:
        sid = result["student_id"]
        allocations = []
        for a in output["allocations"]:
            if a["student_id"] == sid:
                offer = oracle.offers[a["offer_id"]]
                allocations.append({**a, "course_id": offer["course_id"], "course_name": f'Synthetischer Kurs {int(offer["course_id"][1:]):02}',
                                    "variant": offer["variant"], "weekday": oracle.days[a["day_id"]]["weekday"]})
        report["student_lists"].append({"student_id": sid, **labels(oracle.students[sid]),
                                         "home_group": oracle.enrolled[sid]["home_group"], "period_score": result["score"],
                                         "fulfilled_wishes": sum(a["priority"] is not None for a in allocations), "allocations": allocations})
    for oid, offer in oracle.offers.items():
        participants = []
        for a in output["allocations"]:
            if a["offer_id"] == oid:
                sid = a["student_id"]
                participants.append({"student_id": sid, **labels(oracle.students[sid]),
                                     **{k: a[k] for k in ("priority", "score")}})
        report["course_lists"].append({"offer_id": oid, "day_id": offer["day_id"], "course_id": offer["course_id"],
                                       "course_name": f'Synthetischer Kurs {int(offer["course_id"][1:]):02}', "variant": offer["variant"],
                                       "weekday": oracle.days[offer["day_id"]]["weekday"], "students": participants})
    export_former(data, output)
    return data, output, report


class OracleTests(unittest.TestCase):
    def test_valid_complete_report(self):
        data, output, report = example()
        Oracle(data, "current").verify(output, report)

    def test_history_of_a_saved_period_reaches_the_next_one(self):
        data, output, report = example()
        saved = {field: data.pop(field) for field in ("allocations", "period_results", "allocation_runs")}
        with self.assertRaisesRegex(AssertionError, "former run state"):
            Oracle(data, "current").verify(output, report)
        keep_history(data, saved)
        Oracle(data, "current").verify(output, report)

    def test_only_former_days_with_a_valid_wish_count_as_history(self):
        def drop(data, sid, *days):
            data["wishes"] = [w for w in data["wishes"] if w["student_id"] != sid or w["day_id"] not in days]

        def expect(output, report, *history):
            fairness = str(sum(Fraction(weight) for _, weight in history[1:]))
            for run in (output["allocation_runs"][0], report["allocation_run"], report):
                run["history"] = [{"student_id": f"s{i:03}", "mean": mean, "weight": weight} for i, (mean, weight) in enumerate(history)]
                run["value"]["weighted_fairness"] = fairness

        changes = {
            "one day": (lambda d: drop(d, "s001", "previous-1"), (2, None), (("1/2", "1/12"), ("3/4", "-1/6"), ("1/2", "1/12"))),
            "no day": (lambda d: drop(d, "s001", "previous-0", "previous-1"), (None, None), ((None, "0"), ("3/4", "-1/8"), ("1/2", "1/8"))),
        }
        for name, (change, ranks, history) in changes.items():
            with self.subTest(name=name):
                data, output, report = example()
                change(data)
                allocate_former(data, {**FORMER, "s001": ranks})
                export_former(data, output)
                with self.assertRaisesRegex(AssertionError, "history|objectives"):
                    Oracle(data, "current").verify(output, report)
                expect(output, report, (None, "0"), *history)
                Oracle(data, "current").verify(output, report)
        # A wish the student was never eligible for counts like none.
        data, output, report = example()
        for w in data["wishes"]:
            if w["student_id"] == "s001" and w["day_id"].startswith("previous-"):
                w["offer_id"] = w["day_id"]+"-o03"
        for y in data["student_years"]:
            if y["student_id"] == "s001" and y["start_year"] == 2024:
                y["attributes"] = {}
        allocate_former(data, {**FORMER, "s001": (None, None)})
        export_former(data, output)
        expect(output, report, (None, "0"), *changes["no day"][2])
        Oracle(data, "current").verify(output, report)

    def test_a_stale_former_period_is_no_history_and_stays_stale(self):
        data, output, report = example()
        data["allocation_runs"][0]["result_state"] = "stale"
        for run in (output["allocation_runs"][0], report["allocation_run"], report):
            for entry in run["history"]:
                entry.update(mean=None, weight="0")
        with self.assertRaisesRegex(AssertionError, "former run state"):
            Oracle(data, "current").verify(output, report)
        export_former(data, output)
        Oracle(data, "current").verify(output, report)

    def test_numeric_json_scores_match_exact_saved_fractions(self):
        data, output, report = example()
        # Reproduce the numeric score representation used by the real cases.
        data["periods"][1]["scores"] = decode_json("[1, 0.5, 0.25]")
        Oracle(data, "current").verify(output, report)
        data["allocations"][0]["score"] = decode_json("0.5")
        data["period_results"][0]["score"] = decode_json("0.25")
        Oracle(data, "current").verify(output, report)
        data["periods"][1]["scores"][1] = decode_json("0.500000000000000000000000000001")
        with self.assertRaisesRegex(AssertionError, "run configuration"):
            Oracle(data, "current").verify(output, report)

    def test_decimal_json_roundtrip_is_exact_and_keeps_number_types(self):
        text = '{"scores":[1,0.1,0.123456789012345678901234567890],"attributes":{"number":0.1,"text":"0.1"}}'
        data = decode_json(text)
        self.assertEqual(Fraction(data["scores"][1]), Fraction(1, 10))
        self.assertEqual(Fraction(data["scores"][2]), Fraction("0.123456789012345678901234567890"))
        self.assertNotEqual(canonical(data["attributes"]["number"]), canonical(data["attributes"]["text"]))
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "input.json"
            write_json(path, data)
            self.assertEqual(decode_json(path.read_text(encoding="utf-8")), data)
            self.assertIn('0.123456789012345678901234567890', path.read_text(encoding="utf-8"))

    def test_rejects_corrupt_records_and_reports(self):
        cases = {
            "missing allocation": lambda i, o, r: o["allocations"].pop(0),
            "duplicate allocation": lambda i, o, r: o["allocations"].append(deepcopy(o["allocations"][0])),
            "unknown student": lambda i, o, r: o["allocations"][0].update(student_id="missing"),
            "wrong day": lambda i, o, r: o["allocations"][0].update(offer_id="current-1-o04"),
            "grade": lambda i, o, r: o["allocations"][3].update(offer_id="current-0-o00"),
            "gender": lambda i, o, r: o["allocations"][6].update(offer_id="current-0-o01"),
            "student attribute": lambda i, o, r: o["allocations"][3].update(offer_id="current-0-o02"),
            "missing school year": lambda i, o, r: i["student_years"].pop(),
            "priority": lambda i, o, r: o["allocations"][3].update(priority=2),
            "invented wish": lambda i, o, r: o["allocations"][0].update(priority=1),
            "daily score": lambda i, o, r: o["allocations"][0].update(score="1"),
            "period mean": lambda i, o, r: o["period_results"][0].update(score="1"),
            "missing result": lambda i, o, r: o["period_results"].pop(0),
            "coverage": lambda i, o, r: o["allocation_runs"][0]["value"].update(students_without_fulfilled_wish=0),
            "total score": lambda i, o, r: o["allocation_runs"][0]["value"].update(total_score="9"),
            "fairness": lambda i, o, r: o["allocation_runs"][0]["value"].update(weighted_fairness="1"),
            "former export score": lambda i, o, r: o["allocations"][-1].update(score="0"),
            "former export mean": lambda i, o, r: o["period_results"][-1].update(score="0"),
            "former export missing": lambda i, o, r: o["allocations"].pop(),
            "former export state": lambda i, o, r: o["allocation_runs"][-1].update(result_state="stale"),
            "former export run": lambda i, o, r: o["allocation_runs"].pop(),
            "former mean": lambda i, o, r: i["period_results"][0].update(score="1/2"),
            "former wish": lambda i, o, r: i.update(wishes=[w for w in i["wishes"] if w["student_id"] != "s001" or not w["day_id"].startswith("previous-")]),
            "former allocation": lambda i, o, r: i["allocations"].pop(),
            "policy": lambda i, o, r: o["allocation_runs"][0].update(objective_policy="wrong"),
            "duplicate run": lambda i, o, r: o["allocation_runs"].append(deepcopy(o["allocation_runs"][0])),
            "missing history": lambda i, o, r: o["allocation_runs"][0]["history"].pop(),
            "invented history": lambda i, o, r: o["allocation_runs"][0]["history"][0].update(mean="0"),
            "history weight": lambda i, o, r: o["allocation_runs"][0]["history"][1].update(weight="0"),
            "missing proof": lambda i, o, r: o["allocation_runs"][0].update(proven_stages=[]),
            "wrong proof order": lambda i, o, r: o["allocation_runs"][0].update(proven_stages=[1, 3, 2]),
            "unproven stage": lambda i, o, r: o["allocation_runs"][0].update(stage_statuses=["Time limit reached"]*3),
            "optimal timeout": lambda i, o, r: o["allocation_runs"][0].update(timed_out=True),
            "stale": lambda i, o, r: o["allocation_runs"][0].update(result_state="stale"),
            "statistics": lambda i, o, r: r["statistics"].update(average_score="0"),
            "wish statistics": lambda i, o, r: r["statistics"].update(students_without_valid_wishes=0),
            "histogram": lambda i, o, r: r["statistics"]["score_histogram"].pop(),
            "missing personal": lambda i, o, r: r["student_lists"].pop(),
            "personal label": lambda i, o, r: r["student_lists"][0].update(last_name="wrong"),
            "personal group": lambda i, o, r: r["student_lists"][0].update(group="A"),
            "participant group": lambda i, o, r: next(c for c in r["course_lists"] if c["students"])["students"][0].update(group="A"),
            "personal home group": lambda i, o, r: r["student_lists"][0].update(home_group="wrong"),
            "personal score": lambda i, o, r: r["student_lists"][0].update(period_score="1"),
            "personal day": lambda i, o, r: r["student_lists"][0]["allocations"].pop(),
            "personal course": lambda i, o, r: r["student_lists"][0]["allocations"][0].update(course_name="wrong"),
            "missing course": lambda i, o, r: r["course_lists"].pop(),
            "course label": lambda i, o, r: r["course_lists"][0].update(course_name="wrong"),
            "participant": lambda i, o, r: next(c for c in r["course_lists"] if c["students"])["students"].pop(),
            "report metadata": lambda i, o, r: r.update(status="feasible"),
        }
        for name, change in cases.items():
            with self.subTest(name=name):
                data, output, report = example()
                change(data, output, report)
                with self.assertRaises((AssertionError, KeyError, StopIteration)):
                    Oracle(data, "current").verify(output, report)

    def test_capacity_and_school_year_attributes(self):
        for kind in ("capacity", "missing", "different"):
            data, output, report = example()
            if kind == "capacity":
                next(r["condition"]["max_participants"] for r in data["restrictions"]
                     if r["offer_id"] == "current-0-o04" and "max_participants" in r["condition"])["value"] = 0
            elif kind == "missing":
                # The stored value of the student does not grant access.
                next(y for y in data["student_years"] if y["start_year"] == 2025 and y["student_id"] == "s003")["attributes"] = {}
            else:
                for y in data["student_years"]:
                    if y["start_year"] == 2025:
                        y["attributes"]["haus"] = 0
            with self.subTest(kind=kind), self.assertRaises(AssertionError):
                Oracle(data, "current").verify(output, report)

    def test_fixture_cleaning_and_sizes(self):
        for n in (4, 300, 500):
            data = fixture(n)
            cleaned = Oracle(data, "previous").wishes()+Oracle(data, "current").wishes()
            self.assertEqual(len(data["wishes"])-len(cleaned), 1)
            self.assertEqual((len(data["students"]), len(data["days"]), len(data["offers"])), (n, 5, 207))

    def test_duplicate_conflicting_and_sparse_wishes(self):
        data = fixture(4)
        data["wishes"] = [{"student_id": "s001", "day_id": "current-0", "offer_id": oid, "priority": rank}
                          for oid, rank in (("current-0-o04", 1), ("current-0-o04", 2), ("current-0-o05", 1), ("current-0-o06", 3))]
        self.assertEqual(Oracle(data, "current").wishes(), [{"student_id": "s001", "day_id": "current-0", "offer_id": "current-0-o06", "priority": 1}])

    def test_zero_score_wish_stays_fulfilled(self):
        data, output, report = example()
        data["periods"][1]["scores"] = ["0", "0", "0"]
        for collection in (output["allocations"], report["allocations"], output["period_results"], report["period_results"]):
            for item in collection:
                item["score"] = "0"
        export_former(data, output)
        for run in (output["allocation_runs"][0], report["allocation_run"]):
            run["scores"] = ["0", "0", "0"]
            run["value"]["total_score"] = "0"
        report["value"]["total_score"] = "0"
        report["statistics"].update(average_score="0", lowest_score="0", score_histogram=[{"score": "0", "students": 4}])
        for student in report["student_lists"]:
            student["period_score"] = "0"
            for allocation in student["allocations"]:
                allocation["score"] = "0"
        for course in report["course_lists"]:
            for student in course["students"]:
                student["score"] = "0"
        # Scores are all zero, but three students still have fulfilled wishes.
        Oracle(data, "current").verify(output, report)
        for run in (output["allocation_runs"][0], report["allocation_run"]):
            run["value"]["students_without_fulfilled_wish"] = 4
        report["value"]["students_without_fulfilled_wish"] = 4
        report["statistics"]["students_without_fulfilled_wish"] = 4
        with self.assertRaises(AssertionError):
            Oracle(data, "current").verify(output, report)

    def test_exact_warning_count_excludes_priority_hints(self):
        diagnostics = "Warnung: ungültig 1\nHinweis: aufgerückt\nWarnung: ungültig 2\nWarnung: ungültig 3\n"
        check_warnings(diagnostics, 3)
        for count in (0, 2, 4):
            with self.subTest(count=count), self.assertRaises(AssertionError):
                check_warnings(diagnostics, count)
        check_warnings("Hinweis: aufgerückt\n", 0)

    def test_top_level_order_only_is_ignored(self):
        self.assertTrue(same_data({"a": [{"x": 1}, {"x": 2}]}, {"a": [{"x": 2}, {"x": 1}]}))
        self.assertFalse(same_data({"a": [{"x": [1, 2]}]}, {"a": [{"x": [2, 1]}]}))

    def test_backup_keeps_planning_data_and_results_apart(self):
        data, output, _ = example()
        flat = {**data, **output}
        document = backup(flat)
        self.assertEqual(set(document), {"input", "allocations", "period_results", "allocation_runs"})
        self.assertFalse(set(document["input"]) & set(output))
        self.assertTrue(same_data(flat, flatten(document)))
        self.assertIs(flatten(data), data)


if __name__ == "__main__":
    unittest.main()
