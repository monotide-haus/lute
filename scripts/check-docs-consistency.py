#!/usr/bin/env python3
"""Docs / website / schema consistency checker.

Single-source-of-truth guard for the documentation surface. The Rust crates
own the version strings; the website's `llms.txt`/`llms-full.txt` and the IR
schema files merely restate them. This script fails the moment those restated
claims drift from the crate consts, or a stale canonical domain leaks into the
docs.

Checks (all stdlib python3, no third-party deps — same constraint as
scripts/check-release-workflow-safety.py):

1. Single-source version parity:
   - `LUTE_LANG_VERSION` is read from crates/lute-check/src/lib.rs and
     `LUTE_IR_VERSION` from crates/lute-compile/src/lib.rs (the canonical
     definitions — see those files' doc comments).
   - Every CURRENT-version claim in packages/website/public/llms.txt,
     llms-full.txt, and every page under packages/website/src/content/docs/
     must equal `LUTE_LANG_VERSION`. Claims are found two ways — an exact
     phrasing list AND a cue-plus-bold-version rule (both described at
     VERSION_CLAIM_PATTERNS below) — because a list of sentences someone
     thought of only catches the sentences someone thought of. What must stay
     unmatched are the two hazards this tree really contains: `tooling/**`
     says `0.8.0` about the IR line and about release history, and `spec/**`
     maps every feature to the version that introduced or last changed it.
     Both write a historical version in `backticks`, never in **bold**. The
     llms files must each carry at least one claim (they are generated
     summaries and losing the claim would be drift); an ordinary docs page
     needs none.
   - The IR schema `schemas/lute-ir-<major.minor>.schema.json` for the current
     IR version's major.minor must exist.
   - Every MARKDOWN link to an IR schema in the living docs surface must name
     the current IR major.minor and resolve to a schema file that exists. This
     closes the two real failures that prompted the rule: the runtime contract
     once linked `lute-ir-0.9.schema.json` as current, while the versioning guide
     linked renamed-away `lute-ir-0.15.schema.json`. Old schema filenames in
     history are legitimate only as `backticked` prose, never as links.

2. Canonical-domain hygiene: the stale `lute-website.vercel.app` host must not
   appear anywhere under packages/website/ or docs/ (canonical is
   lute-lang.vercel.app).

3. Documentation status inventory:
   - every Markdown document under `docs/proposals`, `docs/design`, `docs/records`,
     and `docs/superpowers` carries exactly one machine-readable `status:` marker;
   - marker values are limited to Draft, Accepted, Implemented, Superseded,
     and Rejected; and
   - the marker is reported with its file and line when malformed or absent.

4. Current-release changelog classes:
   - the current release section, or `[Unreleased]` while the current release
     has not been cut, contains all seven breaking-change class headings;
   - a class heading may contain `None`, but may not be omitted or renamed.

5. Example-check manifest: prints the one example root CI runs
   `lute check --project` against (docs/examples). `conformance/` is NOT a root:
   each fixture is an independent single-document contract test replayed on
   its own (see conformance/README.md), and several deliberately reuse the same
   scene identity, so unioning them into one project is `E-CONN-EPISODE-ID-DUP`
   by construction. The actual `lute` invocation lives in the workflow.

6. Documentation data: runs `scripts/render-docs-tables.py --check` for the
   cross-checks the `docs` pack does not have and for relative links/anchors.
   The pack checks each data set and its `.gen.md` bytes (`packs.yml`).

7. Lint recipe fixtures: the yaml recipe blocks of docs/linting.md used by
   crates/lute-lint/tests/{node_rules,pair_rules}.rs equal the fixtures embedded
   in those files (text after dedenting, ignoring blank and comment lines).
Exit: 0 clean, 1 on a consistency violation, 2 on a missing/unreadable input.
"""
 
from __future__ import annotations

import pathlib
import re
import subprocess
import sys
import textwrap

ROOT = pathlib.Path(__file__).resolve().parent.parent

LANG_CONST_FILE = ROOT / "crates/lute-check/src/lib.rs"
IR_CONST_FILE = ROOT / "crates/lute-compile/src/lib.rs"
SCHEMA_DIR = ROOT / "schemas"
LINT_DOC = ROOT / "docs/linting.md"
LINT_TESTS = ROOT / "crates/lute-lint/tests"
LLMS = ROOT / "packages/website/public/llms.txt"
LLMS_FULL = ROOT / "packages/website/public/llms-full.txt"
DOCS_CONTENT = ROOT / "packages/website/src/content/docs"
DOCS_CONTENT_SUFFIXES = (".md", ".mdx")

# The repo-side prose surface, scanned for the same claims. The website tree
# alone was one directory short: the root README.md carried "the grammar is at
# **0.8.0**", a stale "current tip 0.8.0" spec row, and a quoted excerpt still
# stamped `luteVersion: "0.1.0"` — eight releases behind — with nothing looking
# at the file at all.
#
# The two excluded subtrees are excluded for the reasons
# scripts/check-doc-snippets.py already documents, and this list is kept
# deliberately identical to that script's:
#   * docs/proposals/**  — frozen normative history. Each proposal describes
#     its own release and legitimately says "this document stays **0.0.1**".
#   * docs/superpowers/** — agent plan/spec artifacts, not documentation.
REPO_DOC_FILES = (ROOT / "README.md", ROOT / "CHANGELOG.md")
REPO_DOC_TREE = ROOT / "docs"
REPO_DOC_EXCLUDED = ("proposals", "superpowers")

DOMAIN_ROOTS = (ROOT / "packages/website", ROOT / "docs")
STALE_DOMAIN = "lute-website.vercel.app"

# `conformance/` is deliberately absent — see the module docstring: its fixtures
# are replayed one at a time and several share a scene identity on purpose.
EXAMPLE_ROOT_CANDIDATES = ("docs/examples",)

# Precise CURRENT-language-version claim phrasings. Applied to the FULL file
# text (not line-by-line) so a claim that wraps across a newline — e.g.
# "targets language version\n**0.6.1**." — is still captured.
#
# Every pattern below is anchored on wording that can ONLY be a claim about the
# language version as it stands right now. That precision is what lets the same
# set run over packages/website/src/content/docs/ without flagging the two
# legitimate `0.8.0`s living there:
#
#   * IR-version claims. `tooling/runtime-contract.md`'s "What IR 0.8.0
#     changed", `tooling/cli.md`'s `"irVersion": "0.8.0"`, and
#     `getting-started/installation.md`'s `IR schema     0.8.0` name a
#     different axis. None of them says "language".
#   * Historical attribution. `spec/**` maps each feature to the version that
#     introduced or last changed it, `tooling/ai-harness.md` says "Since 0.8.0
#     they set the exit code", and `examples/showcase.md` quotes
#     `luteVersion: "0.8.0"` under a "What 0.8.0 changed here" heading. Those
#     are past-tense attributions, not current-version assertions — which is
#     also why `luteVersion:` is deliberately NOT pinned here.
#
# The last three patterns pin REPLAYED OUTPUT rather than prose, because a
# transcript rots exactly as silently as a sentence: the `language` axis of
# `lute version` and `lute version --json`, and the `"lute"` stamp a compiled
# artifact carries (its sibling `"irVersion"` is a different axis and is not
# matched).
VERSION_CLAIM_PATTERNS = (
    re.compile(r"current language version is\s+\*\*(\d+\.\d+\.\d+)\*\*"),
    re.compile(r"targets language version\s+\*\*(\d+\.\d+\.\d+)\*\*"),
    re.compile(r"Language version\s+(\d+\.\d+\.\d+)\."),
    # Korean locale phrasings (ko/**): "현재 언어 버전은 **0.9.0**입니다" and
    # "언어 버전 **0.9.0**을 대상으로 합니다".
    re.compile(r"현재 언어 버전은\s*\*\*(\d+\.\d+\.\d+)\*\*"),
    re.compile(r"언어\s*버전\s+\*\*(\d+\.\d+\.\d+)\*\*"),
    # `lute version` human output — the middle of three labelled axes.
    re.compile(r"^language\s+(\d+\.\d+\.\d+)\s*$", re.MULTILINE),
    # `lute version --json` and a compiled artifact's language stamp.
    re.compile(r'"language"\s*:\s*"(\d+\.\d+\.\d+)"'),
    re.compile(r'"lute"\s*:\s*"(\d+\.\d+\.\d+)"'),
)

# Pass 2 — the one that does not depend on anyone predicting a sentence.
#
# Pass 1 is a list of exact phrasings, and a list only catches what someone
# thought of. It has already been escaped once: llms-full.txt mirrored
# spec/current.md and spec/index.md, drifted a whole release behind on
# "what is *current* at language version **0.8.0**" and a "| **0.8.0** |
# Current tip" table row, and neither phrasing was in the list — so a guard
# sitting directly on that file said OK.
#
# So instead of adding those two sentences, pin the CONVENTION the docs
# already follow, which is much harder to slip past:
#
#   A bare version in **bold** asserts a version. A version being talked
#   ABOUT is written in `backticks`.
#
# Every `**X.Y.Z**` in the scanned set is a current-language-version claim, and
# every historical mention — `spec/**`'s introduced/last-changed columns,
# `tooling/**`'s IR line and release history, "Before `0.8.0` the index
# field…" — is backticked.
#
# The bold alone is not quite enough to fire on, because a bolded version can
# legitimately name a different axis ("Plugin system **0.0.3**"). So the
# sentence must ALSO carry a cue, of either kind:
#
#   * a CURRENCY cue — "current", "latest", "as of", "현재" …
#     ("The current language version is **0.9.0**", "| **0.9.0** | Current tip")
#   * an AXIS cue — the sentence names the language/grammar axis itself
#     ("It targets language version **0.9.0**", "The grammar is at **0.9.0**",
#      "언어 버전 **0.9.0**을 대상으로 합니다")
#
# Two cue kinds rather than one because the README's phrasing carries no
# currency word at all — it just asserts what the grammar is — and that is the
# file that went eight releases stale.
#
# A violation here means one of two things, and the message says both: the
# number is stale, or a historical version got bolded and should be
# `backticked` instead.
BOLD_VERSION_RE = re.compile(r"\*\*(\d+\.\d+\.\d+)\*\*")
CLAIM_CUE_RE = re.compile(
    r"current|currently|latest|today|as of|now at|up to date"
    r"|language|grammar"
    r"|현재|최신|지금|언어|문법",
    re.IGNORECASE,
)
# Sentence-ish boundaries. A blank line ends a unit; so does terminal
# punctuation followed by whitespace. A SINGLE newline does not — the docs are
# hard-wrapped at ~100 columns and a claim routinely straddles one
# ("It targets language version\n**0.9.0**.").
SEGMENT_BREAK_RE = re.compile(r"\n[ \t]*\n|(?<=[.!?:;])\s+")

# Inline Markdown links: capture only the destination, so backticked or plain
# schema filenames are intentionally ignored. A destination may be wrapped in
# angle brackets; optional link titles are left outside the capture.
MARKDOWN_LINK_RE = re.compile(
    r"\[[^\]\n]*\]\(\s*(?P<destination><[^>\n]+>|[^\s)\n]+)"
)
IR_SCHEMA_FILENAME_RE = re.compile(
    r"(?:^|/)(?P<filename>lute-ir-(?P<major>\d+)\.(?P<minor>\d+)\.schema\.json)$"
)


def check_ir_schema_links(
    pages: list[pathlib.Path], ir_version: str
) -> int:
    """Require every living-doc IR-schema link to name and resolve current IR."""
    ir_mm = ".".join(ir_version.split(".")[:2])
    expected = f"lute-ir-{ir_mm}.schema.json"
    checked = 0
    for path in pages:
        text = read(path)
        rel = path.relative_to(ROOT)
        for match in MARKDOWN_LINK_RE.finditer(text):
            destination = match.group("destination")
            if destination.startswith("<"):
                destination = destination[1:-1]
            schema_match = IR_SCHEMA_FILENAME_RE.search(destination)
            if not schema_match:
                continue
            checked += 1
            filename = schema_match.group("filename")
            line = text.count("\n", 0, match.start()) + 1
            if filename != expected:
                ERRORS.append(
                    f"{rel}:{line}: IR schema link found filename "
                    f"{filename!r}, expected filename {expected!r} — repoint "
                    f"the link, or — if the mention is historical — write the "
                    f"old filename in `backticks` instead of linking it, "
                    f"because the schema file is renamed per release line so "
                    f"the old target no longer exists"
                )
            if not (SCHEMA_DIR / filename).is_file():
                ERRORS.append(
                    f"{rel}:{line}: IR schema link target {filename!r} does "
                    f"not exist under {SCHEMA_DIR.relative_to(ROOT)}/"
                )
    return checked


def cue_claims(text: str) -> list[tuple[int, str]]:
    """Bold bare versions sitting in a sentence that asserts one."""
    found: list[tuple[int, str]] = []
    pos = 0
    for brk in SEGMENT_BREAK_RE.finditer(text):
        _scan_segment(text, pos, brk.start(), found)
        pos = brk.end()
    _scan_segment(text, pos, len(text), found)
    return found


def _scan_segment(text: str, start: int, end: int, out: list[tuple[int, str]]) -> None:
    seg = text[start:end]
    if not CLAIM_CUE_RE.search(seg):
        return
    for m in BOLD_VERSION_RE.finditer(seg):
        out.append((text.count("\n", 0, start + m.start()) + 1, m.group(1)))


ERRORS: list[str] = []


def check(cond: bool, msg: str) -> None:
    if not cond:
        ERRORS.append(msg)


def fail(msg: str) -> None:
    print(f"check-docs-consistency: FATAL: {msg}", file=sys.stderr)
    sys.exit(2)


def read(path: pathlib.Path) -> str:
    if not path.is_file():
        fail(f"missing required file: {path.relative_to(ROOT)}")
    return path.read_text(encoding="utf-8")


def extract_const(path: pathlib.Path, name: str) -> str:
    text = read(path)
    m = re.search(rf'pub const {re.escape(name)}\s*:\s*&str\s*=\s*"([^"]+)"', text)
    if not m:
        fail(f"could not find `pub const {name}` in {path.relative_to(ROOT)}")
    return m.group(1)
STATUS_ROOTS = (
    ROOT / "docs/proposals",
    ROOT / "docs/design",
    ROOT / "docs/records",
    ROOT / "docs/superpowers",
)
ALLOWED_DOC_STATUSES = {"Draft", "Accepted", "Implemented", "Superseded", "Rejected"}
STATUS_RE = re.compile(r"(?m)^\s*status:\s*([A-Za-z]+)\s*$")
CHANGELOG_CLASSES = ("Syntax", "Semantics", "IR", "Plugin", "CLI", "Diagnostics", "Identity")


def status_pages() -> list[pathlib.Path]:
    return sorted(
        path
        for base in STATUS_ROOTS
        if base.is_dir()
        for path in base.rglob("*.md")
    )


def check_doc_statuses() -> int:
    checked = 0
    for path in status_pages():
        rel = path.relative_to(ROOT)
        text = read(path)
        markers = list(STATUS_RE.finditer(text))
        if len(markers) != 1:
            ERRORS.append(
                f"{rel}: expected exactly one `status: <value>` marker, "
                f"found {len(markers)}"
            )
            continue
        marker = markers[0]
        value = marker.group(1)
        line = text.count("\n", 0, marker.start()) + 1
        if value not in ALLOWED_DOC_STATUSES:
            ERRORS.append(
                f"{rel}:{line}: unsupported document status {value!r}; "
                f"expected one of {', '.join(sorted(ALLOWED_DOC_STATUSES))}"
            )
        checked += 1
    return checked


def check_changelog_classes(lang_version: str) -> None:
    """Require the 0.36 breaking-change class headings.

    Before 0.36 is cut, `[Unreleased]` is the current-release surface. Once
    the language/toolchain constants reach 0.36, the matching version section
    is used instead. Historical sections are never scanned.
    """
    text = read(ROOT / "CHANGELOG.md")
    target = "[Unreleased]" if tuple(map(int, lang_version.split("."))) < (0, 36, 0) else f"[{lang_version}]"
    section = re.search(
        rf"(?ms)^##\s+{re.escape(target)}(?:\s+-\s+\d{{4}}-\d{{2}}-\d{{2}})?\s*$([\s\S]*?)(?=^##\s+|\Z)",
        text,
    )
    if section is None:
        ERRORS.append(f"CHANGELOG.md: missing current release section {target}")
        return
    body = section.group(1)
    for heading in CHANGELOG_CLASSES:
        if not re.search(rf"(?m)^###\s+{re.escape(heading)}\s*$", body):
            ERRORS.append(
                f"CHANGELOG.md: current release {target} missing class heading "
                f"`### {heading}`"
            )



def check_version_claims(
    path: pathlib.Path, expected: str, *, require_claim: bool = True
) -> int:
    """Pin every CURRENT-language-version claim in `path` to `expected`.

    Returns the number of claims found. `require_claim` is for the two llms
    files, which are generated summaries whose claim going missing is itself
    drift; an ordinary docs page is free to carry none.
    """
    text = read(path)
    rel = path.relative_to(ROOT)
    found: list[tuple[int, str]] = []
    for pat in VERSION_CLAIM_PATTERNS:
        for m in pat.finditer(text):
            found.append((text.count("\n", 0, m.start()) + 1, m.group(1)))
    exact = set(found)
    cued = [c for c in cue_claims(text) if c not in exact]
    found.extend(cued)
    if require_claim:
        check(
            len(found) > 0,
            f"{rel}: no current-language-version claim found (expected a phrasing "
            f"like 'current language version is **{expected}**'); did the wording "
            f"change? Update VERSION_CLAIM_PATTERNS in this script.",
        )
    for line, v in sorted(found):
        check(
            v == expected,
            f"{rel}:{line}: current-language-version claim {v!r} != crate "
            f"LUTE_LANG_VERSION {expected!r} — either the number is stale, or a "
            f"HISTORICAL version got written in **bold** inside a sentence that "
            f"asserts currency (write a historical version in `backticks`)",
        )
    return len(found)


def docs_content_pages() -> list[pathlib.Path]:
    if not DOCS_CONTENT.is_dir():
        fail(f"missing docs content tree: {DOCS_CONTENT.relative_to(ROOT)}")
    return sorted(
        p
        for p in DOCS_CONTENT.rglob("*")
        if p.is_file() and p.suffix in DOCS_CONTENT_SUFFIXES
    )


def repo_doc_pages() -> list[pathlib.Path]:
    """README/CHANGELOG plus docs/**.md, minus the two frozen subtrees."""
    pages = [p for p in REPO_DOC_FILES if p.is_file()]
    for p in REPO_DOC_TREE.rglob("*.md"):
        rel = p.relative_to(REPO_DOC_TREE)
        if rel.parts and rel.parts[0] in REPO_DOC_EXCLUDED:
            continue
        pages.append(p)
    return sorted(set(pages))


def check_stale_domain() -> None:
    # The same one-directory-short bug bit here too: DOMAIN_ROOTS never
    # included the repo root, so README.md's links were unscanned.
    targets: list[pathlib.Path] = [p for p in REPO_DOC_FILES if p.is_file()]
    for base in DOMAIN_ROOTS:
        if not base.is_dir():
            continue
        targets.extend(p for p in base.rglob("*") if p.is_file())
    for p in sorted(set(targets)):
        try:
            text = p.read_text(encoding="utf-8")
        except (UnicodeDecodeError, OSError):
            continue  # binary / unreadable — no textual URL to leak
        if STALE_DOMAIN in text:
            ERRORS.append(
                f"{p.relative_to(ROOT)}: contains stale domain "
                f"'{STALE_DOMAIN}' (canonical is lute-lang.vercel.app)"
            )


FENCE = re.compile(r"^\s*(`{3,}|~{3,})(.*)$")


def check_code_fences(pages: list[pathlib.Path]) -> None:
    """Every fenced code block closes before the next one opens.

    A fence line that carries an info string (```` ```yaml ````) never closes
    an open block in CommonMark, so a block missing its closing fence swallows
    the prose after it as code up to the next bare fence — and the site build
    does not complain. That shipped twice (tooling/overviews.md in 0.24,
    ko/tooling/play.md in 0.38).
    """
    for p in pages:
        rel = p.relative_to(ROOT)
        fence: tuple[str, int] | None = None
        for n, line in enumerate(read(p).splitlines(), 1):
            m = FENCE.match(line)
            if not m:
                continue
            marker, info = m.group(1), m.group(2).strip()
            if fence is None:
                fence = (marker, n)
            elif marker[0] == fence[0][0] and len(marker) >= len(fence[0]):
                if info:
                    ERRORS.append(
                        f"{rel}:{fence[1]}: code block is not closed before the "
                        f"fence `{info}` on line {n} (a closing fence carries no info string)"
                    )
                fence = None
        if fence is not None:
            ERRORS.append(f"{rel}:{fence[1]}: code block is never closed")


# The linter's recipe tests embed the YAML recipes that docs/linting.md shows,
# so they do not read documentation at test time. This ties the two copies:
# (docs fence start, Rust fixture file, const name).
LINT_RECIPE_FIXTURES = (
    ("```yaml\nlints:\n  - id: signal-needs-menu", "node_rules.rs", "NODE_RECIPES_YAML"),
    ("```yaml\nlints:\n  - id: group-balanced", "pair_rules.rs", "PAIR_RECIPES_YAML"),
)


def _recipe_lines(text: str, drop_comments: bool) -> list[str]:
    lines = [ln.rstrip() for ln in textwrap.dedent(text).splitlines()]
    return [
        ln
        for ln in lines
        if ln and not (drop_comments and ln.lstrip().startswith("#"))
    ]


def check_lint_recipe_fixtures() -> None:
    """The yaml recipe blocks of docs/linting.md equal the embedded fixtures.

    Compared as text after dedenting and dropping blank lines and full-line
    YAML comments (prose in the doc block, absent from the fixture).
    """
    doc = read(LINT_DOC)
    for start_marker, test_file, const in LINT_RECIPE_FIXTURES:
        path = LINT_TESTS / test_file
        rel = path.relative_to(ROOT)
        start = doc.find(start_marker)
        if start < 0:
            check(False, f"docs/linting.md: recipe block `{start_marker.splitlines()[-1].strip()}` not found")
            continue
        start += len("```yaml\n")
        end = doc.find("```", start)
        doc_lines = _recipe_lines(doc[start:end], drop_comments=True)
        m = re.search(
            r"const " + const + r': &str = r#"(.*?)"#;', read(path), re.DOTALL
        )
        if m is None:
            check(False, f"{rel}: fixture const {const} not found")
            continue
        fixture_lines = _recipe_lines(m.group(1), drop_comments=False)
        if doc_lines != fixture_lines:
            diff = next(
                (
                    f"doc {a!r} vs fixture {b!r}"
                    for a, b in zip(doc_lines, fixture_lines)
                    if a != b
                ),
                f"doc has {len(doc_lines)} lines, fixture {len(fixture_lines)}",
            )
            check(False, f"{rel} {const} drifted from docs/linting.md: {diff}")


def example_roots() -> list[str]:
    return [r for r in EXAMPLE_ROOT_CANDIDATES if (ROOT / r).is_dir()]


def main() -> int:
    lang_version = extract_const(LANG_CONST_FILE, "LUTE_LANG_VERSION")
    ir_version = extract_const(IR_CONST_FILE, "LUTE_IR_VERSION")

    # 1. Version claims in the website llms files match the crate const. Both
    # are generated summaries, so a MISSING claim is drift too.
    claims = check_version_claims(LLMS, lang_version)
    claims += check_version_claims(LLMS_FULL, lang_version)

    # 1a. …and so does every claim on every page of the docs content tree,
    # AND on the repo-side prose surface. Scope is what failed twice here: the
    # first time the website tree was unscanned and spec/index.md shipped
    # stale; the second time the website tree was scanned but README.md was
    # not, and it went eight releases stale in a block quoting a real file.
    pages = docs_content_pages() + repo_doc_pages()
    for page in pages:
        claims += check_version_claims(page, lang_version, require_claim=False)

    # 1b. The IR schema for the current IR major.minor exists.
    ir_mm = ".".join(ir_version.split(".")[:2])
    schema = SCHEMA_DIR / f"lute-ir-{ir_mm}.schema.json"
    check(
        schema.is_file(),
        f"missing IR schema for current IR version {ir_version}: expected "
        f"{schema.relative_to(ROOT)}",
    )

    # 1c. Every living-doc IR schema link names the current line and resolves.
    # CHANGELOG.md and docs/adoption/** are frozen, dated history: their links
    # legitimately name renamed-away release schemas, unlike the living set.
    ir_schema_pages = [
        p
        for p in pages
        if p != ROOT / "CHANGELOG.md"
        and p.relative_to(ROOT).parts[:2] != ("docs", "adoption")
    ]
    ir_schema_links = check_ir_schema_links(
        ir_schema_pages + [LLMS, LLMS_FULL], ir_version
    )

    # 2. No stale canonical domain under the docs/website trees or the root.
    check_stale_domain()
    # 3. Fenced code blocks close (an unclosed one renders the prose after it
    # as code without failing the site build).
    check_code_fences(pages)
    status_count = check_doc_statuses()
    check_changelog_classes(lang_version)
    render_proc = subprocess.run(
        [sys.executable, str(ROOT / "scripts/render-docs-tables.py"), "--check"],
        capture_output=True,
        text=True,
        check=False,
    )
    if render_proc.returncode != 0:
        detail = (render_proc.stderr or render_proc.stdout).strip()
        ERRORS.append(f"render-docs-tables --check failed:\n{detail}")
    check_lint_recipe_fixtures()


    # 3. Example-check manifest for the workflow.
    roots = example_roots()
    check(len(roots) > 0, "no example roots found (expected docs/examples)")

    if ERRORS:
        print("check-docs-consistency: DRIFT DETECTED\n", file=sys.stderr)
        for e in ERRORS:
            print(f"  - {e}", file=sys.stderr)
        return 1

    print(
        f"check-docs-consistency: OK — language version {lang_version}, "
        f"IR version {ir_version} (schema {schema.relative_to(ROOT)}); "
        f"{claims} current-language-version claim(s) across llms.txt, "
        f"llms-full.txt and {len(pages)} docs page(s) all read "
        f"{lang_version}; {ir_schema_links} IR-schema link(s) checked; "
        f"canonical domain is coherent; {status_count} status-marked docs "
        f"under proposals/design/records/superpowers."
    )
    print("check-docs-consistency: example roots for CI check --project:")
    for r in roots:
        print(f"  - {r}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
