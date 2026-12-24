#!/usr/bin/env python3
"""When the two release checks run, what the benchmarks compare, and whether both passed for a commit.

Usage:
    scripts/release-checks.py plan [--event EVENT] [--head-ref BRANCH] PATHSPEC…
    scripts/release-checks.py base --head REV [--event EVENT] [--head-ref BRANCH] [--onto REV]
    scripts/release-checks.py results --repo OWNER/NAME --sha SHA --ref REF
    scripts/release-checks.py --self-test

The release checks are `build-native.yml` and `benchmarks.yml`. ``plan``
prints ``run=true`` or ``run=false`` for ``$GITHUB_OUTPUT``. On
``pull_request`` they run for a ``release/`` branch, when a file of PATHSPEC
changed, and when the ``[profile]`` tables of the root ``Cargo.toml`` did:
these change what the checks measure. Every other event runs them. ``HEAD`` is
the merge commit of the pull request, its first parent the base. The workflows'
own `paths` come first: a ``release/`` pull request starts them when it changes
one of the listed files, as a version bump does.

``base`` prints ``base=SHA``, the commit the benchmarks compare ``--head``
with. What may be published is compared with the last release, so that no
regression merged since can pass: a ``release/`` pull request, a run started by
hand, and a push to main, unless the version of the head is published from an
earlier commit. Any other pull request is compared with its merge base with
``--onto``, any other push with ``--onto``, the commit it went on top of.

The last release is the highest published version, other than the head's own,
whose tag is behind the head. A tag alone proves no release: it is pushed before
the checks of `publish.yml`, which may stop. That workflow publishes the
launcher after every other package, so a version of the launcher on npm went out
whole. Prereleases do not count. Without a last release, or without an answer
from npm, ``base`` exits 1. Needs the tags and the whole history.

``results`` asks GitHub for the runs of both workflows on exactly SHA and
exits 1 unless the newest run of each succeeded. Runs for a pull request do
not count: they test its merge commit, not SHA. REF, a branch or tag at SHA,
goes into the commands that start a missing run. Needs `gh`.
"""

from __future__ import annotations

import argparse
import http.client
import json
import pathlib
import re
import subprocess
import sys
import tomllib
import urllib.request
from collections.abc import Callable

ROOT = pathlib.Path(__file__).resolve().parent.parent
WORKFLOWS = {"Build Native": "build-native.yml", "Benchmarks": "benchmarks.yml"}
RUNNING = "not finished"
# The launcher, the last package `publish.yml` publishes.
REGISTRY = "https://registry.npmjs.org/@lute-lang%2flute"


def git(*args: str) -> str:
    return subprocess.run(["git", *args], cwd=ROOT, check=True, stdout=subprocess.PIPE, text=True).stdout


def reason(event: str, head_ref: str, changed: list[str], profiles: tuple[object, object]) -> str | None:
    """Why the checks run, or None when they do not."""
    if event != "pull_request":
        return f"the event is {event}"
    if head_ref.startswith("release/"):
        return f"{head_ref} is a release branch"
    if changed:
        return f"{', '.join(changed)} changed"
    if profiles[0] != profiles[1]:
        return "[profile] of Cargo.toml changed"
    return None


def plan(event: str, head_ref: str, pathspecs: list[str]) -> int:
    changed: list[str] = []
    profiles: tuple[object, object] = (None, None)
    if event == "pull_request":
        changed = git("diff", "--name-only", "--no-renames", "HEAD^1", "HEAD", "--", *pathspecs).splitlines()
        before, after = (tomllib.loads(git("show", f"{rev}:Cargo.toml")).get("profile") for rev in ("HEAD^1", "HEAD"))
        profiles = (before, after)
    why = reason(event, head_ref, changed, profiles)
    print(f"release-checks: {'run: ' + why if why else 'nothing here changes the result'}", file=sys.stderr)
    print(f"run={'true' if why else 'false'}")
    return 0


def published_versions() -> set[str]:
    """Every version of the launcher on npm."""
    # The short form of the document: the versions without their readmes.
    request = urllib.request.Request(REGISTRY, headers={"Accept": "application/vnd.npm.install-v1+json"})
    try:
        with urllib.request.urlopen(request, timeout=30) as answer:
            return set(json.load(answer)["versions"])
    except (OSError, http.client.HTTPException, ValueError, KeyError) as error:
        sys.exit(f"::error title=npm did not name the published versions::{REGISTRY}: {error!r}")


def choose_base(
    event: str, head_ref: str, head: str, own: str, tags: dict[str, str], published: Callable[[], set[str]]
) -> tuple[str | None, str]:
    """The commit of the last release, or None for `--onto`, and why that one.

    `own` is the version of `head`, `tags` the commit of every tag reachable from it.
    """
    if event == "pull_request" and not head_ref.startswith("release/"):
        return None, "the merge base of the pull request"
    versions = published()
    # A tag on the head does not count: that commit is the one to publish.
    behind = {tag: commit for tag, commit in tags.items() if commit != head}
    if event == "push":
        if own in versions and f"v{own}" in behind:
            return None, f"the commit before the push; {own} is published from an earlier commit"
        why = f"{own} is not published from an earlier commit"
    else:
        why = f"{head_ref} is a release branch" if event == "pull_request" else f"the event is {event}"
    releases = [v for v in versions - {own} if re.fullmatch(r"\d+\.\d+\.\d+", v) and f"v{v}" in behind]
    if not releases:
        sys.exit(f"::error title=No release to compare with::{why}, but no other published version has its tag behind {head}")
    last = max(releases, key=lambda version: [int(number) for number in version.split(".")])
    return behind[f"v{last}"], f"the last release, {last}; {why}"


def base(event: str, head_ref: str, head: str, onto: str) -> int:
    commit = git("rev-parse", f"{head}^{{commit}}").strip()
    own = tomllib.loads(git("show", f"{commit}:Cargo.toml"))["workspace"]["package"]["version"]
    # An annotated tag names its commit in the third field, a plain one in the second.
    form = "--format=%(refname:strip=2) %(objectname) %(*objectname)"
    rows = [row.split() for row in git("for-each-ref", "--merged", commit, form, "refs/tags/v*").splitlines()]
    release, why = choose_base(event, head_ref, commit, own, {row[0]: row[-1] for row in rows}, published_versions)
    sha = release or git("merge-base", onto, commit).strip()
    print(f"release-checks: compare {commit} with {sha}: {why}", file=sys.stderr)
    print(f"base={sha}")
    return 0


def fault(runs: list[dict]) -> str | None:
    """What is wrong with the runs of one workflow on one commit, or None."""
    counted = [run for run in runs if run["event"] != "pull_request"]
    if not counted:
        return "no run"
    newest = max(counted, key=lambda run: run["run_number"])
    if newest["status"] != "completed":
        return f"{RUNNING} ({newest['status']}): {newest['html_url']}"
    if newest["conclusion"] != "success":
        return f"{newest['conclusion']}: {newest['html_url']}"
    return None


def results(repo: str, sha: str, ref: str) -> int:
    failed = False
    for name, workflow in WORKFLOWS.items():
        url = f"repos/{repo}/actions/workflows/{workflow}/runs?head_sha={sha}&per_page=100"
        answer = subprocess.run(["gh", "api", url], check=True, stdout=subprocess.PIPE, text=True).stdout
        wrong = fault(json.loads(answer)["workflow_runs"])
        if wrong is None:
            print(f"{name}: success on {sha}")
            continue
        failed = True
        print(f"::error title={name} has not passed on this commit::{sha}: {wrong}")
        if not wrong.startswith(RUNNING):
            print(f"  gh workflow run {workflow} --repo {repo} --ref {ref}")
    if failed:
        print("Nothing is published. Wait for a run that has not finished; start any other with the command above")
        print(f"({ref} must point at {sha}). When both have succeeded, re-run this workflow.")
    return 1 if failed else 0


def self_test() -> int:
    failures = []

    def expect(name: str, got: object, wanted: object) -> None:
        if got != wanted:
            failures.append(f"{name}: expected {wanted}, got {got}")

    same = ({"dev": {}}, {"dev": {}})
    for name, args, wanted in [
        ("push", ("push", "", [], same), True),
        ("dispatch", ("workflow_dispatch", "", [], same), True),
        ("release branch", ("pull_request", "release/1.2.3", [], same), True),
        ("ordinary pull request", ("pull_request", "fix/release/a", [], same), False),
        ("a listed file", ("pull_request", "fix/a", ["rust-toolchain.toml"], same), True),
        ("profile", ("pull_request", "fix/a", [], ({"dev": {}}, {"dev": {"debug": 0}})), True),
        ("first profile", ("pull_request", "fix/a", [], (None, {"dev": {}})), True),
    ]:
        expect(name, reason(*args) is not None, wanted)

    def run(number: int, conclusion: str | None, event: str = "push") -> dict:
        status = "completed" if conclusion else "in_progress"
        return {"run_number": number, "event": event, "status": status, "conclusion": conclusion, "html_url": "url"}

    for name, runs, wanted in [
        ("success", [run(1, "success")], None),
        ("none", [], "no run"),
        ("pull request only", [run(1, "success", "pull_request")], "no run"),
        ("failure", [run(1, "failure")], "failure: url"),
        ("cancelled", [run(1, "cancelled")], "cancelled: url"),
        ("skipped", [run(1, "skipped")], "skipped: url"),
        ("running", [run(1, None)], "not finished (in_progress): url"),
        ("passed later", [run(2, "success", "workflow_dispatch"), run(1, "failure")], None),
        ("failed later", [run(1, "success"), run(2, "failure", "workflow_dispatch")], "failure: url"),
    ]:
        expect(name, fault(runs), wanted)

    def no_registry() -> set[str]:
        raise AssertionError("asked npm")

    # The commits are named by letters, in the order of main.
    old = {"v1.0.0": "b"}
    red = {**old, "v1.1.0": "d"}
    for name, args, versions, wanted in [
        ("a release pull request", ("pull_request", "release/1.1.0", "d", "1.1.0", old), {"1.0.0"}, "b"),
        ("an ordinary pull request", ("pull_request", "fix/a", "d", "1.1.0", old), None, None),
        ("a run by hand", ("workflow_dispatch", "", "e", "1.1.0", old), {"1.0.0"}, "b"),
        ("a push after a release", ("push", "", "c", "1.0.0", old), {"1.0.0"}, None),
        ("a version bump", ("push", "", "d", "1.1.0", old), {"1.0.0"}, "b"),
        ("a push after a version bump", ("push", "", "e", "1.1.0", old), {"1.0.0"}, "b"),
        ("a tagged version bump", ("push", "", "d", "1.1.0", red), {"1.0.0"}, "b"),
        ("a published head", ("push", "", "d", "1.1.0", red), {"1.0.0", "1.1.0"}, "b"),
        ("a push after a tagged bump that was not published", ("push", "", "e", "1.1.0", red), {"1.0.0"}, "b"),
        ("the bump after a version that was not published", ("push", "", "f", "1.1.1", red), {"1.0.0"}, "b"),
        ("a run by hand after such a version", ("workflow_dispatch", "", "f", "1.1.1", red), {"1.0.0"}, "b"),
        ("numbers, not text", ("push", "", "z", "1.11.0", {"v1.9.0": "b", "v1.10.0": "c"}), {"1.9.0", "1.10.0"}, "c"),
        ("a prerelease", ("push", "", "z", "1.1.0", {**old, "v1.1.0-rc.1": "c"}), {"1.0.0", "1.1.0-rc.1"}, "b"),
        ("a release of another branch", ("push", "", "z", "1.0.1", old), {"1.0.0", "2.0.0"}, "b"),
        ("no tag", ("push", "", "d", "1.1.0", {}), {"1.0.0"}, "exit"),
        ("no published version", ("workflow_dispatch", "", "d", "1.1.0", red), set(), "exit"),
        ("only its own version", ("workflow_dispatch", "", "c", "1.0.0", old), {"1.0.0"}, "exit"),
    ]:
        try:
            got = choose_base(*args, no_registry if versions is None else lambda: versions)[0]
        except SystemExit:
            got = "exit"
        expect(f"base of {name}", got, wanted)
    for failure in failures:
        print(f"release-checks self-test: FAIL {failure}", file=sys.stderr)
    print(f"release-checks self-test: {'FAILED' if failures else 'OK'}")
    return 1 if failures else 0


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--self-test", action="store_true", help="check every decision on synthetic input, then exit")
    commands = parser.add_subparsers(dest="command")
    planner = commands.add_parser("plan")
    planner.add_argument("--event", default="push", help="the GitHub event (default: push)")
    planner.add_argument("--head-ref", default="", help="the branch of the pull request")
    planner.add_argument("pathspecs", nargs="+", metavar="PATHSPEC")
    chooser = commands.add_parser("base")
    chooser.add_argument("--head", required=True, help="the commit to measure")
    chooser.add_argument("--event", default="push", help="the GitHub event (default: push)")
    chooser.add_argument("--head-ref", default="", help="the branch of the pull request")
    chooser.add_argument("--onto", default="", help="the target of the pull request, or the commit before the push")
    checker = commands.add_parser("results")
    for option in ("--repo", "--sha", "--ref"):
        checker.add_argument(option, required=True)
    args = parser.parse_args(argv)
    if args.self_test:
        return self_test()
    if args.command == "plan":
        return plan(args.event, args.head_ref, args.pathspecs)
    if args.command == "base":
        return base(args.event, args.head_ref, args.head, args.onto)
    if args.command == "results":
        return results(args.repo, args.sha, args.ref)
    parser.error("plan, base, results or --self-test")


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
