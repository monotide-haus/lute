//! Building the merged vocabulary of one document, with its merged checks and seed checks.

use std::collections::{BTreeMap, BTreeSet};

use lute_core_span::{Diagnostic, Span};
use lute_manifest::deps::DependencySink;
use lute_manifest::relations::{EntityKindDecl, KindShape};
use lute_manifest::snapshot::Domain;
use lute_syntax::ast::Meta;

use super::kinds::check_sub_kinds;
use crate::meta::{TypedMeta, meta_key_span};
use crate::rel_schema::{
    DeclOrigin, E_DOMAIN_NAME_CLASH, E_ENTITY_KIND_CLASH, E_EXTENDS_RELATION_SIG,
    E_FACT_KEY_CONFLICT, E_KIND_NAME_CLASH, E_RELATION_DECL, E_RELATION_DOMAIN,
    E_RETRACT_WILDCARD_ASSERT, E_RULE_EXCLUSIVE, KindAdd, RelVocab, add_member_spans,
    apply_kind_adds, at_origin, check_atom, check_member_dups, diag, domain_clash_message,
    kind_home, kind_key_span, kind_list_spans, member_origin_key, meta_position, origin_display,
    validate_rel_decls,
};
use crate::schema_import::{
    SchemaImports, kind_shape_mismatch, missing_members, relation_sig_diff,
};
use crate::seed_keys::{SeedKeys, key_conflict_message, keyed_seed};

/// The pure `enums:` names this document declares inline. `typed.domains`
/// (dsl §3/A3) mixes project `enums:` and `entities:` projections with
/// entities winning a same-name clash (`TypedMeta::domains`'s doc comment);
/// subtracting `typed.rel_kinds.kinds`'s keys recovers exactly the `enums:`
/// names — the SAME trick `schema_import::resolve_imports` uses for each
/// imported file's `ParsedDoc::domains`.
fn inline_enums(typed: &TypedMeta) -> BTreeMap<String, Vec<String>> {
    typed
        .domains
        .iter()
        .filter(|(name, _)| !typed.rel_kinds.kinds.contains_key(*name))
        .map(|(name, dom)| (name.clone(), dom.members.clone()))
        .collect()
}

/// Merge `imports.rel` with this document's inline decls, run the merged-
/// vocabulary checks (§3.1/§4), and validate seed `facts:` (incl. D12).
/// `domains` = `merge_domains` output (plugin/core ∪ project). `sink`
/// records the filesystem probes that name an imported schema in a message
/// ([`origin_display`]); the vocab memo's build records them, a per-document
/// fold passes [`DependencySink::none`].
pub fn build_rel_vocab(
    imports: &SchemaImports,
    typed: &TypedMeta,
    domains: &BTreeMap<String, Domain>,
    meta: &Meta,
    sink: &DependencySink,
) -> (RelVocab, Vec<Diagnostic>) {
    let mut diags = Vec::new();
    let span_of = |name: &str| meta_key_span(meta, name);

    // Start from the resolved imports, overlay this document's inline decls.
    // An inline redeclaration of an imported name uses the SAME D5
    // growth/full-match rule Task 6 uses for an `extends` child vs its base
    // (regardless of whether the import edge was `uses:` or `extends:` — by
    // the time it reaches here, `imports.rel` is already the DAG-resolved
    // vocabulary, and an inline decl always plays the "child" role over it).
    let mut kinds = imports.rel.kinds.clone();
    for (name, decl) in &typed.rel_kinds.kinds {
        if let Some(base) = kinds.get(name)
            && let Some(msg) = kind_shape_mismatch(&decl.shape, &base.shape)
        {
            diags.push(diag(
                    E_EXTENDS_RELATION_SIG,
                    format!(
                        "entity kind `{name}` {msg}; an inline re-declaration must re-declare a superset of the imported base's members (dsl 0.3.0 §4.1)"
                    ),
                    span_of(name),
                ));
        }
        kinds.insert(name.clone(), decl.clone());
    }
    // dsl 0.26.0 §2.3: this document's own `add:`s extend the kind one
    // import declares (imported `add:`s were merged in `resolve_imports`).
    let inline_adds: Vec<KindAdd> = typed
        .rel_kinds
        .adds
        .iter()
        .map(|(kind, members)| KindAdd {
            kind: kind.clone(),
            members: members.clone(),
            member_spans: add_member_spans(meta, kind, members)
                .into_iter()
                .map(|s| s.map(|s| meta_position(meta, s)))
                .collect(),
            origin: None,
            span: span_of(kind),
            labels: typed
                .rel_kinds
                .add_labels
                .get(kind)
                .cloned()
                .unwrap_or_default(),
        })
        .collect();
    diags.extend(apply_kind_adds(
        &mut kinds,
        &inline_adds,
        &|kind| kind_home(&imports.rel.origins, kind, sink),
        sink,
    ));

    let mut enums = imports.rel.enums.clone();
    let mut enum_labels = imports.rel.enum_labels.clone();
    for (name, members) in inline_enums(typed) {
        if let Some(base_members) = enums.get(&name) {
            let missing = missing_members(&members, base_members);
            if !missing.is_empty() {
                diags.push(diag(
                    E_EXTENDS_RELATION_SIG,
                    format!(
                        "enum `{name}` is missing base member(s) {missing:?}; an inline re-declaration must re-declare a superset of the imported base's members (dsl 0.3.0 §4.1)"
                    ),
                    span_of(&name),
                ));
            }
        }
        // The inline declaration replaces the imported one whole, labels
        // included — as `merge_domains` lets it.
        match typed.domains.get(&name).filter(|d| !d.labels.is_empty()) {
            Some(dom) => enum_labels.insert(name.clone(), dom.labels.clone()),
            None => enum_labels.remove(&name),
        };
        enums.insert(name, members);
    }

    let mut relations = imports.rel.relations.clone();
    for (name, decl) in &typed.rel_relations.relations {
        if let Some(base) = relations.get(name) {
            let diff = relation_sig_diff(decl, base);
            if !diff.is_empty() {
                diags.push(diag(
                    E_EXTENDS_RELATION_SIG,
                    format!(
                        "relation `{name}` re-declaration differs from its imported base in {}; a re-declared relation must match the full base decl (dsl 0.3.0 §4.1)",
                        diff.join(", ")
                    ),
                    span_of(name),
                ));
            }
        }
        relations.insert(name.clone(), decl.clone());
    }

    // Structural validation of the INLINE decls (imported-file decls are
    // validated where they are declared, inside `resolve_imports`, 0.3.0 T7).
    diags.extend(validate_rel_decls(
        &typed.rel_kinds,
        &typed.rel_relations,
        &span_of,
        &|kind, path| kind_key_span(meta, kind, path),
        &|rel, key| Some(crate::meta::meta_path_span(meta, &["relations", rel, key])),
        &|kind| {
            kind_list_spans(meta, kind, "members:")
                .into_iter()
                .map(|(member, _)| member)
                .collect()
        },
    ));
    diags.extend(check_member_dups(
        meta,
        &typed.rel_kinds,
        &inline_enums(typed),
    ));

    // dsl 0.24 T3-6: the imported declarations' homes, minus every name this
    // document (re)declares inline — a merged-check diagnostic about an
    // imported declaration is reported at the schema's line, once.
    let mut origins = imports.rel.origins.clone();
    for name in typed.rel_kinds.kinds.keys() {
        origins.kinds.remove(name);
    }
    for name in typed.rel_relations.relations.keys() {
        origins.relations.remove(name);
    }
    for name in typed.defs.keys() {
        origins.defs.remove(name);
    }
    for name in typed.domains.keys() {
        origins.domains.remove(name);
    }
    origins.state.remove_declared(&typed.state.decls);
    for r in &typed.rel_rules {
        origins.rules.remove(&r.raw);
    }
    for f in &typed.rel_facts {
        origins.facts.remove(&f.raw);
    }

    // Merged check (a): every relation arg domain name must resolve to a
    // declared entity kind, enum, plugin/core domain, or `bool` — else
    // E-RELATION-DOMAIN (D4 residual bucket). Runs over the FULL merged set
    // since a name may only resolve once cross-file imports are unioned in.
    for (name, decl) in &relations {
        for arg in &decl.args {
            if arg.as_str() == "bool"
                || kinds.contains_key(arg)
                || enums.contains_key(arg)
                || domains.contains_key(arg)
            {
                continue;
            }
            diags.push(at_origin(
                diag(
                    E_RELATION_DOMAIN,
                    format!(
                        "relation `{name}` argument domain `{arg}` is not a declared entity kind, enum, or domain (dsl 0.3.0 §4)"
                    ),
                    span_of(arg),
                ),
                origins.relations.get(name),
            ));
        }
    }

    // Merged check (a2), dsl 0.25.0 §1: every `excludes:` entry names a
    // declared relation other than itself, with the same argument kinds —
    // else E-RELATION-DECL (the partner may live in an imported schema).
    for (name, decl) in &relations {
        for other in &decl.excludes {
            let problem = match relations.get(other) {
                _ if other == name => "a relation cannot exclude itself".to_string(),
                None => {
                    let hint = lute_manifest::suggest::nearest(
                        other,
                        relations
                            .keys()
                            .map(String::as_str)
                            .filter(|n| *n != name.as_str()),
                        2,
                    )
                    .map_or_default(|s| format!(" — did you mean `{s}`?"));
                    format!("`{other}` is not a declared relation{hint}")
                }
                Some(od) if od.args != decl.args => format!(
                    "`{other}` takes [{}] but `{name}` takes [{}]; excluded relations must \
                     have the same argument kinds",
                    od.args.join(", "),
                    decl.args.join(", ")
                ),
                Some(_) => continue,
            };
            diags.push(at_origin(
                diag(
                    E_RELATION_DECL,
                    format!("relation `{name}` `excludes: [{other}]`: {problem} (dsl 0.25.0 §1)"),
                    span_of(name),
                ),
                origins.relations.get(name),
            ));
        }
    }

    // Merged check (b): a kind name and a relation name share one rule-body
    // predicate namespace (§4) — a name declared as both is E-KIND-NAME-CLASH.
    for name in kinds.keys() {
        if relations.contains_key(name) {
            diags.push(at_origin(
                diag(
                    E_KIND_NAME_CLASH,
                    format!(
                        "`{name}` is declared as both an entity kind and a relation; kinds and relations share one predicate namespace (dsl 0.3.0 §4)"
                    ),
                    span_of(name),
                ),
                origins.relations.get(name).filter(|_| origins.kinds.contains_key(name)),
            ));
        }
    }

    // dsl 0.28.0 (T3-45): an enum and an entity kind share one domain
    // namespace — the kind's members would silently replace the enum's
    // wherever the name types a value.
    for (name, members) in &enums {
        let Some(kind) = kinds.get(name) else {
            continue;
        };
        diags.push(at_origin(
            diag(
                E_DOMAIN_NAME_CLASH,
                domain_clash_message(name, members, &kind.shape),
                span_of(name),
            ),
            origins.kinds.get(name),
        ));
    }

    // Merged check (c): one-id-one-kind (§3.1) — an id in TWO closed kinds'
    // `members:` is E-ENTITY-KIND-CLASH, unless the two kinds share a root:
    // a dsl 0.24.0 §3 sub-kind (`subsetOf:`) re-lists members of its parent,
    // and two sub-kinds of one parent may overlap.
    let closed: Vec<(&String, &Vec<String>)> = kinds
        .iter()
        .filter_map(|(name, decl)| match &decl.shape {
            KindShape::Members(members) => Some((name, members)),
            _ => None,
        })
        .collect();
    // Where `kind` gets member `id`: the file writing it (`None`: this
    // document), the span there, and whether an `add:` brought it.
    let listing = |kind: &str, id: &str| -> (Option<DeclOrigin>, Span, bool) {
        let key = member_origin_key(kind, id);
        if typed.rel_kinds.kinds.contains_key(kind) {
            let span = kind_list_spans(meta, kind, "members:")
                .into_iter()
                .find(|(m, _)| m == id)
                .map_or_else(|| span_of(kind), |(_, s)| s);
            return (None, meta_position(meta, span), false);
        }
        if let Some(add) = inline_adds.iter().find(|a| a.kind == kind)
            && let Some(i) = add.members.iter().position(|m| m == id)
        {
            let span = add.member_spans.get(i).copied().flatten();
            return (None, span.unwrap_or(add.span), true);
        }
        if let Some(o) = origins.added.get(&key) {
            return (Some(o.clone()), o.span, true);
        }
        match origins
            .members
            .get(&key)
            .or_else(|| origins.kinds.get(kind))
        {
            Some(o) => (Some(o.clone()), o.span, false),
            None => (None, span_of(id), false),
        }
    };
    let place = |(origin, span, _): &(Option<DeclOrigin>, Span, bool)| match origin {
        Some(o) => format!("`{}:{}`", origin_display(&o.file, sink), o.span.line),
        None if span.line > 0 => format!("this document, line {}", span.line),
        None => "this document".to_string(),
    };
    for i in 0..closed.len() {
        for j in (i + 1)..closed.len() {
            let (name_a, members_a) = closed[i];
            let (name_b, members_b) = closed[j];
            if root_kind(&kinds, name_a) == root_kind(&kinds, name_b) {
                continue;
            }
            for id in members_a {
                if !members_b.contains(id) {
                    continue;
                }
                // Reported where the clash was made: an `add:` over a
                // declaration, this document over an import, else the later
                // file and line.
                let (a, b) = (listing(name_a, id), listing(name_b, id));
                let rank = |l: &(Option<DeclOrigin>, Span, bool)| {
                    (
                        l.2,
                        l.0.is_none(),
                        l.0.as_ref().map(|o| origin_display(&o.file, sink)),
                        l.1.line,
                    )
                };
                let ((first_kind, first), (second_kind, second)) = if rank(&a) > rank(&b) {
                    ((name_b, b), (name_a, a))
                } else {
                    ((name_a, a), (name_b, b))
                };
                // #160: two id spaces that only spell an id the same are two
                // sub-kinds of one shared root, which may overlap.
                let message = format!(
                    "id `{id}` is a member of both entity kinds `{first_kind}` ({}) and \
                     `{second_kind}` ({}); an id belongs to exactly one kind (dsl 0.3.0 §3.1) — \
                     if every `{first_kind}` is also a `{second_kind}` (or the other way round), \
                     declare one a sub-kind of the other with `subsetOf:` (dsl 0.24.0 §3); if \
                     the `{first_kind}` and the `{second_kind}` called `{id}` are two different \
                     things, rename one of them; if they are two id spaces whose ids only spell \
                     `{id}` the same, declare a shared root kind listing both spaces' members and \
                     make each a sub-kind of it (`{first_kind}: {{ subsetOf: <root>, members: \
                     […] }}`) — every reference still checks against its own kind",
                    place(&first),
                    place(&second),
                );
                let (origin, span, _) = second;
                diags.push(match origin {
                    Some(o) => at_origin(diag(E_ENTITY_KIND_CLASH, message, span_of(id)), Some(&o)),
                    None => diag(E_ENTITY_KIND_CLASH, message, span),
                });
            }
        }
    }
    // dsl 0.26.0 §2.3: a sub-kind's members are members of its parent — after
    // the one-kind check above, which reads the lists as authored. Sub-kinds
    // in declaration order: the imported ones as the imports declare them,
    // then this document's own.
    let mut order = imports.rel.kind_order.clone();
    order.extend(
        typed
            .rel_kinds
            .order
            .iter()
            .filter(|n| !imports.rel.kind_order.contains(n))
            .cloned(),
    );
    lute_manifest::relations::imply_sub_kind_members(&mut kinds, &order);
    diags.extend(check_sub_kinds(&kinds, &span_of, &origins));

    // Facts/rules always UNION (spec §4.1) — imports first, then inline.
    let mut facts = imports.rel.facts.clone();
    facts.extend(typed.rel_facts.iter().cloned());
    let mut rules = imports.rel.rules.clone();
    rules.extend(typed.rel_rules.iter().cloned());
    // dsl 0.25.0 §1 (LH N17): a rule whose head relation excludes a relation
    // its positive body requires on the head's own arguments derives, every
    // time it fires, a fact whose excluded partner holds — the rule and the
    // declaration contradict each other by construction (E-RULE-EXCLUSIVE).
    for r in &rules {
        let head = &r.rule.head;
        for lit in &r.rule.body {
            let lute_syntax::datalog::BodyLiteral::Pos(b) = lit else {
                continue;
            };
            if b.terms != head.terms
                || !lute_manifest::relations::relations_exclude(
                    &relations,
                    &head.relation,
                    &b.relation,
                )
            {
                continue;
            }
            let h = &head.relation;
            let p = &b.relation;
            diags.push(at_origin(
                diag(
                    E_RULE_EXCLUSIVE,
                    format!(
                        "rule `{}` derives `{h}` only where `{p}` holds on the same arguments, but \
                         `{h}` and `{p}` are declared exclusive — every derivation breaks the \
                         exclusion (dsl 0.25.0 §1); fix the rule or the `excludes:` declaration",
                        r.raw.trim()
                    ),
                    r.span,
                ),
                origins.rules.get(&r.raw),
            ));
        }
    }
    let mut indexed_state = imports.rel.indexed_state.clone();
    indexed_state.extend(
        typed
            .state_index
            .iter()
            .map(|(p, k)| (p.clone(), k.clone())),
    );

    let vocab = RelVocab {
        kinds,
        enums,
        enum_labels,
        relations,
        facts,
        rules,
        guard_tainted: BTreeSet::new(),
        indexed_state,
        origins,
        unparsed_heads: imports
            .rel
            .unparsed_heads
            .iter()
            .chain(&typed.rel_rule_failed_heads)
            .cloned()
            .collect(),
        effect_directives: BTreeMap::new(),
        effect_origins: BTreeMap::new(),
    };

    diags.extend(check_seeds(&vocab, domains, sink));

    (vocab, diags)
}

/// Merged check (d): every seed `facts:` entry is GROUND — checked as for
/// `::assert` (spec §4), incl. D12: a `_` in a seed is
/// E-RETRACT-WILDCARD-ASSERT with a seed-specific message override. A seed
/// that shares an earlier one's `key:` and differs from it is
/// E-FACT-KEY-CONFLICT ([`SeedKeys`]).
fn check_seeds(
    vocab: &RelVocab,
    domains: &BTreeMap<String, Domain>,
    sink: &DependencySink,
) -> Vec<Diagnostic> {
    let mut diags = Vec::new();
    let mut keyed = SeedKeys::default();
    for f in &vocab.facts {
        let mut fdiags = check_atom(
            vocab,
            domains,
            &f.fact.relation,
            &f.fact.args,
            /* wildcard_ok = */ false,
            f.span,
        );
        for d in &mut fdiags {
            if d.code == E_RETRACT_WILDCARD_ASSERT {
                d.message = format!(
                    "seed fact `{}` contains `_`; seed facts are ground (checked as for ::assert, dsl 0.3.0 §4, D12)",
                    f.raw
                );
            }
        }
        let origin = vocab.origins.facts.get(&f.raw);
        let sound = fdiags.is_empty();
        diags.extend(fdiags.into_iter().map(|d| at_origin(d, origin)));
        if !sound {
            continue;
        }
        let tier = vocab
            .relations
            .get(&f.fact.relation)
            .and_then(|decl| vocab.tier_of(decl));
        if tier == Some("quest") {
            let message = format!(
                "seed fact `{}`: `{}` is `quest`-tier, and a seed has no quest to hold it, so \
                 nothing could reset or restore it (dsl 0.55.0 §4)",
                f.raw, f.fact.relation
            );
            diags.push(at_origin(
                crate::fact_write::diag(crate::fact_write::E_FACT_TIER_WRITE, message, f.span),
                origin,
            ));
            continue;
        }
        let Some((key, fact)) = keyed_seed(vocab, &f.fact) else {
            continue;
        };
        let Some((first, seed)) = keyed.add(&fact.relation, &key, &fact.args, f) else {
            continue;
        };
        let first_in = vocab
            .origins
            .facts
            .get(&seed.raw)
            .map(|o| origin_display(&o.file, sink));
        let message = key_conflict_message(
            &fact.relation,
            &key,
            &fact.args,
            None,
            first,
            first_in.as_deref(),
        );
        diags.push(at_origin(
            diag(E_FACT_KEY_CONFLICT, message, f.span),
            origin,
        ));
    }
    diags
}

/// The top of `kind`'s `subsetOf:` chain (itself when it has no parent).
/// Cycle-safe: stops after one step per declared kind.
fn root_kind<'a>(kinds: &'a BTreeMap<String, EntityKindDecl>, kind: &'a str) -> &'a str {
    let mut cur = kind;
    for _ in 0..kinds.len() {
        match kinds.get(cur).and_then(|d| d.subset_of.as_deref()) {
            Some(parent) if kinds.contains_key(parent) => cur = parent,
            _ => break,
        }
    }
    cur
}
