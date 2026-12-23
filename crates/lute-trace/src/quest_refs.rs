//! dsl 0.5.1 §1.1: the set of reserved `quest.<id>.state`/
//! `quest.<id>.objectives.<oid>.done` paths a document actually
//! REFERENCES — in a `<match subject=…>` subject, a `<when>`/`when=` guard, an
//! interpolation, or any other CEL slot
//! ([`lute_syntax::walk::for_each_cel_slot`]'s canonical pre-order visits
//! every one, exhaustively). [`crate::mock::validate`] admits a `--state`
//! mock on a reserved path iff it is a member of this set — narrowing
//! `E-TRACE-MOCK-UNDECLARED` so a writer can preview the arm a
//! reserved-path read selects (§1.1) without `trace` gaining a
//! cross-document quest catalog.

use std::collections::BTreeSet;

use cel_parser::ast::{EntryExpr, Expr};
use lute_cel::CelArena;
use lute_cel::path::static_path_string as expr_path;
use lute_syntax::ast::Document;

use lute_runtime::eval::is_reserved_quest_path;

/// Every reserved quest path referenced anywhere in `doc` (§1.1). Each
/// [`lute_syntax::ast::CelSlot`]'s `raw` text is re-parsed fresh into a
/// scratch [`CelArena`] ("never trust `slot.ast`"), kept local here rather than
/// depending on `validate`'s pipeline position (it happens to run BEFORE
/// `normalize`/`expand` ever touch `doc`, but re-parsing avoids this
/// module silently relying on that ordering fact). A slot that fails to
/// parse (gate-proven unreachable post-`check()`) contributes nothing; an
/// empty/whitespace-only `raw` (a structural gap) is skipped without
/// attempting to parse it.
pub fn collect_referenced_reserved_quest_paths(doc: &Document) -> BTreeSet<String> {
    collect_referenced(doc, is_reserved_quest_path)
}

/// Every reserved `entry.<id>.read` path (dsl 0.19.0 §5) referenced
/// anywhere in `doc` — the entry analogue of
/// [`collect_referenced_reserved_quest_paths`], same walk, same admission
/// role in [`crate::mock::validate`].
pub(crate) fn collect_referenced_entry_read_paths(doc: &Document) -> BTreeSet<String> {
    collect_referenced(
        doc,
        lute_manifest::semantics::cel_paths::is_reserved_entry_read,
    )
}

fn collect_referenced(doc: &Document, keep: fn(&str) -> bool) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    lute_syntax::walk::for_each_cel_slot(doc, &mut |slot| {
        collect_referenced_in_raw(&slot.raw, keep, &mut out);
    });
    out
}

/// Add every reserved path (per `keep`) that the CEL text `raw` reads. Used
/// for the document's AST slots and for condition text that lives outside
/// the AST — a scene beat's frontmatter `when:` (dsl 0.21.0 §3.1).
pub(crate) fn collect_referenced_in_raw(
    raw: &str,
    keep: fn(&str) -> bool,
    out: &mut BTreeSet<String>,
) {
    let raw = raw.trim();
    if raw.is_empty() {
        return;
    }
    let mut arena = CelArena::default();
    let Ok(handle) = lute_cel::parse_slot(&mut arena, raw, 0) else {
        return;
    };
    let Some(rec) = arena.get(handle) else {
        return;
    };
    collect_paths(&rec.expr, keep, out);
}

/// Add `quest.<id>.state` for every `completed("id")` / `active("id")` atom
/// of the prerequisite `after` (a scene's `after:`, a bundle beat's
/// `after=`, dsl 0.25.0 §3) — the eligibility premise reads that quest's
/// state, so a `quests:` seed of it can change the verdict (dsl 0.26.0 §7).
pub(crate) fn collect_prereq_quest_paths(after: &str, out: &mut BTreeSet<String>) {
    if after.trim().is_empty() {
        return;
    }
    let span = crate::mock::synthetic_span();
    let Some(f) = lute_check::parse_prereq(after, span).0 else {
        return;
    };
    for atom in lute_manifest::semantics::prereq::atoms(&f) {
        match atom {
            lute_manifest::semantics::prereq::Atom::Completed(q)
            | lute_manifest::semantics::prereq::Atom::Active(q) => {
                out.insert(format!("quest.{q}.state"));
            }
            lute_manifest::semantics::prereq::Atom::Visited(_) => {}
        }
    }
}

/// Collect every maximal reserved path (as decided by `keep`) referenced in
/// `expr`, recursing into every sub-expression (call args, list/map/struct
/// elements, comprehensions) — mirrors `lute-check/src/cel_paths.rs`'s
/// `walk` (`pub(crate)` there, so not reusable across the D1 quarantine
/// boundary), simplified: this module only needs PRESENCE, never the
/// guard/read role distinction `check`'s definite-assignment pass needs.
fn collect_paths(expr: &Expr, keep: fn(&str) -> bool, out: &mut BTreeSet<String>) {
    match expr {
        Expr::Ident(_) => {
            if let Some(path) = expr_path(expr) {
                if keep(&path) {
                    out.insert(path);
                }
            }
        }
        Expr::Select(sel) => {
            if let Some(path) = expr_path(expr) {
                if keep(&path) {
                    out.insert(path);
                }
            } else {
                // Chain bottoms out in a non-ident (e.g. `f(x).field`): not
                // a static path, but its operand may still contain reads.
                collect_paths(&sel.operand.expr, keep, out);
            }
        }
        // `quest["zero-coke-001"]["state"]`: a quoted member ends the path.
        Expr::Call(call)
            if call.func_name == cel_parser::ast::operators::INDEX && expr_path(expr).is_some() =>
        {
            if let Some(path) = expr_path(expr).filter(|p| keep(p)) {
                out.insert(path);
            }
        }
        Expr::Call(call) => {
            if let Some(target) = &call.target {
                collect_paths(&target.expr, keep, out);
            }
            for arg in &call.args {
                collect_paths(&arg.expr, keep, out);
            }
        }
        Expr::List(list) => {
            for el in &list.elements {
                collect_paths(&el.expr, keep, out);
            }
        }
        Expr::Map(map) => {
            for entry in &map.entries {
                collect_entry(&entry.expr, keep, out);
            }
        }
        Expr::Struct(st) => {
            for entry in &st.entries {
                collect_entry(&entry.expr, keep, out);
            }
        }
        Expr::Comprehension(c) => {
            collect_paths(&c.iter_range.expr, keep, out);
            collect_paths(&c.accu_init.expr, keep, out);
            collect_paths(&c.loop_cond.expr, keep, out);
            collect_paths(&c.loop_step.expr, keep, out);
            collect_paths(&c.result.expr, keep, out);
        }
        Expr::Literal(_) | Expr::Unspecified => {}
    }
}

fn collect_entry(entry: &EntryExpr, keep: fn(&str) -> bool, out: &mut BTreeSet<String>) {
    match entry {
        EntryExpr::MapEntry(m) => {
            collect_paths(&m.key.expr, keep, out);
            collect_paths(&m.value.expr, keep, out);
        }
        EntryExpr::StructField(f) => collect_paths(&f.value.expr, keep, out),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doc_for(text: &str) -> Document {
        let (doc, diags) = lute_syntax::parse(text);
        assert!(diags.is_empty(), "fixture must parse clean: {diags:?}");
        doc
    }

    #[test]
    fn collects_match_subject_and_guard_reads() {
        let doc = doc_for(
            "---\nkind: scene\ncharacter: x\nseason: 1\nepisode: 1\n---\n## Shot 1.\n\
             <match subject=\"quest.foo.state\">\n\
             <when is=\"active\" test=\"quest.foo.objectives.bar.done\">\n@x: a\n</when>\n\
             <otherwise>\n@x: b\n</otherwise>\n\
             </match>\n",
        );
        let refs = collect_referenced_reserved_quest_paths(&doc);
        assert!(refs.contains("quest.foo.state"), "{refs:?}");
        assert!(refs.contains("quest.foo.objectives.bar.done"), "{refs:?}");
        assert_eq!(refs.len(), 2, "{refs:?}");
    }

    #[test]
    fn ignores_ordinary_declared_paths_and_unreferenced_reserved_paths() {
        let doc = doc_for(
            "---\nkind: scene\ncharacter: x\nseason: 1\nepisode: 1\n\
             state:\n  run.flag: { type: bool, default: false }\n---\n## Shot 1.\n\
             <match subject=\"run.flag\">\n<when is=\"true\">\n@x: a\n</when>\n\
             <otherwise>\n@x: b\n</otherwise>\n</match>\n",
        );
        let refs = collect_referenced_reserved_quest_paths(&doc);
        assert!(refs.is_empty(), "{refs:?}");
    }
}
