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

# These names must match the jobs in .github/workflows/rust.yml.
JOBS = ("Rust aarch64-apple-darwin", "Desktop aarch64-apple-darwin")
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


def judge(name, current, history, annotations):
    """Return whether the job allows merging, and why.

    current: jobs of this attempt; history: jobs of all attempts and runs for the same commit.
    """
    jobs = [job for job in current if job["name"] == name]
    if len(jobs) != 1:
        return False, f"found {len(jobs)} times instead of once"
    job = jobs[0]
    if job["conclusion"] == "success":
        return True, "passed"
    if not had_no_runner(job, annotations):
        return False, f"{job['conclusion'] or job['status']}, not because of a missing runner"
    # A new attempt repeats the results it keeps, with their original start.
    earlier = [job for job in history if job["name"] == name and ran(job)]
    if not earlier:
        return True, "did not run, GitHub had no runner"
    last = max(earlier, key=lambda job: job["started_at"])
    if last["conclusion"] == "success":
        return True, f"no runner this time, but passed before: {last['html_url']}"
    return False, (f"no runner this time, and the last job that ran for this commit did not pass "
                   f"({last['conclusion'] or last['status']}): {last['html_url']}")


def check(repository, run, attempt, commit, fetch=github):
    base = f"repos/{repository}/actions"
    current = fetch(f"{base}/runs/{run}/attempts/{attempt}/jobs?per_page=100", ".jobs[]")
    runs = fetch(f"{base}/workflows/rust.yml/runs?event=pull_request&head_sha={commit}&per_page=100",
                 ".workflow_runs[]")
    history = [job for number in sorted({run} | {entry["id"] for entry in runs})
               for job in fetch(f"{base}/runs/{number}/jobs?filter=all&per_page=100", ".jobs[]")]

    def annotations(job):
        return fetch(f"repos/{repository}/check-runs/{job}/annotations?per_page=100", ".[]")

    return {name: judge(name, current, history, annotations) for name in JOBS}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--repository", required=True)
    parser.add_argument("--run", required=True, type=int)
    parser.add_argument("--attempt", required=True, type=int)
    parser.add_argument("--commit", required=True, help="head of the pull request, not the merge commit")
    arguments = parser.parse_args()
    results = {}
    # Annotations can arrive late, and requests can fail.
    for remaining in reversed(range(TRIES)):
        try:
            results = check(arguments.repository, arguments.run, arguments.attempt, arguments.commit)
            if all(allowed for allowed, _ in results.values()):
                break
        except (subprocess.SubprocessError, ValueError) as error:
            results = {}
            print(f"Request failed: {error} {getattr(error, 'stderr', None) or ''}", file=sys.stderr)
        if remaining:
            time.sleep(PAUSE)
    for name, (allowed, reason) in results.items():
        level = "error" if not allowed else "notice" if reason == "passed" else "warning"
        print(f"::{level} title={name}::{reason}")
    if not results or not all(allowed for allowed, _ in results.values()):
        sys.exit("macOS blocks merging")


if __name__ == "__main__":
    main()
