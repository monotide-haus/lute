#!/usr/bin/env python3
"""Check the Neovim query mirror, editors/nvim/queries/lute/*.scm.

Each file there is a byte-for-byte copy of the file of the same name in
tree-sitter-lute/queries/. No difference is allowed: Neovim reads the
grammar's capture names and predicates as written, and Lute inherits no other
language's queries, so no `; inherits:` line is needed.

Every node those queries name must also exist in
tree-sitter-lute/src/node-types.json, since one unknown name makes tree-sitter
reject the whole query file.
"""

import difflib
import json
import pathlib
import re
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
CANON = ROOT / "tree-sitter-lute" / "queries"
MIRROR = ROOT / "editors" / "nvim" / "queries" / "lute"
NODE_TYPES = ROOT / "tree-sitter-lute" / "src" / "node-types.json"

# A comment, a string, a bracket, or any other word.
TOKEN = re.compile(r';[^\n]*|"(?:\\.|[^"\\])*"|[()\[\]]|[^\s()\[\]";]+')


def node_names(query: str):
    """Yield `(name, named)` for every node pattern in `query`."""
    tokens = [t for t in TOKEN.findall(query) if not t.startswith(";")]
    predicate = 0  # bracket depth inside a `(#...)`, whose strings are not nodes
    for i, token in enumerate(tokens):
        following = tokens[i + 1] if i + 1 < len(tokens) else ""
        if predicate:
            predicate += {"(": 1, ")": -1}.get(token, 0)
        elif token == "(":
            if following.startswith("#"):
                predicate = 1
            elif following != "_" and re.fullmatch(r"[A-Za-z_]\w*", following):
                yield following, True
        elif token.startswith('"'):
            yield json.loads(token), False


def main() -> int:
    types = json.loads(NODE_TYPES.read_text(encoding="utf-8"))
    known = {(t["type"], t["named"]) for t in types}
    failures: list[str] = []
    names = sorted({p.name for d in (CANON, MIRROR) for p in d.glob("*.scm")})
    for name in names:
        canon, mirror = CANON / name, MIRROR / name
        if not canon.is_file() or not mirror.is_file():
            missing = mirror if canon.is_file() else canon
            failures.append(f"{missing.relative_to(ROOT)}: missing")
            continue
        if canon.read_bytes() != mirror.read_bytes():
            diff = difflib.unified_diff(
                canon.read_text(encoding="utf-8").splitlines(),
                mirror.read_text(encoding="utf-8").splitlines(),
                str(canon.relative_to(ROOT)),
                str(mirror.relative_to(ROOT)),
                lineterm="",
                n=0,
            )
            failures.append("\n".join(diff) or f"{name}: line endings differ")
        for node, named in sorted(set(node_names(canon.read_text(encoding="utf-8")))):
            if (node, named) not in known:
                shown = f"({node})" if named else f'"{node}"'
                failures.append(
                    f"{canon.relative_to(ROOT)}: {shown} is not in "
                    f"{NODE_TYPES.relative_to(ROOT)}"
                )
    if not names:
        failures.append(f"no query files under {CANON.relative_to(ROOT)}")
    if failures:
        for msg in failures:
            print(msg, file=sys.stderr)
        return 1
    print(f"nvim query mirror matches the grammar queries ({', '.join(names)}).")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
