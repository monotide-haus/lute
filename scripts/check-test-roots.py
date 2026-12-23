#!/usr/bin/env python3
"""Check that every integration test file is part of its crate's test binary.

Usage:
    scripts/check-test-roots.py [ROOT]
    scripts/check-test-roots.py --self-test

The integration tests of a crate are one binary, ``tests/integration.rs``,
which names each file beside it as a module. The crate manifest turns target
discovery off (``autotests = false``), so cargo neither builds nor reports a
file the root does not name: its tests would silently never run. For every
crate under ROOT (default: this checkout) with ``tests/*.rs``, this script
checks that

- the manifest has ``autotests = false`` and ``[[test]] name = "integration"``
  as its only test target, on the default path and run by default;
- the root names every ``tests/*.rs`` file and every ``tests/*/mod.rs``
  directory as a plain ``mod name;``, with no attribute that could leave it
  out, and names nothing else.

Prints one line per fault and exits 1 if there is any; exit 0 means none, 2 a
usage or parse error. ``--self-test`` checks the comparison on synthetic
crates and exits 0 when every case passes.
"""

from __future__ import annotations

import argparse
import pathlib
import re
import sys
import tomllib

ROOT = pathlib.Path(__file__).resolve().parent.parent
TARGET = "integration"
MODULE = re.compile(r"mod ([A-Za-z_][A-Za-z0-9_]*);")


def faults(manifest: dict, root: str | None, modules: set[str]) -> list[str]:
    """Every fault of one crate: its parsed ``manifest``, the text of its test
    ``root`` (``None`` when there is none) and the ``modules`` found on disk."""
    out: list[str] = []
    if manifest.get("package", {}).get("autotests") is not False:
        out.append("Cargo.toml: `[package]` lacks `autotests = false`")
    if manifest.get("test", []) != [{"name": TARGET}]:
        out.append(f'Cargo.toml: the only `[[test]]` must be `name = "{TARGET}"`, with no other key')
    if root is None:
        return [*out, f"tests/{TARGET}.rs: missing"]
    named: set[str] = set()
    for number, raw in enumerate(root.splitlines(), 1):
        line = raw.strip()
        if not line or line.startswith("//"):
            continue
        if (module := MODULE.fullmatch(line)) is None:
            out.append(f"tests/{TARGET}.rs:{number}: only `mod name;` lines belong here, got `{line}`")
        else:
            named.add(module.group(1))
    out += [f"tests/{TARGET}.rs: `mod {name};` is missing, so its tests never run" for name in sorted(modules - named)]
    out += [f"tests/{TARGET}.rs: `mod {name};` names no file" for name in sorted(named - modules)]
    return out


def scan(root: pathlib.Path) -> int:
    crates = files = count = 0
    for manifest in sorted(root.glob("crates/*/Cargo.toml")):
        tests = manifest.parent / "tests"
        modules = {path.stem for path in tests.glob("*.rs")} - {TARGET}
        path = tests / f"{TARGET}.rs"
        if not modules and not path.exists():
            continue
        crates += 1
        files += len(modules)
        modules |= {path.parent.name for path in tests.glob("*/mod.rs")}
        try:
            parsed = tomllib.loads(manifest.read_text(encoding="utf-8"))
        except tomllib.TOMLDecodeError as error:
            print(f"check-test-roots: {manifest.relative_to(root)}: {error}", file=sys.stderr)
            return 2
        for fault in faults(parsed, path.read_text(encoding="utf-8") if path.exists() else None, modules):
            print(f"{manifest.parent.relative_to(root)}/{fault}")
            count += 1
    if not crates:
        print(f"check-test-roots: no crate with integration tests under {root}", file=sys.stderr)
        return 2
    if count:
        print(f"check-test-roots: {count} fault(s)", file=sys.stderr)
        return 1
    print(f"check-test-roots: OK ({files} test files in {crates} crates)")
    return 0


GOOD = {"package": {"name": "x", "autotests": False}, "test": [{"name": TARGET}]}

# (name, manifest, root text, modules on disk, expected number of faults)
SELF_TEST_CASES: list[tuple[str, dict, str | None, set[str], int]] = [
    ("complete", GOOD, "//! Docs.\n\nmod a;\nmod b;\n", {"a", "b"}, 0),
    ("unlisted file", GOOD, "mod a;\n", {"a", "b"}, 1),
    ("commented out", GOOD, "mod a;\n// mod b;\n", {"a", "b"}, 1),
    ("compiled out", GOOD, "mod a;\n#[cfg(any())]\nmod b;\n", {"a", "b"}, 1),
    ("attribute on the same line", GOOD, "mod a;\n#[cfg(any())] mod b;\n", {"a", "b"}, 2),
    ("names no file", GOOD, "mod a;\nmod b;\n", {"a"}, 1),
    ("no root", GOOD, None, {"a"}, 1),
    ("discovery left on", {"package": {}, "test": [{"name": TARGET}]}, "mod a;\n", {"a"}, 1),
    ("no target", {"package": {"autotests": False}}, "mod a;\n", {"a"}, 1),
    ("target switched off", {**GOOD, "test": [{"name": TARGET, "test": False}]}, "mod a;\n", {"a"}, 1),
    ("a second target", {**GOOD, "test": [{"name": TARGET}, {"name": "a"}]}, "mod a;\n", {"a"}, 1),
]


def self_test() -> int:
    failures = []
    for name, manifest, root, modules, expected in SELF_TEST_CASES:
        got = faults(manifest, root, modules)
        if len(got) != expected:
            failures.append(f"{name}: expected {expected} fault(s), got {got}")
    for failure in failures:
        print(f"check-test-roots self-test: FAIL {failure}", file=sys.stderr)
    if failures:
        return 1
    print(f"check-test-roots self-test: OK ({len(SELF_TEST_CASES)} cases)")
    return 0


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("root", nargs="?", type=pathlib.Path, default=ROOT, help="checkout to scan (default: this one)")
    parser.add_argument("--self-test", action="store_true", help="check the comparison on synthetic crates, then exit")
    args = parser.parse_args(argv)
    if args.self_test:
        return self_test()
    return scan(args.root.resolve())


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
