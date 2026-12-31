//! Resolving an import DAG into one merged schema: traverse, then resolve each name.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::{Path, PathBuf};

use lute_core_span::Span;
use lute_manifest::deps::{DependencySink, Recorded};
use lute_manifest::relations::{EntityKindDecl, RelationDecl, kinds_to_domains};
use lute_manifest::snapshot::Domain;

use super::cache::{FileMemo, ParsedFile};
use super::graph::{Edge, detect_cycles, import_order, relax, resolve_edges};
use super::levels::{LevelDupCtx, LevelDupItem, emit_level_dups, pick_winner};
use super::parse::{ParsedDoc, read_and_parse};
use super::uses_diag;
use crate::meta::{FactDecl, RuleDecl, StateDecl, StateSchema};
#[cfg(doc)]
use crate::schema_import::ImportCache;
use crate::schema_import::{
    AT_PLACEHOLDER, ImportedTerminal, RelImports, SchemaImports, kind_shape_mismatch,
    missing_members, relation_sig_diff,
};

/// One document's `per:` family over a kind another reachable schema
/// declares (dsl 0.28.0), expanded against the merged kinds, and where its
/// key is in that document. Merged by the rules of every family (#196).
#[derive(Debug)]
struct PendingFamily {
    path: String,
    family: crate::meta::StateFamily,
    origin: crate::rel_schema::DeclOrigin,
}

/// Resolve a document's composition imports (dsl §9.2) into a merged schema.
/// `base_dir` is the importing document's directory; each `uses`/`extends` entry
/// is a relative path. `at` is the importing document's frontmatter span, used
/// for every diagnostic. TOTAL: any I/O/parse/cycle/dup failure yields a
/// diagnostic, never a panic; the merged schema is INDEPENDENT of the order
/// of the `uses`/`extends` entries (a same-level duplicate is reported at the
/// later import in that order).
pub fn resolve_imports(
    base_dir: &Path,
    uses: &[String],
    extends: &[String],
    at: Span,
) -> SchemaImports {
    resolve_imports_in(
        base_dir,
        uses,
        extends,
        at,
        None,
        DependencySink::none(),
        None,
    )
}

/// [`resolve_imports`], recording every lookup and file read in `sink`.
pub(crate) fn resolve_imports_recorded(
    base_dir: &Path,
    uses: &[String],
    extends: &[String],
    at: Span,
    sink: &DependencySink,
) -> SchemaImports {
    resolve_imports_in(base_dir, uses, extends, at, None, sink, None)
}

/// [`resolve_imports`], reading each imported file through `files` when
/// given. A file's parse depends on its text and `at` alone, so `files` is
/// only passed with `at` = [`AT_PLACEHOLDER`] ([`ImportCache::resolve`]).
/// Every `uses:`/`extends:` lookup is recorded in `sink`; each file read
/// outside `files` too (through `files`, the file's own entry records it).
/// `reached` receives every file the graph reached.
pub(crate) fn resolve_imports_in(
    base_dir: &Path,
    uses: &[String],
    extends: &[String],
    at: Span,
    files: Option<FileMemo<'_>>,
    sink: &DependencySink,
    reached: Option<&mut Vec<PathBuf>>,
) -> SchemaImports {
    let mut diags = Vec::new();

    // --- Phase 1: traverse the DAG, finalizing each file at its SHALLOWEST depth.
    // `dist` = min composition depth per canonical file; `parsed` = its declared
    // state/defs (parsed exactly once); `adj` = out-edges, for cycle detection.
    let mut dist: BTreeMap<PathBuf, usize> = BTreeMap::new();
    let mut parsed: BTreeMap<PathBuf, ParsedDoc> = BTreeMap::new();
    let mut adj: BTreeMap<PathBuf, Vec<(PathBuf, Edge)>> = BTreeMap::new();
    // 0-1 BFS deque: `uses` edges (weight 0) push to the FRONT, `extends` (weight
    // 1) to the BACK, so files pop in non-decreasing depth order and each is
    // finalized (and its edges relaxed) at its true minimum depth.
    let mut dq: VecDeque<(usize, PathBuf)> = VecDeque::new();

    // Seed from the root's own edges (the root is virtual, at depth 0).
    let mut roots = Vec::new();
    for canon in resolve_edges(base_dir, uses, Edge::Uses, &mut diags, at, sink) {
        relax(canon.clone(), 0, true, &mut dist, &mut dq);
        roots.push(canon);
    }
    for canon in resolve_edges(base_dir, extends, Edge::Extends, &mut diags, at, sink) {
        relax(canon.clone(), 1, false, &mut dist, &mut dq);
        roots.push(canon);
    }

    while let Some((d, canon)) = dq.pop_front() {
        // Skip a stale entry (a shallower depth was finalized after this push) or
        // a file already processed at its minimum depth.
        if let Some(&best) = dist.get(&canon)
            && best < d
        {
            continue;
        }
        if parsed.contains_key(&canon) {
            continue;
        }
        let (doc, uses_refs, extends_refs) = match files {
            Some(files) => {
                debug_assert!(at == AT_PLACEHOLDER);
                let file = files.memo.get_or_init_with(canon.clone(), || {
                    let file_sink = DependencySink::new(files.tracked);
                    let mut diags = Vec::new();
                    let (doc, uses, extends) = read_and_parse(&canon, &mut diags, at, &file_sink);
                    let parsed = ParsedFile {
                        doc,
                        uses,
                        extends,
                        diags,
                    };
                    (parsed, Recorded::new(Vec::new(), file_sink))
                });
                diags.extend(file.diags.iter().cloned());
                (file.doc.clone(), file.uses.clone(), file.extends.clone())
            }
            None => read_and_parse(&canon, &mut diags, at, sink),
        };
        let dir = canon
            .parent()
            .unwrap_or_else(|| Path::new("."))
            .to_path_buf();
        let mut out = Vec::new();
        for c in resolve_edges(&dir, &uses_refs, Edge::Uses, &mut diags, at, sink) {
            relax(c.clone(), d, true, &mut dist, &mut dq);
            out.push((c, Edge::Uses));
        }
        for c in resolve_edges(&dir, &extends_refs, Edge::Extends, &mut diags, at, sink) {
            relax(c.clone(), d + 1, false, &mut dist, &mut dq);
            out.push((c, Edge::Extends));
        }
        adj.insert(canon.clone(), out);
        parsed.insert(canon, doc);
    }
    if let Some(reached) = reached {
        reached.extend(parsed.keys().cloned());
    }

    // Directed-cycle detection over the reachable subgraph (DFS 3-coloring).
    detect_cycles(&adj, &mut diags, at);
    let order = import_order(&roots, &adj);

    // 0.3.0 T7: structural relation-decl validation (`E-ENTITY-KIND-SHAPE`,
    // `E-KIND-NAME-CLASH`/`E-RELATION-DUP` same-block dups,
    // `E-RELATION-EMPTY`/`-DOMAIN`, `E-DERIVE-TIER`,
    // `E-RELATION-RESERVED-WRITE`, `E-RESERVED-NAME`) runs per
    // IMPORTED file too — so a malformed decl surfaces at every document that
    // imports it, not only when that file is checked directly — reported at
    // the declaration's own line in that file (dsl 0.24 T3-6); the project
    // roll-up folds the importers' identical copies into one.
    for (canon, doc) in &parsed {
        // A name only an `add:` writes has no `kinds` origin; the `add:`
        // kind's own key is its home.
        let span_of = |name: &str| {
            doc.origins
                .relations
                .get(name)
                .or_else(|| doc.origins.kinds.get(name))
                .or_else(|| {
                    doc.kind_adds
                        .iter()
                        .find(|a| a.kind == name)
                        .and_then(|a| a.origin.as_ref())
                })
                .map_or(at, |o| o.span)
        };
        let key_at = |kind: &str, path: &[&str]| {
            let key = crate::rel_schema::kind_key_origin(kind, path);
            doc.origins.kind_keys.get(&key).map(|o| o.span)
        };
        let rel_key_at = |rel: &str, k: &str| {
            let key = crate::rel_schema::kind_key_origin(rel, &[k]);
            doc.origins.relation_keys.get(&key).map(|o| o.span)
        };
        let list_members = |kind: &str| {
            yaml_serde::from_str::<yaml_serde::Value>(&doc.raw_yaml)
                .ok()
                .and_then(|value| value.get("entities")?.get(kind)?.as_sequence().cloned())
                .map_or_default(|values| {
                    values
                        .into_iter()
                        .filter_map(|value| value.as_str().map(str::to_owned))
                        .collect()
                })
        };
        for d in crate::rel_schema::validate_rel_decls(
            &doc.rel_kinds,
            &doc.rel_relations,
            &span_of,
            &key_at,
            &rel_key_at,
            &list_members,
        ) {
            let origin = crate::rel_schema::DeclOrigin {
                file: canon.clone(),
                span: d.span,
            };
            diags.push(crate::rel_schema::at_origin(d, Some(&origin)));
        }
    }

    // --- Phase 2: gather EVERY declaration per NAME, then resolve deterministically.
    let mut state_by_name: BTreeMap<String, Vec<(PathBuf, usize, StateDecl)>> = BTreeMap::new();
    let mut def_by_name: BTreeMap<String, Vec<(PathBuf, usize, yaml_serde::Value)>> =
        BTreeMap::new();
    let mut kind_by_name: BTreeMap<String, Vec<(PathBuf, usize, EntityKindDecl)>> = BTreeMap::new();
    let mut relation_by_name: BTreeMap<String, Vec<(PathBuf, usize, RelationDecl)>> =
        BTreeMap::new();
    let mut enum_by_name: BTreeMap<String, Vec<(PathBuf, usize, Domain)>> = BTreeMap::new();
    let mut fact_entries: Vec<(usize, PathBuf, usize, FactDecl)> = Vec::new();
    let mut rule_entries: Vec<(usize, PathBuf, usize, RuleDecl)> = Vec::new();
    // A `per:` family no other reachable document declares a member of is
    // merged whole, as the one declaration of each of its members (spec
    // 0.49.0 §9.3); any other is merged member by member, as every path is.
    let mut lone_families: Vec<(String, usize, crate::meta::StateFamily)> = Vec::new();
    for (canon, doc) in &parsed {
        let depth = dist.get(canon).copied().unwrap_or(0);
        for (name, v) in &doc.defs {
            def_by_name
                .entry(name.clone())
                .or_default()
                .push((canon.clone(), depth, v.clone()));
        }
        for (name, decl) in &doc.rel_kinds.kinds {
            kind_by_name.entry(name.clone()).or_default().push((
                canon.clone(),
                depth,
                decl.clone(),
            ));
        }
        for (name, decl) in &doc.rel_relations.relations {
            relation_by_name.entry(name.clone()).or_default().push((
                canon.clone(),
                depth,
                decl.clone(),
            ));
        }
        // A pure `enums:` name never collides with this SAME doc's `entities:`
        // name in `doc.domains` (entities always win a same-doc clash, see
        // `ParsedDoc::domains`'s doc comment), so subtracting `rel_kinds.kinds`
        // recovers exactly this doc's project `enums:` names.
        for (name, dom) in &doc.domains {
            if !doc.rel_kinds.kinds.contains_key(name) {
                enum_by_name.entry(name.clone()).or_default().push((
                    canon.clone(),
                    depth,
                    dom.clone(),
                ));
            }
        }
        for (i, fact) in doc.facts.iter().enumerate() {
            fact_entries.push((depth, canon.clone(), i, fact.clone()));
        }
        for (i, rule) in doc.rules.iter().enumerate() {
            rule_entries.push((depth, canon.clone(), i, rule.clone()));
        }
    }

    // The merged entity kinds, before the state merge: a `per:` over a kind
    // another reachable schema declares (dsl 0.28.0) is expanded against
    // them, then merged as every other family is (#196). Their diagnostics
    // keep their place, after the defs'.
    let dup_ctx = LevelDupCtx {
        order: &order,
        at,
        sink,
    };
    let mut kind_diags = Vec::new();
    let mut rel_kinds: BTreeMap<String, EntityKindDecl> = BTreeMap::new();
    for (name, entries) in kind_by_name {
        // A depth level with >= 2 distinct files declaring the same entity-kind
        // NAME is a peer clash (spec §4/§4.1, decision D2) — never masked by a
        // closer `extends` override, which lives at a different depth.
        emit_level_dups(
            &LevelDupItem {
                code: "E-KIND-NAME-CLASH",
                noun: "entity kind",
                name: &name,
            },
            &entries,
            &|f| {
                parsed
                    .get(f)
                    .and_then(|d| d.origins.kinds.get(&name))
                    .cloned()
            },
            &dup_ctx,
            &mut kind_diags,
        );
        let Some((winner, winner_depth)) = pick_winner(&entries) else {
            continue;
        };
        // A deeper (`extends`-base) re-declaration must be a SUPERSET
        // re-listing of the base's members, same shape (decision D5); a
        // missing base member or a `members:`/`open:` shape flip is
        // `E-EXTENDS-RELATION-SIG`. The merged entry is the child's (winner's).
        for (_, depth, decl) in &entries {
            if *depth > winner_depth
                && let Some(msg) = kind_shape_mismatch(&winner.shape, &decl.shape)
            {
                kind_diags.push(uses_diag(
                        "E-EXTENDS-RELATION-SIG",
                        format!(
                            "entity kind `{name}` {msg}; an `extends` child must re-declare a superset of the base's members (dsl 0.3.0 §4.1)"
                        ),
                        at,
                    ));
            }
        }
        rel_kinds.insert(name, winner);
    }
    // dsl 0.26.0 §2.3: every imported `add:` extends the one imported
    // declaration of its kind (file order, so the report is deterministic).
    let kind_adds: Vec<crate::rel_schema::KindAdd> = parsed
        .values()
        .flat_map(|d| d.kind_adds.iter().cloned())
        .collect();
    kind_diags.extend(crate::rel_schema::apply_kind_adds(
        &mut rel_kinds,
        &kind_adds,
        &|kind| {
            parsed
                .iter()
                .filter(|(_, d)| d.rel_kinds.kinds.contains_key(kind))
                .min_by_key(|(p, _)| (dist.get(*p).copied().unwrap_or(0), *p))
                .and_then(|(_, d)| crate::rel_schema::kind_home(&d.origins, kind, sink))
        },
        sink,
    ));
    // dsl 0.26.0 §2.3: a parent's domain holds its sub-kinds' members too
    // (`rel.kinds` keeps the lists as declared; `build_rel_vocab` implies
    // them once the document's own decls are overlaid), in declaration
    // order: file by file, shallowest first, then by path.
    let mut files: Vec<(&PathBuf, &ParsedDoc)> = parsed.iter().collect();
    files.sort_by_key(|(p, _)| (dist.get(*p).copied().unwrap_or(0), *p));
    let mut kind_order: Vec<String> = Vec::new();
    for name in files.iter().flat_map(|(_, d)| &d.rel_kinds.order) {
        if rel_kinds.contains_key(name) && !kind_order.contains(name) {
            kind_order.push(name.clone());
        }
    }
    let mut implied_kinds = rel_kinds.clone();
    lute_manifest::relations::imply_sub_kind_members(&mut implied_kinds, &kind_order);

    // dsl 0.28.0: each document's `per:` families over a kind another
    // reachable schema declares, with where each is declared. Their faults
    // and index entries keep their place, after the relational merge.
    let mut shared_members = BTreeMap::new();
    let mut pending: BTreeMap<&PathBuf, Vec<PendingFamily>> = BTreeMap::new();
    let mut pending_index = Vec::new();
    let mut pending_faults = Vec::new();
    // A `per:` row whose kind was refused keeps its name.
    let mut pending_refused = BTreeSet::new();
    for (canon, doc) in &parsed {
        for (p, origin) in &doc.per_pending {
            let (families, index, faults) = crate::meta::expand_per_pending(
                std::slice::from_ref(p),
                &implied_kinds,
                &mut shared_members,
            );
            if families.is_empty() {
                pending_refused.insert(p.path.clone());
            }
            pending
                .entry(canon)
                .or_default()
                .extend(families.into_iter().map(|(path, family)| PendingFamily {
                    path,
                    family,
                    origin: origin.clone(),
                }));
            pending_index.extend(index);
            pending_faults.extend(
                faults
                    .into_iter()
                    .map(|d| crate::rel_schema::at_origin(d, Some(origin))),
            );
        }
    }
    let no_pending = Vec::new();
    let pending_of = |f: &PathBuf| pending.get(f).unwrap_or(&no_pending);
    // Whether a document other than `canon` declares a member of `family`
    // at `path`, itself or through a pending family at that path.
    let declared_elsewhere = |canon: &PathBuf, path: &str, family: &crate::meta::StateFamily| {
        parsed.iter().any(|(other, d)| {
            other != canon
                && (d.state.declares_member_of(path, family)
                    || pending_of(other).iter().any(|p| p.path == path))
        })
    };
    for (canon, doc) in &parsed {
        let depth = dist.get(canon).copied().unwrap_or(0);
        for (path, decl) in doc.state.explicit() {
            state_by_name.entry(path.clone()).or_default().push((
                canon.clone(),
                depth,
                decl.clone(),
            ));
        }
        // The document's own families, then its pending ones: one rule
        // for both (#196).
        let own = doc.state.families().iter();
        let expanded = pending_of(canon).iter().map(|p| (&p.path, &p.family));
        for (path, family) in own.chain(expanded) {
            if !declared_elsewhere(canon, path, family) {
                lone_families.push((path.clone(), depth, family.clone()));
                continue;
            }
            for (key, decl) in doc.state.family_entries(path, family) {
                state_by_name
                    .entry(key)
                    .or_default()
                    .push((canon.clone(), depth, decl.clone()));
            }
        }
    }
    // Where `path` is declared in `f`: its own origin, else the key of the
    // pending family listing it.
    let state_origin = |f: &Path, path: &str| {
        let doc = parsed.get(f)?;
        if let Some(o) = doc.origins.state.get(path) {
            return Some(o.into_owned());
        }
        let (family, member) = path.rsplit_once('.')?;
        pending
            .get(&f.to_path_buf())?
            .iter()
            .find(|p| p.path == family && p.family.member(member).is_some())
            .map(|p| p.origin.clone())
    };

    let mut state = StateSchema::default();
    let mut state_overridable = BTreeSet::new();
    // State paths two same-level imports declare differently: which type
    // the documents meant is unknown, so what follows from it is not
    // reported beside the duplicate.
    let mut clashing = BTreeSet::new();
    for (path, entries) in state_by_name {
        // A depth level with >= 2 distinct files is a same-level collision — a
        // `uses` peer dup or a base-base dup, ALWAYS reported (never masked by a
        // closer override, which lives at a different depth).
        let levels = emit_level_dups(
            &LevelDupItem {
                code: "E-USES-DUP-STATE",
                noun: "state path",
                name: &path,
            },
            &entries,
            &|f| state_origin(f, &path),
            &dup_ctx,
            &mut diags,
        );
        if levels.iter().any(|level| {
            let mut decls = entries.iter().filter(|(_, d, _)| d == level);
            let first = decls.next().map(|(_, _, s)| s);
            decls.any(|(_, _, s)| Some(s) != first)
        }) {
            clashing.insert(path.clone());
        }
        let Some((winner, winner_depth)) = pick_winner(&entries) else {
            continue;
        };
        // A deeper (overridden) base may refine the default but not the persisted
        // TYPE: flag every deeper decl whose type differs from the winner's.
        for (_, depth, decl) in &entries {
            if *depth > winner_depth && decl.ty != winner.ty {
                diags.push(uses_diag(
                    "E-EXTENDS-STATE-TYPE",
                    format!(
                        "state path `{path}` overrides base declared type {:?} with {:?}; persisted state must keep a stable type",
                        decl.ty, winner.ty
                    ),
                    at,
                ));
            }
        }
        if winner_depth >= 1 {
            state_overridable.insert(path.clone());
        }
        state.decls.insert(path, winner);
    }
    let mut family_overridable = BTreeSet::new();
    for (path, depth, family) in lone_families {
        if depth >= 1 {
            family_overridable.insert(path.clone());
        }
        // Only its own document's explicit paths can name a member: those
        // already shadow it there.
        state
            .decls
            .insert_family(path, family, crate::meta::Precedence::KeepExisting);
    }
    state.faulty = parsed
        .values()
        .flat_map(|d| d.faulty.iter().cloned())
        .collect();
    state.faulty.extend(clashing);
    state.faulty.extend(pending_refused);
    state.clock_rejected = parsed.values().any(|d| d.clock_rejected);
    for d in parsed.values() {
        for (path, decl) in &d.invalid {
            state
                .invalid
                .entry(path.clone())
                .or_insert_with(|| decl.clone());
        }
    }

    let mut defs = BTreeMap::new();
    let mut def_origins = BTreeMap::new();
    for (name, entries) in def_by_name {
        emit_level_dups(
            &LevelDupItem {
                code: "E-USES-DUP-DEF",
                noun: "def",
                name: &name,
            },
            &entries,
            &|f| {
                parsed
                    .get(f)
                    .and_then(|d| d.origins.defs.get(&name))
                    .cloned()
            },
            &dup_ctx,
            &mut diags,
        );
        if let Some((winner, winner_depth)) = pick_winner(&entries) {
            // `pick_winner`'s own tie-break: the byte-least path at the depth.
            if let Some(file) = entries
                .iter()
                .filter(|(_, d, _)| *d == winner_depth)
                .map(|(p, _, _)| p)
                .min()
            {
                def_origins.insert(name.clone(), file.clone());
            }
            defs.insert(name, winner);
        }
    }

    diags.extend(kind_diags);

    let mut rel_relations: BTreeMap<String, RelationDecl> = BTreeMap::new();
    for (name, entries) in relation_by_name {
        emit_level_dups(
            &LevelDupItem {
                code: "E-USES-DUP-RELATION",
                noun: "relation",
                name: &name,
            },
            &entries,
            &|f| {
                parsed
                    .get(f)
                    .and_then(|d| d.origins.relations.get(&name))
                    .cloned()
            },
            &dup_ctx,
            &mut diags,
        );
        let Some((winner, winner_depth)) = pick_winner(&entries) else {
            continue;
        };
        // A deeper (`extends`-base) re-declaration must match the FULL decl —
        // `args`+`tier`+`derive`+`reserved`+`key` (decision D5, a differing
        // functional key silently changes engine auto-invalidation semantics).
        for (_, depth, decl) in &entries {
            if *depth > winner_depth {
                let diff = relation_sig_diff(&winner, decl);
                if !diff.is_empty() {
                    diags.push(uses_diag(
                        "E-EXTENDS-RELATION-SIG",
                        format!(
                            "relation `{name}` re-declaration differs from its `extends` base in {}; a re-declared relation must match the full base decl (dsl 0.3.0 §4.1)",
                            diff.join(", ")
                        ),
                        at,
                    ));
                }
            }
        }
        rel_relations.insert(name, winner);
    }

    let mut rel_enums: BTreeMap<String, Domain> = BTreeMap::new();
    for (name, entries) in enum_by_name {
        emit_level_dups(
            &LevelDupItem {
                code: "E-USES-DUP-RELATION",
                noun: "enum",
                name: &name,
            },
            &entries,
            &|f| {
                parsed
                    .get(f)
                    .and_then(|d| d.origins.domains.get(&name))
                    .cloned()
            },
            &dup_ctx,
            &mut diags,
        );
        let Some((winner, winner_depth)) = pick_winner(&entries) else {
            continue;
        };
        for (_, depth, base_members) in &entries {
            if *depth > winner_depth {
                let missing = missing_members(&winner.members, &base_members.members);
                if !missing.is_empty() {
                    diags.push(uses_diag(
                        "E-EXTENDS-RELATION-SIG",
                        format!(
                            "enum `{name}` is missing base member(s) {missing:?}; an `extends` child must re-declare a superset of the base's members (dsl 0.3.0 §4.1)"
                        ),
                        at,
                    ));
                }
            }
        }
        rel_enums.insert(name, winner);
    }

    // Project the RESOLVED kinds/enums into the flat `Domain` shape the
    // 0.2.2 attr layer's `Type::Domain` resolution already consumes (same
    // "entities win a same-name clash" precedence `TypedMeta::domains` uses
    // per-doc: the enum projection runs first, `kinds_to_domains` overwrites).
    let mut domains: BTreeMap<String, Domain> = rel_enums
        .iter()
        .map(|(name, dom)| (name.clone(), dom.clone()))
        .collect();
    // A parent's domain holds its sub-kinds' members too (`implied_kinds`,
    // computed before the state merge).
    domains.extend(kinds_to_domains(&implied_kinds));

    fact_entries.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2)));
    rule_entries.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2)));
    let facts: Vec<FactDecl> = fact_entries.into_iter().map(|(_, _, _, f)| f).collect();
    let rules: Vec<RuleDecl> = rule_entries.into_iter().map(|(_, _, _, r)| r).collect();
    let mut indexed_state: BTreeMap<String, String> = parsed
        .values()
        .flat_map(|doc| doc.state_index.iter().map(|(p, k)| (p.clone(), k.clone())))
        .collect();
    indexed_state.extend(pending_index);
    diags.extend(pending_faults);

    // Every `<quest id>` reachable via the import graph (dsl 0.2.0 §6.3): unlike
    // `state`/`defs` above, quest-id uniqueness is NOT depth-scoped (no
    // `extends` "closer override wins" relaxation applies — a quest id is a
    // flat, global identity, §6.3) — ANY id declared by >= 2 DISTINCT reachable
    // files collides, regardless of their depths.
    let mut quest_by_name: BTreeMap<String, Vec<PathBuf>> = BTreeMap::new();
    for (canon, doc) in &parsed {
        for id in &doc.quest_ids {
            quest_by_name
                .entry(id.clone())
                .or_default()
                .push(canon.clone());
        }
    }
    let mut imported_quest_ids: BTreeMap<String, PathBuf> = BTreeMap::new();
    for (id, mut files) in quest_by_name {
        files.sort();
        files.dedup();
        if files.len() >= 2 {
            diags.push(uses_diag(
                "E-QUEST-ID-DUP",
                format!(
                    "duplicate `<quest id=\"{id}\">` across imports (`{}` and `{}`); quest \
                     ids must be unique project-wide (dsl 0.2.0 §6.3)",
                    files[0].display(),
                    files[1].display()
                ),
                at,
            ));
        }
        imported_quest_ids.insert(id, files[0].clone());
    }

    // The lore mirror (dsl 0.19.0 §3): entry ids are a flat, project-wide
    // identity exactly as quest ids are.
    let mut entry_by_name: BTreeMap<String, Vec<PathBuf>> = BTreeMap::new();
    for (canon, doc) in &parsed {
        for id in &doc.entry_ids {
            entry_by_name
                .entry(id.clone())
                .or_default()
                .push(canon.clone());
        }
    }
    let mut imported_entry_ids: BTreeMap<String, PathBuf> = BTreeMap::new();
    for (id, mut files) in entry_by_name {
        files.sort();
        files.dedup();
        if files.len() >= 2 {
            diags.push(uses_diag(
                crate::lore::E_ENTRY_ID_DUP,
                format!(
                    "duplicate `<entry id=\"{id}\">` across imports (`{}` and `{}`); entry \
                     ids must be unique across the project (dsl 0.19.0 §3)",
                    files[0].display(),
                    files[1].display()
                ),
                at,
            ));
        }
        imported_entry_ids.insert(id, files[0].clone());
    }

    let mut cast: BTreeMap<String, lute_manifest::schema::CastMember> = BTreeMap::new();
    for doc in parsed.values() {
        for c in &doc.cast {
            cast.entry(c.id.clone()).or_insert_with(|| c.clone());
        }
    }
    // dsl 0.24.0 §1: every import-reachable `clock:`, path order —
    // `crate::clock::check_clock` reports more than one.
    let clock: Vec<(PathBuf, lute_manifest::clock::ClockDecl, Span)> = parsed
        .iter()
        .filter_map(|(path, doc)| doc.clock.clone().map(|(c, at)| (path.clone(), c, at)))
        .collect();
    let terminal: Vec<ImportedTerminal> = parsed
        .iter()
        .filter_map(|(path, doc)| {
            doc.terminal
                .clone()
                .map(|(when, span, persists)| ImportedTerminal {
                    file: path.clone(),
                    when,
                    span,
                    persists,
                })
        })
        .collect();
    let seasons: Vec<(PathBuf, crate::season::Seasons, Span)> = parsed
        .iter()
        .filter_map(|(path, doc)| doc.seasons.clone().map(|(s, at, _)| (path.clone(), s, at)))
        .collect();
    let season_lives = parsed
        .iter()
        .filter_map(|(path, doc)| {
            doc.seasons
                .as_ref()
                .map(|(_, _, lives)| (path.clone(), lives.clone()))
        })
        .collect();

    // dsl 0.24 T3-6: each resolved name's home — the shallowest declaring
    // file, byte-least on a tie (`pick_winner`'s own rule); rules and facts
    // union, so each keeps the first file (depth, path order) declaring it.
    let mut by_depth: Vec<(usize, &PathBuf, &ParsedDoc)> = parsed
        .iter()
        .map(|(p, d)| (dist.get(p).copied().unwrap_or(0), p, d))
        .collect();
    by_depth.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.cmp(b.1)));
    let mut origins = crate::rel_schema::DeclOrigins::default();
    let mut unparsed_heads = BTreeSet::new();
    for (_, canon, doc) in &by_depth {
        for (dst, src) in [
            (&mut origins.relations, &doc.origins.relations),
            (&mut origins.kinds, &doc.origins.kinds),
            (&mut origins.defs, &doc.origins.defs),
            (&mut origins.rules, &doc.origins.rules),
            (&mut origins.facts, &doc.origins.facts),
            (&mut origins.domains, &doc.origins.domains),
            (&mut origins.members, &doc.origins.members),
            (&mut origins.cast, &doc.origins.cast),
            (&mut origins.kind_keys, &doc.origins.kind_keys),
            (&mut origins.enum_labels, &doc.origins.enum_labels),
        ] {
            for (k, v) in src {
                dst.entry(k.clone()).or_insert_with(|| v.clone());
            }
        }
        origins.state.merge_first(&doc.origins.state);
        // Its families over another schema's kind (#196), after its own
        // declarations: the same closest-first order as the state merge.
        for p in pending_of(canon) {
            origins.state.add_family_at(
                &p.path,
                std::sync::Arc::clone(p.family.shared_members()),
                p.origin.clone(),
            );
        }
        unparsed_heads.extend(doc.failed_heads.iter().cloned());
    }
    // Where each imported `add:` member is written — the first `add:` of it
    // in file order, like `apply_kind_adds` keeps.
    for add in &kind_adds {
        let Some(origin) = &add.origin else { continue };
        for (m, span) in add.members.iter().zip(&add.member_spans) {
            let Some(span) = span else { continue };
            origins
                .added
                .entry(crate::rel_schema::member_origin_key(&add.kind, m))
                .or_insert_with(|| crate::rel_schema::DeclOrigin {
                    file: origin.file.clone(),
                    span: *span,
                });
        }
    }

    SchemaImports {
        state,
        defs,
        def_origins,
        domains,
        files: parsed.keys().cloned().collect(),
        diags,
        state_overridable,
        family_overridable,
        imported_quest_ids,
        cast,
        imported_entry_ids,
        clock,
        terminal,
        seasons,
        season_lives,
        rel: RelImports {
            kinds: rel_kinds,
            kind_order,
            relations: rel_relations,
            enums: rel_enums
                .iter()
                .map(|(k, v)| (k.clone(), v.members.clone()))
                .collect(),
            enum_labels: rel_enums
                .iter()
                .filter(|(_, v)| !v.labels.is_empty())
                .map(|(k, v)| (k.clone(), v.labels.clone()))
                .collect(),
            facts,
            rules,
            indexed_state,
            origins,
            unparsed_heads,
        },
    }
}
