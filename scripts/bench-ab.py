#!/usr/bin/env python3
"""Collect interleaved A/B reports from two lute-bench binaries.

Each invocation deliberately requests one in-process sample. Alternating which
binary runs first on each round reduces ordering effects while keeping the
reports consumable by scripts/compare-bench.py.
"""

from __future__ import annotations

import argparse
import copy
import json
import os
import subprocess
import sys
from pathlib import Path
from typing import Any, NoReturn

PHASES = (
    "cold-load",
    "project-resolution",
    "analysis",
    "serialization",
    "playback",
    "play-assembly",
    "play-replay",
)
# (tier, project, phases). `vocab` is the #173 project that lute-bench
# generates into $TMPDIR (spec 0.49.0 section 9.8); it has no scripts, so it
# measures neither playback phase.
TIERS = (
    ("tiny", "ledger", PHASES),
    ("medium", "drowned-crown", PHASES),
    ("large", "monster-league", PHASES),
    ("vocab", "vocab", ("cold-load", "project-resolution", "analysis", "serialization", "play-assembly")),
)
SCHEMA = "0.36.0.bench"


def positive_int(value: str) -> int:
    try:
        number = int(value)
    except ValueError as error:
        raise argparse.ArgumentTypeError("must be an integer") from error
    if number < 1:
        raise argparse.ArgumentTypeError("must be positive")
    return number


def part(value: str) -> tuple[int, int]:
    """`INDEX/TOTAL`, the index counted from 0."""
    index, _, total = value.partition("/")
    if not (index.isdecimal() and total.isdecimal() and int(index) < int(total)):
        raise argparse.ArgumentTypeError("must be INDEX/TOTAL with 0 <= INDEX < TOTAL")
    return int(index), int(total)


def parser() -> argparse.ArgumentParser:
    result = argparse.ArgumentParser(description=__doc__)
    result.add_argument("--base", required=True, type=Path, help="base lute-bench binary")
    result.add_argument("--base-root", required=True, type=Path, help="base checkout root")
    result.add_argument("--head", required=True, type=Path, help="head lute-bench binary")
    result.add_argument("--head-root", required=True, type=Path, help="head checkout root")
    result.add_argument("--samples", required=True, type=positive_int)
    result.add_argument(
        "--part",
        type=part,
        default=(0, 1),
        metavar="INDEX/TOTAL",
        help="measure every TOTAL-th tier/phase cell from INDEX on; the parts together measure all",
    )
    result.add_argument("--out", required=True, type=Path, help="directory for base.json and head.json")
    return result


def error(message: str) -> NoReturn:
    print(f"bench-ab: ERROR: {message}", file=sys.stderr)
    raise SystemExit(2)


def supports_phase(binary: Path, root: Path, phase: str) -> bool:
    """Whether `binary` knows `phase`. A merge-base binary that predates a
    phase rejects it with `invalid phase`; the head must know every phase."""
    completed = subprocess.run(
        [str(binary), "--root", str(root), "--tier", "tiny", "--phase", phase, "--samples", "1", "--json", "-"],
        check=False,
        capture_output=True,
        text=True,
    )
    return not (completed.returncode == 2 and f"invalid phase `{phase}`" in completed.stderr)


def supports_tier(binary: Path, root: Path, tier: str) -> bool:
    """Whether `binary` knows `tier`. lute-bench validates `--tier` before
    `--phase`, so an unknown phase probes the tier without running a sample: a
    binary that predates the tier rejects it with `invalid tier`."""
    completed = subprocess.run(
        [str(binary), "--root", str(root), "--tier", tier, "--phase", "tier-probe", "--samples", "1", "--json", "-"],
        check=False,
        capture_output=True,
        text=True,
    )
    return not (completed.returncode == 2 and f"invalid tier `{tier}`" in completed.stderr)


def run_sample(
    label: str,
    binary: Path,
    root: Path,
    tier: str,
    project: str,
    phase: str,
) -> dict[str, Any]:
    command = [
        str(binary),
        "--root",
        str(root),
        "--tier",
        tier,
        "--phase",
        phase,
        "--samples",
        "1",
        "--json",
        "-",
    ]
    environment = os.environ.copy()
    environment["LUTE_BENCH_LABEL"] = label
    try:
        completed = subprocess.run(
            command,
            check=False,
            capture_output=True,
            text=True,
            env=environment,
        )
    except OSError as exception:
        error(f"{label} {tier}/{phase} could not run {binary}: {exception}")
    context = f"{label} {tier}/{phase}"
    if completed.returncode != 0:
        detail = completed.stderr.strip() or "no stderr"
        error(f"{context} exited {completed.returncode}: {detail}")
    try:
        report = json.loads(completed.stdout)
    except json.JSONDecodeError as exception:
        detail = completed.stdout.strip()[:500] or "no stdout"
        error(f"{context} returned malformed JSON ({exception}): {detail}")
    if not isinstance(report, dict):
        error(f"{context} report is not an object")
    if report.get("schemaVersion") != SCHEMA:
        error(f"{context} report has schemaVersion {report.get('schemaVersion')!r}, expected {SCHEMA}")
    rows = report.get("samples")
    if not isinstance(rows, list) or len(rows) != 1 or not isinstance(rows[0], dict):
        error(f"{context} must return exactly one sample")
    row = rows[0]
    if row.get("tier") != tier or row.get("project") != project or row.get("phase") != phase:
        error(f"{context} returned the wrong sample cell")
    if row.get("sample") != 0:
        error(f"{context} returned sample {row.get('sample')!r}, expected 0")
    if row.get("exit") != "ok":
        error(f"{context} failed: {row.get('error', 'unknown error')}")
    if not isinstance(row.get("iterations"), int) or row["iterations"] < 1:
        error(f"{context} has no positive iteration count")
    if not isinstance(row.get("perIterationUs"), (int, float)) or row["perIterationUs"] <= 0:
        error(f"{context} has no positive per-iteration timing")
    return report


def merge_report(
    label: str,
    reports: list[dict[str, Any]],
    samples: list[dict[str, Any]],
) -> dict[str, Any]:
    if not reports:
        error(f"{label} produced no samples")
    first = copy.deepcopy(reports[0])
    merged_corpus = copy.deepcopy(first.get("corpus", {}))
    if not isinstance(merged_corpus, dict):
        error(f"{label} report has no corpus object")
    for report in reports[1:]:
        for field in ("schemaVersion", "commit", "runner"):
            if report.get(field) != first.get(field):
                error(f"{label} metadata field {field} changed between invocations")
        corpus = report.get("corpus", {})
        if not isinstance(corpus, dict):
            error(f"{label} report has no corpus object")
        for tier, entry in corpus.items():
            if tier in merged_corpus and merged_corpus[tier] != entry:
                error(f"{label} corpus entry {tier} changed between invocations")
            merged_corpus[tier] = copy.deepcopy(entry)
    first["corpus"] = merged_corpus
    first["samples"] = samples
    return first


def main(arguments: list[str]) -> int:
    options = parser().parse_args(arguments)
    options.out.mkdir(parents=True, exist_ok=True)
    binaries = {
        "base": (options.base, options.base_root),
        "head": (options.head, options.head_root),
    }
    reports: dict[str, list[dict[str, Any]]] = {"base": [], "head": []}
    merged_samples: dict[str, list[dict[str, Any]]] = {"base": [], "head": []}
    runner: dict[str, Any] | None = None

    for phase in PHASES:
        if not supports_phase(options.head, options.head_root, phase):
            error(f"head does not know phase {phase}")
    base_phases = {phase for phase in PHASES if supports_phase(options.base, options.base_root, phase)}
    for phase in PHASES:
        if phase not in base_phases:
            print(f"bench-ab: base predates phase {phase}; head-only samples")
    # A tier the base predates is skipped on both sides: compare-bench.py
    # requires both reports to cover the same corpus tiers.
    tiers = []
    for tier, project, phases in TIERS:
        if not supports_tier(options.head, options.head_root, tier):
            error(f"head does not know tier {tier}")
        if supports_tier(options.base, options.base_root, tier):
            tiers.append((tier, project, phases))
        else:
            print(f"bench-ab: base predates tier {tier}; skipped")

    # A cell's base and head samples always share a part, and so a machine.
    index, total = options.part
    cells = [(tier, project, phase) for tier, project, phases in tiers for phase in phases][index::total]
    for tier, project, phase in cells:
        for sample in range(options.samples):
            order = ("base", "head") if sample % 2 == 0 else ("head", "base")
            for label in order:
                if label == "base" and phase not in base_phases:
                    continue
                binary, root = binaries[label]
                report = run_sample(label, binary, root, tier, project, phase)
                reports[label].append(report)
                observed_runner = report.get("runner")
                if not isinstance(observed_runner, dict):
                    error(f"{label} {tier}/{phase} report has no runner")
                if runner is None:
                    runner = observed_runner
                elif observed_runner != runner:
                    error(f"runner mismatch in {label} {tier}/{phase}")
                row = copy.deepcopy(report["samples"][0])
                row["sample"] = sample
                merged_samples[label].append(row)

    if runner is None:
        error("no benchmark samples were collected")
    for label in ("base", "head"):
        output = merge_report(label, reports[label], merged_samples[label])
        (options.out / f"{label}.json").write_text(
            json.dumps(output, indent=2) + "\n",
            encoding="utf-8",
        )
    print(
        f"bench-ab: collected {options.samples} samples for "
        f"{len(cells)} tier/phase cells, part {index + 1} of {total} (runner={runner})"
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main(sys.argv[1:]))
