#!/usr/bin/env python3
"""The parts CI runs the Rust tests in, and the check that they cover every test.

Usage:
    scripts/rust-tests.py plan [--event EVENT] [--base REV]
    scripts/rust-tests.py verify DIR [--event EVENT] [--crates "a b …"] [--workspace LIST]
    scripts/rust-tests.py --self-test

``plan`` prints ``name=value`` lines for ``$GITHUB_OUTPUT``: ``crates`` (the
crates to check), ``scope`` (their cargo arguments, one per line of a JSON
string) and ``tests`` (the job matrix: one row per part with work to do, with
its nextest and its doctest arguments). On ``pull_request`` the crates are
those the diff ``BASE..HEAD`` reaches: the crates it touches or whose tests
read a file it touches (``READS``), everything that depends on them, and what
tests against those. A changed file this script knows nothing about selects
the whole workspace, as does every other event.

``verify`` reads ``DIR/<part>.json``, the ``cargo nextest list
--message-format json`` output of each part, and exits 1 unless every test
binary of ``--crates`` was listed and every test in them is run by exactly one
part. Tests that inject an error (``INJECTED``) run on every event except
``pull_request``, where they are counted as held back. ``--workspace`` compares
the total with a plain ``cargo nextest list --workspace`` as well.

Exit 2 is a usage error. ``--self-test`` checks both on synthetic input.
"""

from __future__ import annotations

import argparse
import json
import pathlib
import re
import subprocess
import sys
import tomllib

ROOT = pathlib.Path(__file__).resolve().parent.parent

# Tests that break something on purpose to prove that a checker notices, by crate.
INJECTED = {
    "lute-bench": r"^contract::comparator_accepts_110_and_rejects_111$",
    "lute-cli": r"^cli_grammar::rule_\d+_catches_",
}
_INJECTED = " | ".join(f"(package(={crate}) & test(/{tests}/))" for crate, tests in INJECTED.items())
# The resumable-runtime tests, most of the workspace's test time. Their snapshot
# tests, about equal in time, run in parts of their own, two in each: on a
# slow runner every further test adds about 25 seconds to a part.
_RUNTIME = "kind(test) & test(/^runtime_step::/)"
_SNAPSHOTS = f"{_RUNTIME} & test(/_input_points_[0-9]+$/)"
_SNAPSHOT_PARTS = {
    f"cli-snapshots-{part}": ({"lute-cli"}, ["--test", "integration"], f"{_RUNTIME} & test(/_input_points_({2 * part - 2}|{2 * part - 1})$/)")
    for part in range(1, 9)
}

# part -> (its crates, or None for every crate no other part names; extra arguments; filterset).
# Compiling is most of a part's time, so parts differ in what they compile: `lute-cli`
# by test binary, `check` without the crates above `lute-check`, `tools` with those
# that need the whole chain.
PARTS: dict[str, tuple[set[str] | None, list[str], str]] = {
    **_SNAPSHOT_PARTS,
    "cli-runtime": ({"lute-cli"}, ["--test", "integration"], f"({_RUNTIME}) and not ({_SNAPSHOTS})"),
    "cli": ({"lute-cli"}, ["--test", "integration"], f"not ({_RUNTIME}) and not ({_INJECTED})"),
    "cli-units": ({"lute-cli"}, ["--lib", "--bins"], "all()"),
    "check": (
        {"lute-cel", "lute-check", "lute-core-span", "lute-ir", "lute-manifest", "lute-scratch", "lute-semantic", "lute-syntax", "lute-test-vocab"},
        [],
        "all()",
    ),
    "tools": ({"lute-bench", "lute-lint", "lute-load", "lute-lsp", "lute-resolve"}, [], f"not ({_INJECTED})"),
    "crates": (None, [], "all()"),
    "injected": (set(INJECTED), ["--test", "integration"], _INJECTED),
}

# Files a crate's tests or build read outside its own directory, dependencies
# aside. A file may match several rows; each adds its crate.
READS = [
    ("lute-cli", r"(docs/design|docs/proposals|conformance|packages/website/src/content/docs)/"),
    # The diagnostic registry test scans every crate's sources.
    ("lute-cli", r"crates/[^/]+/src/"),
    ("lute-cli", r"crates/lute-runtime-wasm/tests/fixtures/"),
    ("lute-compile", r"(conformance|schemas)/"),
    ("lute-model", r"conformance/"),
    ("lute-syntax", r"conformance/(cel-facts|choice-basic|command-lifecycle|hub-once-exit)/"),
    ("lute-trace", r"crates/[^/]+/Cargo\.toml$"),
    ("lute-bench", r"scripts/compare-bench\.py$"),
]
# Files no crate reads. `docs/examples` is not here: nearly every crate reads it.
UNREAD = re.compile(
    r"[^/]+\.md$|(bun\.lock|package\.json|renovate\.json|LICENSE|\.writing-baseline\.json)$"
    r"|docs/[^/]+\.(md|html)$"
    r"|docs/(architecture-tables|conformance-catalog|context-map|documents-by-role|editors|event-contract"
    r"|example-games|handbook|linting-rules|modules|player|runtime|rust-coding-rules|schema-catalog"
    r"|superpowers|versioning|vocabulary)/"
    r"|(\.canon|editors|examples|packages|review)/"
    r"|tree-sitter-lute/(grammar\.js$|queries/|src/|test/)"
    r"|scripts/(?!rust-tests\.py$)"
)


def manifests() -> dict[str, dict]:
    """Every workspace crate (its directory is its name) -> its parsed manifest."""
    return {p.parent.name: tomllib.loads(p.read_text(encoding="utf-8")) for p in sorted(ROOT.glob("crates/*/Cargo.toml"))}


def dependents(crates: dict[str, dict], sections: tuple[str, ...]) -> dict[str, set[str]]:
    """crate -> the workspace crates that name it in one of ``sections``."""
    out: dict[str, set[str]] = {name: set() for name in crates}
    for name, manifest in crates.items():
        for table in [manifest, *manifest.get("target", {}).values()]:
            for section in sections:
                for dependency in table.get(section, {}):
                    if dependency in out:
                        out[dependency].add(name)
    return out


def affected(files: list[str], crates: dict[str, dict]) -> set[str]:
    """The crates to check when ``files`` changed."""
    changed: set[str] = set()
    for file in files:
        hit = {crate for crate, pattern in READS if re.match(pattern, file)}
        parts = file.split("/")
        if parts[0] == "crates":
            if len(parts) < 3 or parts[1] not in crates:
                return set(crates)
            hit.add(parts[1])
        if not hit and not UNREAD.match(file):
            print(f"rust-tests: whole workspace, for {file}", file=sys.stderr)
            return set(crates)
        changed |= hit
    uses = dependents(crates, ("dependencies", "build-dependencies"))
    queue = list(changed)
    while queue:
        new = uses[queue.pop()] - changed
        changed |= new
        queue += new
    tests_with = dependents(crates, ("dev-dependencies",))
    return changed.union(*(tests_with[crate] for crate in changed))


def part_crates(part: str, scope: set[str]) -> set[str]:
    own = PARTS[part][0]
    if own is None:
        return scope - set().union(*(p[0] for name, p in PARTS.items() if p[0] is not None and name != "injected"))
    return scope & own


def packages(crates: set[str]) -> str:
    return "\n".join(arg for crate in sorted(crates) for arg in ("-p", crate))


def matrix(event: str, scope: set[str]) -> list[dict[str, str]]:
    """One row per part with work: its nextest arguments, and those of its doctests ("" for none)."""
    rows = []
    for part, (_, extra, filterset) in PARTS.items():
        crates = part_crates(part, scope)
        if not crates or (part == "injected" and event == "pull_request"):
            continue
        # Doctests go with the unit tests of their library.
        libraries = set() if "--test" in extra else {name for name in crates if (ROOT / "crates" / name / "src/lib.rs").exists()}
        rows.append({"part": part, "args": "\n".join([packages(crates), *extra, "-E", filterset]), "doc": packages(libraries)})
    return rows


def plan(event: str, base: str) -> int:
    crates = manifests()
    scope = set(crates)
    if event == "pull_request":
        diff = ["git", "-c", "core.quotepath=false", "diff", "--name-only", "--no-renames", base, "HEAD"]
        scope = affected(subprocess.run(diff, cwd=ROOT, check=True, capture_output=True, text=True).stdout.splitlines(), crates)
    print(f"rust-tests: {len(scope)}/{len(crates)} crates", file=sys.stderr)

    print(f"crates={' '.join(sorted(scope))}")
    print(f"scope={json.dumps('--workspace' if scope == set(crates) else packages(scope))}")
    print(f"tests={json.dumps(matrix(event, scope))}")
    return 0


def binaries(name: str, manifest: dict) -> set[tuple[str, str, str]]:
    """The test binaries `cargo test -p name` builds, as (crate, kind, target)."""
    directory = ROOT / "crates" / name
    out = {(name, "test", test["name"]) for test in manifest.get("test", [])}
    if (directory / "src/lib.rs").exists():
        out.add((name, "lib", ""))
    bins = {b["name"]: b for b in manifest.get("bin", [])}
    if (directory / "src/main.rs").exists() and not any(b.get("path", "src/main.rs") == "src/main.rs" for b in bins.values()):
        bins[name] = {}
    return out | {(name, "bin", b) for b, table in bins.items() if "required-features" not in table}


def coverage(lists: dict[str, dict], expected: set[tuple[str, str, str]], event: str) -> tuple[list[str], dict[str, int]]:
    """Every fault of the listed parts, and the number of tests per part."""
    listed: set[tuple[str, str, str]] = set()
    runs: dict[tuple[str, str, str, str], list[str]] = {}
    for part, listing in lists.items():
        for suite in listing["rust-suites"].values():
            if suite.get("status") == "skipped":
                continue
            kind = suite["kind"]
            binary = (suite["package-name"], kind, "" if kind == "lib" else suite["binary-name"])
            listed.add(binary)
            for test, case in suite["testcases"].items():
                parts = runs.setdefault((*binary, test), [])
                if case["filter-match"]["status"] == "matches":
                    parts.append(part)
    out = [f"no part lists the {kind} tests of {crate} {name}".rstrip() for crate, kind, name in sorted(expected - listed)]
    count = {"listed": len(runs), "held back": 0, **{part: 0 for part in lists}}
    for (crate, kind, name, test), parts in sorted(runs.items()):
        for part in parts:
            count[part] += 1
        if len(parts) > 1:
            out.append(f"{crate} {test}: run by {', '.join(parts)}")
        elif not parts:
            if event == "pull_request" and kind == "test" and crate in INJECTED and re.search(INJECTED[crate], test):
                count["held back"] += 1
            else:
                out.append(f"{crate} {kind} {name} {test}: run by no part")
    return out, count


def verify(directory: pathlib.Path, event: str, names: str | None, workspace: pathlib.Path | None) -> int:
    crates = manifests()
    scope = set(crates) if names is None else set(names.split())
    lists = {path.stem: json.loads(path.read_text(encoding="utf-8")) for path in sorted(directory.glob("*.json"))}
    expected = set().union(*(binaries(name, crates[name]) for name in scope))
    out, count = coverage(lists, expected, event)
    if workspace is not None:
        whole = json.loads(workspace.read_text(encoding="utf-8"))["test-count"]
        if whole != count["listed"]:
            out.append(f"the workspace lists {whole} tests, the parts {count['listed']}")
    for fault in out:
        print(f"rust-tests: {fault}")
    parts = " + ".join(f"{part} {number}" for part, number in count.items() if part != "listed")
    print(f"rust-tests: {'FAILED' if out else 'OK'}: {count['listed']} tests in {len(scope)} crates = {parts}")
    return 1 if out else 0


def self_test() -> int:
    failures = []

    def expect(name: str, got: object, wanted: object) -> None:
        if got != wanted:
            failures.append(f"{name}: expected {wanted}, got {got}")

    crates = {
        "lute-bench": {"dependencies": {"lute-cli": {}}},
        "lute-cli": {"dependencies": {"lute-check": {}}},
        "lute-check": {"dev-dependencies": {"lute-scratch": {}}},
        "lute-scratch": {},
        "lute-lsp": {"dependencies": {"lute-check": {}}},
    }
    for name, files, wanted in [
        ("nothing read", ["docs/player/a.md", "packages/x/b.ts", "CHANGELOG.md"], set()),
        ("dependents", ["crates/lute-check/tests/a.rs"], {"lute-check", "lute-cli", "lute-lsp", "lute-bench"}),
        ("tests against it", ["crates/lute-scratch/tests/a.rs"], {"lute-scratch", "lute-check"}),
        ("a reader", ["docs/design/a.tsv"], {"lute-cli", "lute-bench"}),
        ("sources are scanned", ["crates/lute-lsp/src/lib.rs"], {"lute-lsp", "lute-cli", "lute-bench"}),
        ("unknown file", ["docs/player/a.md", "new/file"], set(crates)),
        ("examples", ["docs/examples/a.lute"], set(crates)),
        ("removed crate", ["crates/gone/src/lib.rs"], set(crates)),
        ("workflow", [".github/workflows/test.yml"], set(crates)),
    ]:
        expect(name, affected(files, crates), wanted)

    planted = "cli_grammar::rule_1_catches_x"

    def listing(runs: dict[str, bool], kind: str = "test") -> dict:
        cases = {test: {"filter-match": {"status": "matches" if run else "mismatch"}} for test, run in runs.items()}
        name = "integration" if kind == "test" else "lute_cli"
        return {"rust-suites": {"s": {"package-name": "lute-cli", "kind": kind, "binary-name": name, "status": "listed", "testcases": cases}}}

    binary = {("lute-cli", "test", "integration")}
    first, second = listing({"a": True, "b": False}), listing({"a": False, "b": True})
    for name, lists, expected, event, wanted in [
        ("complete", {"x": first, "y": second}, binary, "push", 0),
        ("dropped part", {"x": first}, binary, "push", 1),
        ("dropped binary", {"x": first, "y": second}, binary | {("lute-cli", "lib", "")}, "push", 1),
        ("no part", {}, binary, "push", 1),
        ("run twice", {"x": first, "y": listing({"a": True, "b": True})}, binary, "push", 1),
        ("held back", {"x": listing({planted: False})}, binary, "pull_request", 0),
        ("held back on main", {"x": listing({planted: False})}, binary, "push", 1),
    ]:
        expect(name, len(coverage(lists, expected, event)[0]), wanted)
    whole = set(manifests())
    expect("parts of a pull request", [row["part"] for row in matrix("pull_request", whole)], [part for part in PARTS if part != "injected"])
    expect("parts on main", [row["part"] for row in matrix("push", whole)], list(PARTS))
    documented = [arg for row in matrix("push", whole) for arg in row["doc"].split("\n") if arg not in ("", "-p")]
    libraries = [name for name in sorted(whole) if (ROOT / "crates" / name / "src/lib.rs").exists()]
    expect("the doctests of each library once", sorted(documented), libraries)
    for failure in failures:
        print(f"rust-tests self-test: FAIL {failure}", file=sys.stderr)
    print(f"rust-tests self-test: {'FAILED' if failures else 'OK'}")
    return 1 if failures else 0


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--self-test", action="store_true", help="check the selection and the coverage check, then exit")
    commands = parser.add_subparsers(dest="command")
    planner = commands.add_parser("plan")
    planner.add_argument("--base", default="HEAD^1", help="what HEAD is compared with (default: its first parent)")
    verifier = commands.add_parser("verify")
    verifier.add_argument("directory", type=pathlib.Path)
    verifier.add_argument("--crates", help="the planned crates (default: the whole workspace)")
    verifier.add_argument("--workspace", type=pathlib.Path, help="a `cargo nextest list --workspace` JSON to compare with")
    for command in (planner, verifier):
        command.add_argument("--event", default="push", help="the GitHub event (default: push)")
    args = parser.parse_args(argv)
    if args.self_test:
        return self_test()
    if args.command == "plan":
        return plan(args.event, args.base)
    if args.command == "verify":
        return verify(args.directory, args.event, args.crates, args.workspace)
    parser.error("plan, verify or --self-test")


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
