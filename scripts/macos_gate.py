#!/usr/bin/env python3
"""Decide whether macOS allows merging a pull request: passed, or GitHub had no runner for it.

GitHub often finds no macOS runner and cancels the job after a while. Everything else blocks,
including a failure in an earlier attempt for the same commit that no later success has replaced.
"""
import argparse
import json
import subprocess
import sys
import time

# This name must match the job in .github/workflows/rust.yml.
JOB = "macOS aarch64-apple-darwin"
# Until December 2026, two jobs did its work. A commit from before can still have failed in one of them.
FORMER_JOBS = ("Rust aarch64-apple-darwin", "Desktop aarch64-apple-darwin")
# GitHub does not document this text. If it changes, the check blocks instead of letting errors pass.
NO_RUNNER = "The job was not acquired by Runner"
TRIES = 4
PAUSE = 10


def github(path, items):
    """All entries of a list in the REST API, across all pages."""
    result = subprocess.run(["gh", "api", "--paginate", "--jq", f"{items} | tojson", path],
                            check=True, capture_output=True, encoding="utf-8", timeout=30)
    return [json.loads(line) for line in result.stdout.splitlines()]


def ran(job):
    return bool(job["runner_name"] or job["steps"])


def had_no_runner(job, annotations):
    """The same fields describe jobs cancelled by a person or a newer run; only the annotation tells."""
    return job["conclusion"] == "cancelled" and not ran(job) and any(
        entry["annotation_level"] == "failure" and entry["message"].startswith(NO_RUNNER)
        for entry in annotations(job["id"]))


def last_results(history):
    """The last job that ran, or the last one of each former job that ran after it."""
    last = {}
    # GitHub counts whole seconds. Of two jobs from the same second, a failure is the later one.
    for job in sorted(filter(ran, history), key=lambda job: (job["started_at"], job["conclusion"] != "success")):
        if job["name"] == JOB:
            last = {JOB: job}
        elif job["name"] in FORMER_JOBS:
            last[job["name"]] = job
    return last


def judge(current, history, annotations):
    """Return whether the job allows merging, and why.

    current: jobs of this attempt; history: jobs of all attempts and runs for the same commit.
    """
    jobs = [job for job in current if job["name"] == JOB]
    if len(jobs) != 1:
        return False, f"found {len(jobs)} times instead of once"
    job = jobs[0]
    passed = job["conclusion"] == "success"
    if not passed and not had_no_runner(job, annotations):
        return False, f"{job['conclusion'] or job['status']}, not because of a missing runner"
    # A new attempt repeats the results it keeps, with their original start.
    last = last_results(history)
    for earlier in last.values():
        if earlier["conclusion"] != "success":
            return False, (f"the last job that ran for this commit did not pass "
                           f"({earlier['conclusion'] or earlier['status']}): {earlier['html_url']}")
    if passed:
        return True, "passed"
    if JOB in last:
        return True, f"no runner this time, but passed before: {last[JOB]['html_url']}"
    return True, "did not run, GitHub had no runner"


def check(repository, run, attempt, commit, fetch=github):
    base = f"repos/{repository}/actions"
    current = fetch(f"{base}/runs/{run}/attempts/{attempt}/jobs?per_page=100", ".jobs[]")
    runs = fetch(f"{base}/workflows/rust.yml/runs?event=pull_request&head_sha={commit}&per_page=100",
                 ".workflow_runs[]")
    history = [job for number in sorted({run} | {entry["id"] for entry in runs})
               for job in fetch(f"{base}/runs/{number}/jobs?filter=all&per_page=100", ".jobs[]")]

    def annotations(job):
        return fetch(f"repos/{repository}/check-runs/{job}/annotations?per_page=100", ".[]")

    return judge(current, history, annotations)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--repository", required=True)
    parser.add_argument("--run", required=True, type=int)
    parser.add_argument("--attempt", required=True, type=int)
    parser.add_argument("--commit", required=True, help="head of the pull request, not the merge commit")
    arguments = parser.parse_args()
    result = None
    # Annotations can arrive late, and requests can fail.
    for remaining in reversed(range(TRIES)):
        try:
            result = check(arguments.repository, arguments.run, arguments.attempt, arguments.commit)
            if result[0]:
                break
        except (subprocess.SubprocessError, ValueError) as error:
            result = None
            print(f"Request failed: {error} {getattr(error, 'stderr', None) or ''}", file=sys.stderr)
        if remaining:
            time.sleep(PAUSE)
    if result:
        allowed, reason = result
        level = "error" if not allowed else "notice" if reason == "passed" else "warning"
        print(f"::{level} title={JOB}::{reason}")
    if not result or not result[0]:
        sys.exit("macOS blocks merging")


if __name__ == "__main__":
    main()
