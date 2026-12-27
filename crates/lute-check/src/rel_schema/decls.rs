//! Structural checks of `entities:`, `relations:` and `enums:` declarations.

use std::collections::{BTreeMap, BTreeSet};

use lute_core_span::{Diagnostic, Severity, Span};
use lute_manifest::relations::{KindShape, ParsedKinds, ParsedRelations};
use lute_syntax::ast::Meta;

use super::codes::diag;
use super::spans::{frontmatter_base, member_list_offsets};
use crate::meta::meta_key_span;
#[cfg(doc)]
use crate::rel_schema::build_rel_vocab;
use crate::rel_schema::{
    E_DERIVE_TIER, E_ENTITY_KIND_SHAPE, E_KIND_NAME_CLASH, E_RELATION_DECL, E_RELATION_DOMAIN,
    E_RELATION_DUP, E_RELATION_EMPTY, E_RELATION_RESERVED_WRITE, RelVocab,
    W_RELATION_TIER_IMPLICIT, at_origin,
};

/// Per-declaration-set structural validation (§3.1/§4). Called for the
/// INLINE decls in [`build_rel_vocab`] and, per imported file, from
/// `schema_import::resolve_imports` — so a malformed decl is diagnosed
/// wherever it is declared, not only when that file happens to be checked
/// directly. `span_of` locates a declared name; `key_at(kind, path)` the key
/// at `path` inside entity kind `kind` (`["labels", member]`, or a key of the
/// kind itself), when it can be found — a problem with one key is reported
/// there, not at the kind. `rel_key_at(relation, key)` likewise locates a key
/// inside a relation (its `tier:`).
pub fn validate_rel_decls(
    kinds: &ParsedKinds,
    rels: &ParsedRelations,
    span_of: &dyn Fn(&str) -> Span,
    key_at: &dyn Fn(&str, &[&str]) -> Option<Span>,
    rel_key_at: &dyn Fn(&str, &str) -> Option<Span>,
    list_members: &dyn Fn(&str) -> Vec<String>,
) -> Vec<Diagnostic> {
    let mut out = Vec::new();
    for (name, decl) in &kinds.kinds {
        if matches!(decl.shape, KindShape::Invalid) {
            let members = list_members(name);
            let correction = if members.is_empty() {
                String::new()
            } else {
                format!(" — write `{name}: {{ members: [{}] }}`", members.join(", "))
            };
            out.push(diag(
                E_ENTITY_KIND_SHAPE,
                format!(
                    "entity kind `{name}` must declare exactly one of `members:` or `open:` \
                     (`subsetOf:` and `labels:` may sit beside it), or be an `add:` list that \
                     extends a kind another schema declares, with at most `labels:` beside the \
                     `add:` (dsl 0.3.0 §3.1, 0.26.0 §2.3, 0.27.0 §7, 0.46.0 §2.2){correction}"
                ),
                span_of(name),
            ));
        }
    }
    for (name, key) in &kinds.unknown_keys {
        let hint = lute_manifest::suggest::did_you_mean(
            key,
            lute_manifest::relations::ENTITY_KIND_KEYS.iter().copied(),
        );
        out.push(diag(
            E_ENTITY_KIND_SHAPE,
            format!(
                "entity kind `{name}` has an unknown key `{key}:` (an entity kind takes \
                 `members:`, `open:`, `add:`, `subsetOf:` and `labels:`){hint} (dsl 0.27.0 §2)"
            ),
            key_at(name, &[key]).unwrap_or_else(|| span_of(name)),
        ));
    }
    out.extend(check_kind_labels(kinds, span_of, key_at));
    for name in &kinds.dups {
        out.push(diag(
            E_KIND_NAME_CLASH,
            format!(
                "entity kind `{name}` is declared more than once in this `entities:` block (dsl 0.3.0 §4)"
            ),
            span_of(name),
        ));
    }
    for name in &rels.dups {
        out.push(diag(
            E_RELATION_DUP,
            format!(
                "relation `{name}` is declared more than once in this `relations:` block (dsl 0.3.0 §4)"
            ),
            span_of(name),
        ));
    }
    for (name, decl) in &rels.relations {
        // dsl 0.28.0 §1: the one reserved-names table.
        if let Some(r) =
            lute_manifest::reserved::refusal(lute_manifest::reserved::Slot::Relation, name)
        {
            out.push(diag(
                crate::reserved_names::E_RESERVED_NAME,
                r.message("a relation"),
                span_of(name),
            ));
        }
        if decl.args.is_empty() {
            out.push(diag(
                E_RELATION_EMPTY,
                format!("relation `{name}` declares no `args:` (dsl 0.3.0 §4)"),
                span_of(name),
            ));
        }
        for field in &decl.malformed_fields {
            let keys = lute_manifest::relations::RELATION_KEYS;
            let message = if keys.contains(&field.as_str()) {
                format!("relation `{name}` field `{field}` has a value of the wrong shape")
            } else {
                let listed: Vec<String> = keys.iter().map(|k| format!("`{k}`")).collect();
                format!(
                    "relation `{name}` has no key `{field}`{}; a relation takes {}",
                    lute_manifest::suggest::did_you_mean(field, keys.iter().copied()),
                    listed.join(", ")
                )
            };
            out.push(diag(E_RELATION_DOMAIN, message, span_of(name)));
        }
        if let Some(tier) = &decl.tier {
            // dsl 0.28.0 §5 (T2-7): `season:<name>` too, as a quest's `tier=`
            // and a beat's `once:` spell it; the season's existence is
            // checked with the seasons (`crate::season::check_relation_tiers`).
            const TIERS: [&str; 5] = ["scene", "run", "user", "app", "quest"];
            let season =
                lute_manifest::season::season_ref(tier).is_some_and(lute_manifest::ident::is_name);
            if !TIERS.contains(&tier.as_str()) && !season {
                // A state-path spelling (`season.lanterns`, `run.x`) names
                // the tier it starts with.
                let hint = match tier.split_once('.') {
                    Some(("season", s)) if lute_manifest::ident::is_name(s) => {
                        format!(" — did you mean `season:{s}`?")
                    }
                    Some((ns, _)) if TIERS.contains(&ns) => format!(" — did you mean `{ns}`?"),
                    _ => lute_manifest::suggest::did_you_mean(tier, TIERS),
                };
                out.push(diag(
                    E_RELATION_DOMAIN,
                    format!(
                        "relation `{name}` has unknown `tier: {tier}`{hint} (expected one of \
                         scene, run, user, app, quest, or season:<name>)",
                    ),
                    rel_key_at(name, "tier").unwrap_or_else(|| span_of(name)),
                ));
            }
            if decl.derive {
                out.push(diag(
                    E_DERIVE_TIER,
                    format!(
                        "relation `{name}` is `derive: true` but also declares `tier:`; a derived relation has no write tier (dsl 0.3.0 §4/§7.1)"
                    ),
                    span_of(name),
                ));
            }
        }
        // A misspelt `teir:` is already an error that names `tier`: the
        // warning would tell the author the relation has none.
        let tier_misspelt = decl.malformed_fields.iter().any(|f| {
            f == "tier"
                || lute_manifest::suggest::nearest(
                    f,
                    lute_manifest::relations::RELATION_KEYS.iter().copied(),
                    2,
                ) == Some("tier")
        });
        if decl.tier.is_none() && !decl.derive && !tier_misspelt {
            let owner = if decl.reserved {
                "at every new run the engine's facts in it are forgotten"
            } else {
                "at every new run its facts start over from its `facts:` seed (if any), \
                 forgetting what the run asserted or retracted"
            };
            out.push(Diagnostic {
                severity: Severity::Warning,
                ..diag(
                    W_RELATION_TIER_IMPLICIT,
                    format!(
                        "relation `{name}` has no `tier:`, so it is run-tier: {owner}; write \
                         `tier: run` to keep that, or `tier: user` (or `season:<name>`) for facts \
                         that outlive the run"
                    ),
                    span_of(name),
                )
            });
        }
        if decl.derive && decl.reserved {
            out.push(diag(
                E_RELATION_RESERVED_WRITE,
                format!(
                    "relation `{name}` is both `derive: true` and `reserved: true`; a relation may not have two conflicting write owners (dsl 0.3.0 §4/§5)"
                ),
                span_of(name),
            ));
        }
        if !decl.changed_on.is_empty() && !decl.reserved {
            out.push(diag(
                E_RELATION_DECL,
                format!(
                    "relation `{name}` declares `changedOn:` but is not `reserved: true`; only the \
                     engine changes a relation on an occasion — script writes are ordered by the \
                     scenario already (dsl 0.25.0 §6)"
                ),
                span_of(name),
            ));
        }
        if !decl.key.is_empty() {
            let n = i64::try_from(decl.args.len()).expect("a length is at most isize::MAX");
            let mut seen = BTreeSet::new();
            let mut bad = false;
            for &k in &decl.key {
                if k < 0 || k >= n {
                    bad = true;
                }
                if !seen.insert(k) {
                    bad = true;
                }
            }
            if bad {
                out.push(diag(
                    E_RELATION_DOMAIN,
                    format!(
                        "relation `{name}` declares an out-of-range or duplicate `key:` index (dsl 0.3.0 §4)"
                    ),
                    span_of(name),
                ));
            }
        }
    }
    out
}

/// dsl 0.27.0 §7: `labels:` of an `entities:` block — each shape mistake the
/// parse kept ([`ParsedKinds::label_problems`]), a label on an `open:` kind
/// (the engine mints its members, so none can be named here), and a label
/// for an id the kind does not have (its own members and those of its
/// sub-kinds in the same block; beside `add:`, the members that list adds) —
/// each `E-ENTITY-KIND-SHAPE`, the last with a did-you-mean.
fn check_kind_labels(
    kinds: &ParsedKinds,
    span_of: &dyn Fn(&str) -> Span,
    key_at: &dyn Fn(&str, &[&str]) -> Option<Span>,
) -> Vec<Diagnostic> {
    let mut out = Vec::new();
    for (name, problem) in &kinds.label_problems {
        out.push(diag(
            E_ENTITY_KIND_SHAPE,
            format!("entity kind `{name}`: {problem}"),
            key_at(name, &["labels"]).unwrap_or_else(|| span_of(name)),
        ));
    }
    let mut closed = kinds.kinds.clone();
    lute_manifest::relations::imply_sub_kind_members(&mut closed, &kinds.order);
    // Each label key that is not a member, at the key itself. Beside an
    // `add:` the members are only those that `add:` brings: the kind's own
    // members are labelled where the kind is declared.
    let not_members = |name: &str, labels: Vec<&String>, members: &[String], beside_add: bool| {
        labels
            .into_iter()
            .filter(|member| !members.contains(member))
            .map(|member| {
                let hint = lute_manifest::suggest::did_you_mean(
                    member,
                    members.iter().map(String::as_str),
                );
                let message = if beside_add {
                    let added = members
                        .iter()
                        .map(|m| format!("`{m}`"))
                        .collect::<Vec<_>>()
                        .join(", ");
                    format!(
                        "entity kind `{name}` labels `{member}` beside its `add:`, but labels \
                         there cover only the members that `add:` brings ({added}){hint}; \
                         label any other `{name}` member in the schema that declares `{name}`"
                    )
                } else {
                    format!(
                        "entity kind `{name}` labels `{member}`, which is not one of its \
                         members{hint}"
                    )
                };
                diag(
                    E_ENTITY_KIND_SHAPE,
                    message,
                    key_at(name, &["labels", member]).unwrap_or_else(|| span_of(name)),
                )
            })
            .collect::<Vec<_>>()
    };
    for (name, decl) in &kinds.kinds {
        match closed.get(name).map(|d| &d.shape) {
            Some(KindShape::Members(members)) => out.extend(not_members(
                name,
                decl.labels.keys().collect(),
                members,
                false,
            )),
            Some(KindShape::Open) if !decl.labels.is_empty() => out.push(diag(
                E_ENTITY_KIND_SHAPE,
                format!(
                    "entity kind `{name}` is `open:` — the engine registers its members, so \
                     `labels:` cannot name them; label a kind that lists its `members:`"
                ),
                key_at(name, &["labels"]).unwrap_or_else(|| span_of(name)),
            )),
            _ => {}
        }
    }
    for (name, labels) in &kinds.add_labels {
        out.extend(not_members(
            name,
            labels.keys().collect(),
            kinds.adds.get(name).map_or(&[], Vec::as_slice),
            true,
        ));
    }
    out
}

/// dsl 0.25.0 §6: `E-RELATION-DECL` for every `changedOn:` entry of the
/// merged `vocab` that names no declared occasion (with a did-you-mean),
/// reported where the relation is declared — an imported one at its schema
/// line ([`at_origin`]). Silent when no occasion is declared (a project-less
/// check has no occasion vocabulary, D-F), like every occasion-name check.
pub fn check_changed_on(
    vocab: &RelVocab,
    occasions: &BTreeMap<String, lute_manifest::schema::OccasionDecl>,
    meta: &Meta,
) -> Vec<Diagnostic> {
    if occasions.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::new();
    for (name, decl) in &vocab.relations {
        for occasion in decl
            .changed_on
            .iter()
            .filter(|o| !occasions.contains_key(*o))
        {
            let hint =
                lute_manifest::suggest::nearest(occasion, occasions.keys().map(String::as_str), 2)
                    .map_or_else(String::new, |near| format!(" — did you mean `{near}`?"));
            out.push(at_origin(
                diag(
                    E_RELATION_DECL,
                    format!(
                        "relation `{name}` `changedOn: {occasion}` is not a declared occasion{hint} \
                         (dsl 0.25.0 §6)"
                    ),
                    meta_key_span(meta, name),
                ),
                vocab.origins.relations.get(name),
            ));
        }
    }
    out
}

/// dsl 0.26.0 §2.2: a member listed more than once in one entity kind's
/// `members:` or one `enums:` list is `E-ENTITY-KIND-SHAPE`, reported at the
/// second position with both lines named. `enums` maps each enum declared
/// in `meta` to its members as written. Spans are `meta`-document offsets
/// (line/column zeroed, like [`meta_key_span`]'s).
pub fn check_member_dups(
    meta: &Meta,
    kinds: &ParsedKinds,
    enums: &BTreeMap<String, Vec<String>>,
) -> Vec<Diagnostic> {
    let kind_lists = kinds
        .kinds
        .iter()
        .filter_map(|(name, decl)| match &decl.shape {
            KindShape::Members(ms) => Some(("entity kind", name, ms)),
            _ => None,
        });
    let enum_lists = enums.iter().map(|(name, ms)| ("enum", name, ms));
    let mut out = Vec::new();
    for (noun, name, members) in kind_lists.chain(enum_lists) {
        let dups = lute_manifest::relations::duplicate_members(members);
        if dups.is_empty() {
            continue;
        }
        let key = meta_key_span(meta, name);
        let (base, first_line) = frontmatter_base(meta);
        let written = member_list_offsets(&meta.raw_yaml, key.byte_start.saturating_sub(base));
        for member in dups {
            let mut at = written
                .iter()
                .filter(|(_, m)| *m == member)
                .map(|(o, _)| *o);
            let (first, second) = (at.next(), at.next());
            let line_of = |o: usize| first_line + meta.raw_yaml[..o].matches('\n').count();
            let lines = match (first, second) {
                (Some(a), Some(b)) => format!(" (lines {} and {})", line_of(a), line_of(b)),
                _ => String::new(),
            };
            let span = second.map_or(key, |o| Span {
                byte_start: base + o,
                byte_end: base + o + member.len(),
                line: 0,
                column: 0,
                utf16_range: (0, 0),
            });
            out.push(diag(
                E_ENTITY_KIND_SHAPE,
                format!(
                    "{noun} `{name}` lists member `{member}` more than once{lines}; each member \
                     is listed once — two authors adding the same id would silently merge \
                     (dsl 0.26.0 §2.2)"
                ),
                span,
            ));
        }
    }
    out
}
