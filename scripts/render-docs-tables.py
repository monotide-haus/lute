#!/usr/bin/env python3
"""Render structured JSON documentation tables into deterministic `.gen.md` files.

Dependency-free (Python 3 standard library only) so any contributor and public
CI runner can regenerate or verify documentation tables without extra tooling.

For every `<dir>/<name>.render.json` under `docs/` (or explicitly passed paths),
this script reads:
  - `<dir>/<name>.json`             (source data)
  - `<dir>/<name>.schema.json`      (JSON Schema 2020-12 subset + document title)
  - `<dir>/<name>.invariants.json`  (optional cross-reference and edge invariants)
  - `<dir>/<name>.render.json`      (table and Mermaid graph layout)

Modes:
  python3 scripts/render-docs-tables.py          # write/update all `.gen.md`
  python3 scripts/render-docs-tables.py --check  # verify schemas, invariants, links, and byte-exact `.gen.md`

Invariant types (`<name>.invariants.json`): `references` (every `values` item is in
the `in` path or list of paths), `unique` (no `values` item repeats), `paths-exist`
(every `values` glob matches a path under the repository root), `derived-edges`, and
`same-paths-as-file` (the `values` items that start with `prefix` are exactly the
quoted `prefix...` strings in `file`).

Exit: 0 clean, 1 on drift or validation failure, 2 on usage or unreadable input.
"""

from __future__ import annotations

import argparse
import difflib
import glob
import json
import pathlib
import re
import sys
from typing import Any

ROOT = pathlib.Path(__file__).resolve().parent.parent
DOCS_DIR = ROOT / "docs"

MARKDOWN_LINK_RE = re.compile(
    r"\[[^\]\n]*\]\(\s*(?P<destination><[^>\n]+>|[^\s)\n]+)"
)
HTML_ANCHOR_RE = re.compile(r'<a\s+id="([^"]+)"\s*></a>')
HEADING_RE = re.compile(r"^(#{1,6})\s+(.+?)\s*$", re.MULTILINE)
ATTR_ID_RE = re.compile(r"\s*\{#([A-Za-z0-9_-]+)\}\s*$")


def slugify_heading(raw: str) -> str:
    """GitHub-style heading anchor slug (with explicit `{#id}` override)."""
    explicit = ATTR_ID_RE.search(raw)
    if explicit:
        return explicit.group(1)
    text = re.sub(r"`([^`]*)`", r"\1", raw)
    text = re.sub(r"\[([^\]]+)\]\([^)]*\)", r"\1", text)
    text = re.sub(r"<[^>]+>", "", text)
    text = text.strip().lower()
    text = re.sub(r"[^\w\s-]", "", text)
    text = re.sub(r"\s+", "-", text)
    return text


def collect_anchors(md_path: pathlib.Path, cache: dict[pathlib.Path, set[str]]) -> set[str]:
    resolved = md_path.resolve()
    if resolved in cache:
        return cache[resolved]
    text = resolved.read_text(encoding="utf-8")
    anchors = set(HTML_ANCHOR_RE.findall(text))
    seen_slugs: dict[str, int] = {}
    for m in HEADING_RE.finditer(text):
        base = slugify_heading(m.group(2))
        if not base:
            continue
        count = seen_slugs.get(base, 0)
        seen_slugs[base] = count + 1
        anchors.add(base if count == 0 else f"{base}-{count}")
    cache[resolved] = anchors
    return anchors


_PATH_SEGMENT_RE = re.compile(
    r"\.([A-Za-z0-9_]+)|\[\*\]|\[\?@\.([A-Za-z0-9_]+)=='([^']*)'\]"
)


def eval_path(data: Any, expr: str) -> Any:
    """Evaluate the narrow JSONPath subset used by `.render.json` and `.invariants.json`.

    Segments: `.name` (a key), `[*]` (every element; after a `[*]`, a `.name` is
    taken from each element and the next `[*]` flattens one level), and
    `[?@.field=='value']` (the elements whose `field` equals `value`). A key an
    element lacks (an optional property) is skipped after a `[*]` and reads as
    `None` otherwise; the schema check has already required the required keys.
    """
    if expr == "$":
        return data
    if not expr.startswith("$."):
        raise ValueError(f"unsupported path expression: {expr!r}")
    cur: Any = data
    many = False
    pos = 1
    while pos < len(expr):
        m = _PATH_SEGMENT_RE.match(expr, pos)
        if m is None:
            raise ValueError(f"unsupported path expression: {expr!r}")
        pos = m.end()
        if m.group(1) is not None:
            key = m.group(1)
            cur = [node[key] for node in cur if key in node] if many else cur.get(key)
            continue
        cur = [item for node in cur for item in node] if many else list(cur)
        many = True
        if m.group(2) is not None:
            cur = [item for item in cur if item.get(m.group(2)) == m.group(3)]
    return cur


def validate_schema(instance: Any, schema: dict[str, Any], path: str, errors: list[str]) -> None:
    """Validate `instance` against the JSON Schema 2020-12 subset used in `docs/*/*.schema.json`."""
    if "const" in schema and instance != schema["const"]:
        errors.append(f"{path}: expected const {schema['const']!r}, got {instance!r}")
        return

    if "enum" in schema and instance not in schema["enum"]:
        errors.append(f"{path}: value {instance!r} not in enum {schema['enum']!r}")
        return

    expected_type = schema.get("type")
    if expected_type == "object":
        if not isinstance(instance, dict):
            errors.append(f"{path}: expected object, got {type(instance).__name__}")
            return
        for req in schema.get("required", []):
            if req not in instance:
                errors.append(f"{path}: missing required property {req!r}")
        props = schema.get("properties", {})
        if schema.get("additionalProperties") is False:
            extra = sorted(set(instance.keys()) - set(props.keys()))
            for key in extra:
                errors.append(f"{path}: unexpected property {key!r}")
        for key, val in instance.items():
            if key in props:
                validate_schema(val, props[key], f"{path}.{key}", errors)
    elif expected_type == "array":
        if not isinstance(instance, list):
            errors.append(f"{path}: expected array, got {type(instance).__name__}")
            return
        min_items = schema.get("minItems")
        if min_items is not None and len(instance) < min_items:
            errors.append(f"{path}: expected at least {min_items} item(s), got {len(instance)}")
        item_schema = schema.get("items")
        if isinstance(item_schema, dict):
            for idx, item in enumerate(instance):
                validate_schema(item, item_schema, f"{path}[{idx}]", errors)
    elif expected_type == "string":
        if not isinstance(instance, str):
            errors.append(f"{path}: expected string, got {type(instance).__name__}")
            return
        min_len = schema.get("minLength")
        if min_len is not None and len(instance) < min_len:
            errors.append(f"{path}: string length {len(instance)} < minLength {min_len}")
        pattern = schema.get("pattern")
        if pattern is not None and re.search(pattern, instance) is None:
            errors.append(f"{path}: value {instance!r} does not match pattern {pattern!r}")
    elif expected_type == "integer":
        if isinstance(instance, bool) or not isinstance(instance, int):
            errors.append(f"{path}: expected integer, got {type(instance).__name__}")
    elif expected_type == "boolean":
        if not isinstance(instance, bool):
            errors.append(f"{path}: expected boolean, got {type(instance).__name__}")
    elif expected_type is not None:
        errors.append(f"{path}: unsupported schema type {expected_type!r}")


def check_invariants(
    data: dict[str, Any], inv_spec: dict[str, Any], label: str, errors: list[str]
) -> None:
    for inv in inv_spec.get("invariants", []):
        inv_id = inv.get("id", "<unnamed>")
        inv_type = inv.get("type")
        if inv_type == "references":
            values = eval_path(data, inv["values"])
            sources = inv["in"] if isinstance(inv["in"], list) else [inv["in"]]
            allowed = {item for source in sources for item in eval_path(data, source)}
            for val in values:
                if val not in allowed:
                    errors.append(
                        f"{label}: invariant {inv_id!r} failed: {val!r} not in {', '.join(sources)}"
                    )
        elif inv_type == "unique":
            seen: set[Any] = set()
            for val in eval_path(data, inv["values"]):
                if val in seen:
                    errors.append(
                        f"{label}: invariant {inv_id!r} failed: {val!r} appears more than once "
                        f"in {inv['values']}"
                    )
                seen.add(val)
        elif inv_type == "paths-exist":
            for pattern in eval_path(data, inv["values"]):
                if not glob.glob(pattern, root_dir=ROOT, recursive=True):
                    errors.append(
                        f"{label}: invariant {inv_id!r} failed: {pattern!r} matches no path "
                        f"in the repository"
                    )
        elif inv_type == "same-paths-as-file":
            prefix = inv["prefix"]
            declared = {val for val in eval_path(data, inv["values"]) if val.startswith(prefix)}
            text = (ROOT / inv["file"]).read_text(encoding="utf-8")
            listed = set(re.findall(r'"(' + re.escape(prefix) + r'[^"]*)"', text))
            for path in sorted(listed - declared):
                errors.append(
                    f"{label}: invariant {inv_id!r} failed: {inv['file']} lists {path!r} "
                    f"but {inv['values']} does not"
                )
            for path in sorted(declared - listed):
                errors.append(
                    f"{label}: invariant {inv_id!r} failed: {path!r} is in {inv['values']} "
                    f"but {inv['file']} does not list it"
                )
        elif inv_type == "derived-edges":
            rows = eval_path(data, inv["sourceRows"])
            from_field = inv["sourceFrom"]
            to_field = inv["sourceTargets"]
            expected_edges = [
                (row[from_field], target)
                for row in rows
                for target in row[to_field]
            ]
            edges = eval_path(data, inv["edges"])
            edge_from = inv["edgeFrom"]
            edge_to = inv["edgeTo"]
            actual_edges = [(e[edge_from], e[edge_to]) for e in edges]
            if actual_edges != expected_edges:
                errors.append(
                    f"{label}: invariant {inv_id!r} failed: {inv['edges']} "
                    f"({len(actual_edges)} edges) does not match flattened "
                    f"{inv['sourceRows']}.{to_field} ({len(expected_edges)} edges)"
                )
        else:
            errors.append(f"{label}: unsupported invariant type {inv_type!r} in {inv_id!r}")


def escape_cell(val: Any) -> str:
    if isinstance(val, list):
        return "<br>".join(escape_cell(str(item)) for item in val)
    text = "" if val is None else str(val)
    return text.replace("|", r"\|").replace("\n", "<br>")


def render_markdown(
    data: dict[str, Any],
    schema: dict[str, Any],
    render_spec: dict[str, Any],
    json_filename: str,
) -> str:
    title = schema.get("title")
    if not isinstance(title, str) or not title:
        raise ValueError("schema must define a non-empty top-level 'title'")

    header = (
        f"<!-- Generated from {json_filename} by scripts/render-docs-tables.py. "
        f"Do not edit by hand; regenerate with `python3 scripts/render-docs-tables.py`. -->"
    )
    lines: list[str] = [header, "", f"# {title}"]

    seen_anchors: set[str] = set()
    for table in render_spec.get("tables", []):
        lines.extend(["", f"## {table['title']}", ""])
        cols = table["columns"]
        lines.append("| " + " | ".join(col["title"] for col in cols) + " |")
        lines.append("| " + " | ".join("---" for _ in cols) + " |")
        rows = eval_path(data, table["rows"])
        anchor_prefix = table.get("anchor")
        for row in rows:
            cells: list[str] = []
            for idx, col in enumerate(cols):
                raw_val = eval_path(row, col["value"])
                cell_text = escape_cell(raw_val)
                if "link" in col and cell_text:
                    cell_text = f"[{cell_text}](#{col['link']}-{raw_val})"
                if idx == 0 and anchor_prefix:
                    anchor_id = f"{anchor_prefix}-{row['id']}"
                    if anchor_id in seen_anchors:
                        raise ValueError(f"duplicate anchor id {anchor_id!r}")
                    seen_anchors.add(anchor_id)
                    cell_text = f'<a id="{anchor_id}"></a>{cell_text}'
                cells.append(cell_text)
            lines.append("| " + " | ".join(cells) + " |")

    for graph in render_spec.get("graphs", []):
        lines.extend(
            [
                "",
                f"## {graph['title']}",
                "",
                "```mermaid",
                f"flowchart {graph['direction']}",
            ]
        )
        for node in eval_path(data, graph["nodes"]):
            label = str(eval_path(node, graph["label"])).replace('"', r'\"')
            lines.append(f'  {node["id"]}["{label}"]')
        if "edges" in graph:
            for edge in eval_path(data, graph["edges"]):
                lines.append(f'  {edge[graph["from"]]} --> {edge[graph["to"]]}')
        elif "sourceRows" in graph:
            for row in eval_path(data, graph["sourceRows"]):
                src = row[graph["from"]]
                for dst in row[graph["targets"]]:
                    lines.append(f"  {src} --> {dst}")
        else:
            raise ValueError(f"graph {graph.get('id')!r} must specify 'edges' or 'sourceRows'")
        lines.append("```")

    return "\n".join(lines) + "\n"


def check_markdown_links(
    md_path: pathlib.Path,
    text: str,
    anchor_cache: dict[pathlib.Path, set[str]],
    errors: list[str],
    *,
    only_gen_targets: bool = False,
) -> int:
    """Verify relative links and `#anchor` fragments resolve."""
    checked = 0
    try:
        rel_source = md_path.relative_to(ROOT)
    except ValueError:
        rel_source = md_path
    in_fence = False
    for line_no, line in enumerate(text.splitlines(), 1):
        stripped = line.lstrip()
        if stripped.startswith(("```", "~~~")):
            in_fence = not in_fence
            continue
        if in_fence:
            continue
        for match in MARKDOWN_LINK_RE.finditer(line):
            dest = match.group("destination")
            if dest.startswith("<") and dest.endswith(">"):
                dest = dest[1:-1]
            if re.match(r"^[a-zA-Z][a-zA-Z0-9+.-]*:", dest) or dest.startswith("//"):
                continue
            path_part, sep, frag = dest.partition("#")
            if only_gen_targets and ".gen.md" not in path_part:
                continue
            checked += 1
            target = md_path if not path_part else (md_path.parent / path_part).resolve()
            if not target.exists():
                errors.append(
                    f"{rel_source}:{line_no}: broken relative link {dest!r} "
                    f"(resolved to missing path)"
                )
                continue
            if sep and frag:
                if target.is_file() and target.suffix in (".md", ".mdx"):
                    anchors = collect_anchors(target, anchor_cache)
                    if frag not in anchors:
                        errors.append(
                            f"{rel_source}:{line_no}: broken anchor #{frag} in link {dest!r}"
                        )
    return checked


def discover_render_specs(explicit: list[str]) -> list[pathlib.Path]:
    if explicit:
        specs: list[pathlib.Path] = []
        for raw in explicit:
            p = pathlib.Path(raw).resolve()
            if p.is_dir():
                specs.extend(sorted(p.rglob("*.render.json")))
            elif p.name.endswith(".render.json") and p.is_file():
                specs.append(p)
            else:
                raise FileNotFoundError(f"not a directory or *.render.json file: {raw}")
        return sorted(set(specs))
    if not DOCS_DIR.is_dir():
        return []
    return sorted(DOCS_DIR.rglob("*.render.json"))


def citing_markdown_files() -> list[pathlib.Path]:
    files: list[pathlib.Path] = []
    for top in ("README.md", "conformance/README.md", "editors/README.md"):
        p = ROOT / top
        if p.is_file():
            files.append(p)
    if DOCS_DIR.is_dir():
        for p in DOCS_DIR.rglob("*.md"):
            if not p.name.endswith(".gen.md"):
                files.append(p)
    return sorted(set(files))


def load_json(path: pathlib.Path) -> Any:
    if not path.is_file():
        raise FileNotFoundError(f"missing required file: {path}")
    return json.loads(path.read_text(encoding="utf-8"))


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--check",
        action="store_true",
        help="Check that every .gen.md matches its JSON/schema/render spec and all links resolve.",
    )
    parser.add_argument(
        "paths",
        nargs="*",
        help="Optional directories or *.render.json files (default: docs/**/*.render.json).",
    )
    args = parser.parse_args(argv)

    try:
        render_paths = discover_render_specs(args.paths)
    except FileNotFoundError as exc:
        print(f"render-docs-tables: FATAL: {exc}", file=sys.stderr)
        return 2

    if not render_paths:
        mode = "checked" if args.check else "rendered"
        print(f"render-docs-tables: OK — 0 table specs {mode}.")
        return 0

    errors: list[str] = []
    anchor_cache: dict[pathlib.Path, set[str]] = {}
    total_links = 0

    for render_path in render_paths:
        stem = render_path.name[: -len(".render.json")]
        base_dir = render_path.parent
        data_path = base_dir / f"{stem}.json"
        schema_path = base_dir / f"{stem}.schema.json"
        inv_path = base_dir / f"{stem}.invariants.json"
        gen_path = base_dir / f"{stem}.gen.md"

        try:
            rel_label = str(data_path.relative_to(ROOT))
        except ValueError:
            rel_label = str(data_path)

        try:
            render_spec = load_json(render_path)
            data = load_json(data_path)
            schema = load_json(schema_path)
            inv_spec = load_json(inv_path) if inv_path.is_file() else None
        except (FileNotFoundError, json.JSONDecodeError, OSError) as exc:
            print(f"render-docs-tables: FATAL: {exc}", file=sys.stderr)
            return 2

        validate_schema(data, schema, rel_label, errors)
        if inv_spec is not None:
            check_invariants(data, inv_spec, rel_label, errors)

        try:
            rendered = render_markdown(data, schema, render_spec, data_path.name)
        except (KeyError, TypeError, ValueError) as exc:
            errors.append(f"{rel_label}: render failed: {exc}")
            continue

        if args.check:
            if not gen_path.is_file():
                errors.append(
                    f"{rel_label}: missing generated file {gen_path.name} "
                    f"(run `python3 scripts/render-docs-tables.py`)"
                )
                continue
            existing = gen_path.read_text(encoding="utf-8")
            if existing != rendered:
                diff = "".join(
                    difflib.unified_diff(
                        existing.splitlines(keepends=True),
                        rendered.splitlines(keepends=True),
                        fromfile=str(gen_path.name),
                        tofile=f"{gen_path.name} (expected)",
                        n=2,
                    )
                )
                errors.append(
                    f"{rel_label}: {gen_path.name} is out of date with {data_path.name}; "
                    f"run `python3 scripts/render-docs-tables.py`\n{diff.rstrip()}"
                )
            anchor_cache[gen_path.resolve()] = set(HTML_ANCHOR_RE.findall(rendered))
            total_links += check_markdown_links(
                gen_path, rendered, anchor_cache, errors
            )
        else:
            gen_path.write_text(rendered, encoding="utf-8")
            anchor_cache[gen_path.resolve()] = set(HTML_ANCHOR_RE.findall(rendered))
            total_links += check_markdown_links(
                gen_path, rendered, anchor_cache, errors
            )

    if not args.paths:
        for md_file in citing_markdown_files():
            total_links += check_markdown_links(
                md_file,
                md_file.read_text(encoding="utf-8"),
                anchor_cache,
                errors,
                only_gen_targets=True,
            )

    if errors:
        print("render-docs-tables: DRIFT OR VALIDATION FAILURE\n", file=sys.stderr)
        for err in errors:
            print(f"  - {err}", file=sys.stderr)
        return 1

    action = "checked" if args.check else "rendered"
    print(
        f"render-docs-tables: OK — {len(render_paths)} table spec(s) {action}, "
        f"{total_links} link(s) verified."
    )
    return 0


if __name__ == "__main__":
    sys.exit(main())
