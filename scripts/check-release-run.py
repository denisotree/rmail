#!/usr/bin/env python3
"""Check that a tag's run left only what this project can do without GitHub's Macs.

Reads the run and its jobs, as the GitHub API gives them, and refuses unless
every job passed but those that need a macOS machine and never got one, and
those that wait for them. See docs/release-macos.md.
"""

import json
import sys

# Built and checked on the maintainer's Mac instead.
MAC_JOBS = {
    "Release quality gate / Lint macOS",
    "Release quality gate / Lint iOS",
    "macOS application (Apple silicon)",
    "macOS application (Intel)",
    "iOS app (TestFlight)",
}
# finish-release.yml publishes, and the package check follows a publication.
AFTER_THEM = {"Publish GitHub Release", "Verify the AUR package"}
# Without these a run that never got to its jobs would pass.
REQUIRED = {
    "Release preflight",
    "Release quality gate / Format, lint, and test",
    "Release quality gate / RustSec advisory scan",
}


def problems(run: dict, jobs: list, tag: str, commit: str) -> list:
    found = []
    expected = {
        "event": "push",
        "head_branch": tag,
        "head_sha": commit,
        "path": ".github/workflows/native-platforms.yml",
        "status": "completed",
    }
    for key, value in expected.items():
        if run.get(key) != value:
            found.append(f"the run's {key} is {run.get(key)!r}, not {value!r}")
    names = {job["name"] for job in jobs}
    found.extend(f"{name} is not in the run" for name in sorted(REQUIRED - names))
    for job in jobs:
        name, conclusion = job["name"], job["conclusion"]
        if conclusion == "success":
            if name == "Publish GitHub Release":
                found.append("the run published the release itself")
            continue
        # A job no machine took has no steps. One that ran and failed counts.
        if name in MAC_JOBS and not job.get("steps"):
            continue
        if name in AFTER_THEM and conclusion == "skipped":
            continue
        found.append(f"{name}: {conclusion}")
    return found


def main() -> None:
    run_file, jobs_file, tag, commit = sys.argv[1:]
    with open(run_file, encoding="utf-8") as stream:
        run = json.load(stream)
    with open(jobs_file, encoding="utf-8") as stream:
        jobs = [json.loads(line) for line in stream if line.strip()]
    found = problems(run, jobs, tag, commit)
    if found:
        sys.exit("This run can't be finished by hand:\n" + "\n".join(f"- {line}" for line in found))
    print(f"{len(jobs)} jobs checked: only the ones that need a Mac are missing.")


if __name__ == "__main__":
    main()
