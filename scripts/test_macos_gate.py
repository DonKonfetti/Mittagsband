import contextlib
import io
import subprocess
import unittest
from unittest import mock

import macos_gate

JOB = macos_gate.JOB
RUST, DESKTOP = macos_gate.FORMER_JOBS
# The texts are from real runs.
NO_RUNNER = "The job was not acquired by Runner of type hosted even after multiple attempts"
NEWER_RUN = "Canceling since a higher priority waiting request for rust-refs/pull/36/merge exists"
CAPACITY = {"annotation_level": "notice", "message": "Due to capacity constraints, jobs targeting macOS arm64 "
                                                     "runners may experience longer queue times."}


class Server:
    """Answers like the REST API, for one commit."""

    def __init__(self):
        self.attempts, self.annotations, self.jobs = {}, {}, 0

    def job(self, name, conclusion, *, runner="", steps=0, started=None, message=None, status="completed"):
        self.jobs += 1
        self.annotations[self.jobs] = [CAPACITY]
        if message:
            self.annotations[self.jobs].insert(0, {"annotation_level": "failure", "message": message})
        return {"id": self.jobs, "name": name, "conclusion": conclusion, "status": status, "runner_name": runner,
                "steps": [{}] * steps, "started_at": f"2026-12-29T{started or self.jobs:02}:00:00Z",
                "html_url": f"https://example.invalid/{self.jobs}"}

    def ran(self, name, conclusion, **values):
        return self.job(name, conclusion, runner="GitHub Actions 1", steps=20, **values)

    def no_runner(self, name):
        return self.job(name, "cancelled", message=NO_RUNNER)

    def add(self, run, *jobs):
        """A new attempt of the run, with a job for another system."""
        jobs += (self.ran("Rust x86_64-pc-windows-msvc", "failure"),)
        self.attempts.setdefault(run, []).append(list(jobs))

    def fetch(self, path, items):
        parts = path.partition("?")[0].split("/")[3:]
        self.assert_filter(items, parts)
        if parts[-1] == "annotations":
            return self.annotations[int(parts[1])]
        if parts[1] == "workflows":
            return [{"id": run} for run in self.attempts]
        attempts = self.attempts[int(parts[2])]
        if parts[3] == "attempts":
            return attempts[int(parts[4]) - 1]
        assert "filter=all" in path
        return [job for attempt in attempts for job in attempt]

    @staticmethod
    def assert_filter(items, parts):
        """Annotations are a plain list, everything else is wrapped in an object."""
        expected = {"annotations": ".[]", "runs": ".workflow_runs[]", "jobs": ".jobs[]"}[parts[-1]]
        assert items == expected, (items, parts)

    def decision(self):
        """The decision in the last attempt of the last run."""
        run = max(self.attempts)
        return macos_gate.check("owner/name", run, len(self.attempts[run]), "abc", self.fetch)


class MacosGateTests(unittest.TestCase):
    def setUp(self):
        self.server = Server()

    def assert_decision(self, allowed, reason):
        result = self.server.decision()
        self.assertEqual(result[0], allowed, result)
        self.assertIn(reason, result[1])

    def test_success_allows_merging(self):
        self.server.add(1, self.server.ran(JOB, "success"))
        self.assert_decision(True, "passed")

    def test_missing_runner_allows_merging(self):
        for _ in range(2):
            self.server.add(1, self.server.no_runner(JOB))
            self.assert_decision(True, "GitHub had no runner")

    def test_failure_of_a_former_job_counts_until_the_job_passes(self):
        for name in [RUST, DESKTOP]:
            with self.subTest(name):
                self.server = server = Server()
                server.add(1, server.ran(RUST, "success"), server.ran(DESKTOP, "success"))
                server.add(2, server.no_runner(JOB))
                self.assert_decision(True, "GitHub had no runner")
                server.add(3, server.ran(name, "failure"))
                server.add(4, server.no_runner(JOB))
                self.assert_decision(False, "did not pass (failure)")
                server.add(5, server.ran(JOB, "success"))
                self.assert_decision(True, "passed")
                server.add(6, server.no_runner(JOB))
                self.assert_decision(True, "passed before")

    def test_everything_else_blocks(self):
        server = self.server
        cases = {
            "failure": server.ran(JOB, "failure"),
            "time limit": server.ran(JOB, "timed_out"),
            "cancelled while running": server.ran(JOB, "cancelled"),
            "runner lost before the first step": server.job(JOB, "cancelled", runner="GitHub Actions 1",
                                                            message=NO_RUNNER),
            "cancelled by a newer run": server.job(JOB, "cancelled", message=NEWER_RUN),
            "cancelled by a person": server.job(JOB, "cancelled", message="The run was canceled by @somebody."),
            "no annotation yet": server.job(JOB, "cancelled"),
            "skipped": server.job(JOB, "skipped"),
            "still waiting": server.job(JOB, None, status="queued"),
        }
        for number, (name, job) in enumerate(cases.items(), 1):
            with self.subTest(name):
                server.attempts.clear()
                server.add(number, job)
                self.assert_decision(False, "not because of a missing runner")

    def test_missing_and_ambiguous_jobs_block(self):
        self.server.add(1)
        self.assert_decision(False, "found 0 times")
        self.server.add(1, self.server.ran(JOB, "success"), self.server.ran(JOB, "success"))
        self.assert_decision(False, "found 2 times")

    def test_missing_runner_does_not_hide_an_earlier_failure(self):
        for conclusion in ["failure", "timed_out", "cancelled"]:
            for run in [1, 2]:
                with self.subTest(conclusion, run=run):
                    self.server = server = Server()
                    server.add(1, server.ran(JOB, conclusion))
                    server.add(run, server.no_runner(JOB))
                    self.assert_decision(False, f"did not pass ({conclusion})")
                    server.add(run, server.no_runner(JOB))
                    self.assert_decision(False, f"did not pass ({conclusion})")

    def test_later_success_replaces_an_earlier_failure(self):
        server = self.server
        server.add(1, server.ran(JOB, "failure"))
        server.add(1, server.ran(JOB, "success"))
        self.assert_decision(True, "passed")
        server.add(1, server.no_runner(JOB))
        self.assert_decision(True, "passed before")

    def test_repeated_old_results_keep_their_place(self):
        server = self.server
        server.add(1, server.ran(JOB, "success", started=1))
        server.add(2, server.ran(JOB, "failure", started=5))
        # GitHub lists the old success again when only other jobs of that run are repeated.
        server.add(1, server.ran(JOB, "success", started=1))
        server.add(3, server.ran(JOB, "success", started=1))
        self.assert_decision(False, "did not pass (failure)")
        server.add(3, server.no_runner(JOB))
        self.assert_decision(False, "did not pass (failure)")

    def test_failure_counts_when_a_success_started_in_the_same_second(self):
        for name in [JOB, RUST]:
            for conclusions in [("success", "failure"), ("failure", "success")]:
                with self.subTest(name, conclusions=conclusions):
                    self.server = server = Server()
                    for conclusion in conclusions:
                        server.add(1, server.ran(JOB if conclusion == "success" else name, conclusion, started=1))
                    server.add(1, server.no_runner(JOB))
                    self.assert_decision(False, "did not pass (failure)")

    def test_jobs_that_never_ran_are_no_earlier_failure(self):
        self.server.add(1, self.server.job(JOB, "cancelled", message=NEWER_RUN))
        self.server.add(2, self.server.no_runner(JOB))
        self.assert_decision(True, "GitHub had no runner")

    def run_main(self, answers):
        arguments = ["macos_gate.py", "--repository", "owner/name", "--run", "1", "--attempt", "1", "--commit", "abc"]
        output = io.StringIO()
        with mock.patch("sys.argv", arguments), mock.patch("time.sleep") as sleep, \
                mock.patch("macos_gate.check", side_effect=answers) as check, \
                contextlib.redirect_stdout(output), contextlib.redirect_stderr(io.StringIO()):
            try:
                macos_gate.main()
                code = 0
            except SystemExit as error:
                code = error.code
        self.assertEqual(sleep.call_count, check.call_count - 1)
        return code, check.call_count, output.getvalue()

    def test_entries_are_read_line_by_line(self):
        answer = subprocess.CompletedProcess([], 0, stdout='{"id":1}\n{"id":2}\n')
        with mock.patch("subprocess.run", return_value=answer) as run:
            self.assertEqual(macos_gate.github("some/path", ".[]"), [{"id": 1}, {"id": 2}])
        self.assertEqual(run.call_args.args[0], ["gh", "api", "--paginate", "--jq", ".[] | tojson", "some/path"])

    def test_requests_are_repeated_but_not_forever(self):
        error = subprocess.CalledProcessError(1, "gh", stderr="HTTP 502")
        good, bad = (True, "did not run"), (False, "failure")
        code, calls, output = self.run_main([error, bad, good])
        self.assertEqual((code, calls), (0, 3))
        self.assertIn(f"::warning title={JOB}::did not run", output)
        code, calls, output = self.run_main([bad] * macos_gate.TRIES)
        self.assertEqual((code, calls), ("macOS blocks merging", macos_gate.TRIES))
        self.assertIn(f"::error title={JOB}::failure", output)
        self.assertEqual(self.run_main([(True, "passed")]), (0, 1, f"::notice title={JOB}::passed\n"))
        # An old answer does not count after an error.
        self.assertEqual(self.run_main([bad] + [error] * (macos_gate.TRIES - 1)),
                         ("macOS blocks merging", macos_gate.TRIES, ""))


if __name__ == "__main__":
    unittest.main()
