//! Reading one imported file into the declarations the resolver merges.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use lute_core_span::{Diagnostic, RelatedDiagnostic, Span};
use lute_manifest::deps::DependencySink;
use lute_manifest::relations::{ParsedKinds, ParsedRelations};
use lute_manifest::snapshot::{CapabilitySnapshot, Domain};
use lute_syntax::ast::Meta;

use super::uses_diag;
#[cfg(doc)]
use crate::meta::StateSchema;
use crate::meta::{FactDecl, MetaKind, RuleDecl, parse_meta_kind};

/// The parsed subset of one imported doc kept after traversal: its declared
/// state paths, defs, project-authored domains, entity-kind/relation decls,
/// seed facts/rules, and `<quest id>`s (the doc's own edges are consumed
/// during traversal).
#[derive(Clone)]
pub(crate) struct ParsedDoc {
    /// Raw frontmatter for exact malformed entity-kind diagnostics.
    pub(crate) raw_yaml: String,
    pub(crate) state: crate::meta::StateDecls,
    /// dsl 0.28.0 (T3-1): the state paths whose own row this doc reported
    /// ([`StateSchema::faulty`]).
    pub(crate) faulty: BTreeSet<String>,
    /// T3-1: this doc wrote a `clock:` that was rejected.
    pub(crate) clock_rejected: bool,
    /// 0.41.0 §3.2: this doc's invalid state rows, sited in this file.
    pub(crate) invalid: BTreeMap<String, lute_manifest::snapshot::InvalidDecl>,
    pub(crate) defs: BTreeMap<String, yaml_serde::Value>,
    /// Project `enums:`/`entities:` domains, ALREADY fused the same way
    /// `TypedMeta::domains` fuses them (entities win a same-doc name
    /// clash). Phase 2 (`resolve_imports`) recovers this doc's PURE
    /// `enums:` names by subtracting `rel_kinds.kinds`'s keys — an
    /// entity-kind name is never a project enum in the same doc, since
    /// entities always win.
    pub(crate) domains: BTreeMap<String, Domain>,
    /// Every non-empty `<quest id>` this doc declares (dsl 0.2.0 §6.3
    /// project-wide uniqueness); an id-less `<quest>` is that doc's OWN
    /// malformed-id problem (`E-QUEST-ID-MISSING`, reported when THAT doc is
    /// directly checked), not something this traversal can meaningfully
    /// collide on.
    pub(crate) quest_ids: BTreeSet<String>,
    /// Every non-empty `<entry id>` this doc declares (dsl 0.19.0 §3), the
    /// lore mirror of `quest_ids`.
    pub(crate) entry_ids: BTreeSet<String>,
    /// Project-authored `entities:`/`relations:` decls (0.3.0 spec §3.1/§4).
    pub(crate) rel_kinds: ParsedKinds,
    pub(crate) rel_relations: ParsedRelations,
    /// Seed `facts:`/`rules:` (0.3.0 spec §4/§7.1), in this doc's own order.
    pub(crate) facts: Vec<FactDecl>,
    pub(crate) rules: Vec<RuleDecl>,
    /// dsl 0.24.0 §3: this doc's `per:` state families.
    pub(crate) state_index: BTreeMap<String, String>,
    /// dsl 0.28.0: this doc's `per:` families over a kind it does not
    /// declare, each with its key's place in this file — expanded once every
    /// reachable schema's kinds are merged.
    pub(crate) per_pending: Vec<(crate::meta::PendingPer, crate::rel_schema::DeclOrigin)>,
    /// dsl 0.23.0 §7: this schema's `cast:` members.
    pub(crate) cast: Vec<lute_manifest::schema::CastMember>,
    /// dsl 0.24.0 §1: this schema's `clock:`.
    /// The `clock:` and its key's positioned span in this file.
    pub(crate) clock: Option<(lute_manifest::clock::ClockDecl, Span)>,
    /// dsl 0.27.0 §4: this schema's `terminal:` condition, its value's
    /// positioned span in this file, and whether it `persists`.
    pub(crate) terminal: Option<(String, Span, crate::gates::Persists)>,
    /// dsl 0.27.0 §5: this schema's `seasons:` (when it declares any), its
    /// key's positioned span in this file, and each season's `live:` key's.
    pub(crate) seasons: Option<(crate::season::Seasons, Span, BTreeMap<String, Span>)>,
    /// dsl 0.24 T3-6: this doc's declarations' spans, positioned in its text.
    pub(crate) origins: crate::rel_schema::DeclOrigins,
    /// dsl 0.24 T3-6: heads of this doc's `rules:` entries that failed to parse.
    pub(crate) failed_heads: BTreeSet<String>,
    /// dsl 0.26.0 §2.3: this doc's `entities:` `add:` lists, located here.
    pub(crate) kind_adds: Vec<crate::rel_schema::KindAdd>,
}

/// Re-derive `line`/`column`/`utf16_range` from each diagnostic's byte offsets
/// against the IMPORTED file's own text.
///
/// The house convention is zero-then-normalize: producers such as
/// [`crate::meta::meta_key_span`] emit byte offsets and leave the position
/// fields at zero for `check`'s `normalize_spans` to fill in. That pass runs
/// over the IMPORTING document, and never walks `related` — so an import's
/// folded diagnostics would print at `0:0`, which is exactly as useless to the
/// author as the count they replace (#21, T3.9).
fn position_in(text: &str, diags: &mut [Diagnostic]) {
    let idx = lute_core_span::TextIndex::new(text);
    let len = text.len();
    for d in diags {
        let start = d.span.byte_start.min(len);
        let end = d.span.byte_end.min(len).max(start);
        d.span = Span::from_bytes(&idx, start, end);
    }
}

/// Read + parse one canonical import, reporting `E-USES-NOT-FOUND` on an I/O
/// failure and `E-USES-PARSE` on any parse/frontmatter error. Returns the doc's
/// declared state/defs plus its own `uses`/`extends` refs (for further traversal).
///
/// A `.yaml`/`.yml` target (data-catalog foundation B2) is a PURE declaration
/// map: no `---` envelope, no body — the whole file IS the frontmatter. It is
/// wrapped in a synthetic [`Meta`] spanning the whole file and fed through the
/// SAME [`parse_meta_kind`] lift a `.lute`/`.schema.lute`/`.component.lute`
/// target's REAL frontmatter uses, so state/defs/enums/entities merge
/// identically; the Lute body parser (`lute_syntax::parse`) is skipped
/// entirely — a bare YAML file has no shots/`<quest>`s to walk.
pub(crate) fn read_and_parse(
    canon: &Path,
    diags: &mut Vec<Diagnostic>,
    at: Span,
    sink: &DependencySink,
) -> (ParsedDoc, Vec<String>, Vec<String>) {
    let empty = ParsedDoc {
        raw_yaml: String::new(),
        state: crate::meta::StateDecls::default(),
        faulty: BTreeSet::new(),
        clock_rejected: false,
        invalid: BTreeMap::new(),
        defs: BTreeMap::new(),
        domains: BTreeMap::new(),
        quest_ids: BTreeSet::new(),
        entry_ids: BTreeSet::new(),
        cast: Vec::new(),
        clock: None,
        terminal: None,
        seasons: None,
        rel_kinds: ParsedKinds::default(),
        rel_relations: ParsedRelations::default(),
        facts: Vec::new(),
        rules: Vec::new(),
        state_index: BTreeMap::new(),
        per_pending: Vec::new(),
        origins: Default::default(),
        failed_heads: BTreeSet::new(),
        kind_adds: Vec::new(),
    };
    let text = match sink.read_to_string(canon) {
        Ok(t) => t,
        Err(e) => {
            let e = lute_manifest::io_reason(&e);
            diags.push(uses_diag(
                "E-USES-NOT-FOUND",
                format!("cannot read schema import `{}`: {e}", canon.display()),
                at,
            ));
            return (empty, Vec::new(), Vec::new());
        }
    };
    let is_yaml_decl = matches!(
        canon.extension().and_then(|e| e.to_str()),
        Some("yaml" | "yml")
    );
    let (tm, issue_diags, quest_ids, entry_ids, meta) = if is_yaml_decl {
        let byte_end = text.len();
        let meta = Meta {
            raw_yaml: text.clone(),
            span: Span {
                byte_start: 0,
                byte_end,
                line: 1,
                column: 1,
                utf16_range: (0, 0),
            },
        };
        let (tm, mut mdiags) =
            parse_meta_kind(&meta, &CapabilitySnapshot::default(), MetaKind::Schema);
        position_in(&meta.raw_yaml, &mut mdiags);
        (tm, mdiags, BTreeSet::new(), BTreeSet::new(), meta)
    } else {
        let (doc, pdiags) = lute_syntax::parse(&text);
        let (tm, mdiags) =
            parse_meta_kind(&doc.meta, &CapabilitySnapshot::default(), MetaKind::Schema);
        // `doc.quests` comes from the syntax-level parse above (kind-agnostic,
        // Plan A) — independent of `MetaKind::Schema`'s frontmatter-only
        // extraction, so a `<quest>` reachable through `uses`/`extends` is seen
        // here even though this traversal never resolves the imported doc's
        // OWN `kind:`. A `.yaml` target has no body, hence no quests (above).
        let quest_ids: BTreeSet<String> = doc
            .quests
            .iter()
            .map(|q| q.id.clone())
            .filter(|id| !id.is_empty())
            .collect();
        let entry_ids: BTreeSet<String> = doc
            .entries
            .iter()
            .map(|e| e.id.clone())
            .filter(|id| !id.is_empty())
            .collect();
        let mut all = pdiags;
        all.extend(mdiags);
        position_in(&text, &mut all);
        (tm, all, quest_ids, entry_ids, doc.meta)
    };
    if !issue_diags.is_empty() {
        // dsl 0.5.0 §2.2, mirroring `component_import.rs:260-282`: carry the
        // import's OWN diagnostics (spans relative to the imported file) onto
        // the importer's `E-USES-PARSE`, so `--json` — and the human
        // renderer, which already walks `related` — surface what actually
        // failed. `(N issue(s))` on its own is a NUMBER, not the issue, and
        // it was the author's entire information (#21, T3.9). The count is
        // computed from the same vector, so the two cannot disagree.
        let file = canon.display().to_string();
        let mut d = uses_diag(
            "E-USES-PARSE",
            // The file's name, not its absolute path: the issues below
            // name it where the author's paths are relative.
            format!(
                "schema import `{}` has errors ({} issue(s))",
                canon.file_name().map_or_else(
                    || canon.display().to_string(),
                    |n| n.to_string_lossy().into_owned()
                ),
                issue_diags.len()
            ),
            at,
        );
        d.related = issue_diags
            .into_iter()
            .map(|diagnostic| RelatedDiagnostic {
                file: file.clone(),
                diagnostic,
            })
            .collect();
        diags.push(d);
    }
    // dsl 0.24 T3-6: where each declaration sits in THIS file, positioned, so
    // an importer's diagnostic about it can name the schema line.
    let idx = lute_core_span::TextIndex::new(&text);
    let here = |s: Span| crate::rel_schema::DeclOrigin::located(canon, &idx, s);
    let key = |name: &str| here(crate::meta::meta_key_span(&meta, name));
    let origins = crate::rel_schema::DeclOrigins {
        relations: tm
            .rel_relations
            .relations
            .keys()
            .map(|n| (n.clone(), key(n)))
            .collect(),
        kinds: tm
            .rel_kinds
            .kinds
            .keys()
            .map(|n| (n.clone(), key(n)))
            .collect(),
        defs: tm.defs.keys().map(|n| (n.clone(), key(n))).collect(),
        rules: tm
            .rel_rules
            .iter()
            .map(|r| (r.raw.clone(), here(r.span)))
            .collect(),
        facts: tm
            .rel_facts
            .iter()
            .map(|f| (f.raw.clone(), here(f.span)))
            .collect(),
        domains: tm.domains.keys().map(|n| (n.clone(), key(n))).collect(),
        state: crate::state_origins::StateOrigins::declared_in(canon, &idx, &meta, &tm.state.decls),
        // Prerelease N4: each listed member's own line, the first place a
        // duplicate `add:` of it names. A list is read in file order, so
        // one cursor positions all of its members in one walk of its lines.
        members: {
            let mut cursor = idx.cursor();
            let mut members = BTreeMap::new();
            for k in tm.rel_kinds.kinds.keys() {
                let located: Vec<_> = crate::rel_schema::kind_list_spans(&meta, k, "members:")
                    .into_iter()
                    .map(|(m, span)| {
                        let origin = crate::rel_schema::DeclOrigin::located_by(
                            canon,
                            &mut cursor,
                            text.len(),
                            span,
                        );
                        (crate::rel_schema::member_origin_key(k, &m), origin)
                    })
                    .collect();
                // The first listing of a member wins.
                members.extend(located.into_iter().rev());
            }
            members
        },
        cast: tm
            .cast
            .iter()
            .filter_map(|c| {
                let span = crate::rel_schema::cast_entry_span(&meta, &c.id)?;
                Some((c.id.clone(), here(span)))
            })
            .collect(),
        kind_keys: {
            let mut paths: Vec<(&str, Vec<&str>)> = Vec::new();
            for (kind, labels) in tm
                .rel_kinds
                .kinds
                .iter()
                .map(|(k, d)| (k, d.labels.keys().collect::<Vec<_>>()))
                .chain(
                    tm.rel_kinds
                        .add_labels
                        .iter()
                        .map(|(k, l)| (k, l.keys().collect::<Vec<_>>())),
                )
            {
                paths.push((kind.as_str(), vec!["labels"]));
                paths.extend(
                    labels
                        .into_iter()
                        .map(|m| (kind.as_str(), vec!["labels", m.as_str()])),
                );
            }
            for (kind, key) in &tm.rel_kinds.unknown_keys {
                paths.push((kind.as_str(), vec![key.as_str()]));
            }
            paths
                .into_iter()
                .filter_map(|(kind, path)| {
                    let span = crate::rel_schema::kind_key_span(&meta, kind, &path)?;
                    Some((crate::rel_schema::kind_key_origin(kind, &path), here(span)))
                })
                .collect()
        },
        relation_keys: tm
            .rel_relations
            .relations
            .iter()
            .filter(|(_, d)| d.tier.is_some())
            .map(|(n, _)| {
                let span = crate::meta::meta_path_span(&meta, &["relations", n.as_str(), "tier"]);
                (crate::rel_schema::kind_key_origin(n, &["tier"]), here(span))
            })
            .collect(),
        enum_labels: tm
            .domains
            .iter()
            .filter(|(n, _)| !tm.rel_kinds.kinds.contains_key(*n))
            .flat_map(|(n, d)| d.labels.keys().map(move |m| (n, m)))
            .map(|(n, m)| {
                let span = crate::meta::meta_path_span(
                    &meta,
                    &["enums", n.as_str(), "labels", m.as_str()],
                );
                (crate::rel_schema::member_origin_key(n, m), here(span))
            })
            .collect(),
        // Filled once every file's `add:`s are known (`resolve_imports`).
        added: BTreeMap::new(),
    };
    // dsl 0.26.0 §2.2: a member listed twice in one of this file's kinds or
    // enums, reported at its own line (the importers' copies fold).
    let own_enums: BTreeMap<String, Vec<String>> = tm
        .domains
        .iter()
        .filter(|(n, _)| !tm.rel_kinds.kinds.contains_key(*n))
        .map(|(n, d)| (n.clone(), d.members.clone()))
        .collect();
    for d in crate::rel_schema::check_member_dups(&meta, &tm.rel_kinds, &own_enums) {
        let origin = here(d.span);
        diags.push(crate::rel_schema::at_origin(d, Some(&origin)));
    }
    let failed_heads = tm.rel_rule_failed_heads.clone();
    // One cursor for every `add:` list: its members are positioned in file
    // order, so in one walk of their lines.
    let mut cursor = idx.cursor();
    let kind_adds = tm
        .rel_kinds
        .adds
        .iter()
        .map(|(kind, members)| crate::rel_schema::KindAdd {
            kind: kind.clone(),
            members: members.clone(),
            member_spans: crate::rel_schema::add_member_spans(&meta, kind, members)
                .into_iter()
                .map(|s| s.map(|s| crate::rel_schema::positioned_by(&mut cursor, text.len(), s)))
                .collect(),
            origin: Some(key(kind)),
            span: at,
            labels: tm
                .rel_kinds
                .add_labels
                .get(kind)
                .cloned()
                .unwrap_or_default(),
        })
        .collect();
    let faulty = tm.state.faulty;
    let clock_rejected = tm.state.clock_rejected;
    let mut invalid_rows = crate::meta::StateSchema {
        invalid: tm.state.invalid,
        ..Default::default()
    };
    invalid_rows.place_invalid(&canon.file_name().map_or_else(
        || canon.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    ));
    let invalid = invalid_rows.invalid;
    let state = tm.state.decls;
    let defs = tm.defs;
    let domains = tm.domains;
    let rel_kinds = tm.rel_kinds;
    let rel_relations = tm.rel_relations;
    let facts = tm.rel_facts;
    let rules = tm.rel_rules;
    let state_index = tm.state_index;
    let per_pending = tm
        .per_pending
        .into_iter()
        .map(|p| {
            let origin = here(p.span);
            (p, origin)
        })
        .collect();
    let cast = tm.cast;
    let clock = tm.clock.map(|c| (c, key("clock").span));
    let terminal = tm.terminal.map(|t| {
        let persists = match t.persists {
            crate::gates::Persists::Yes(at) => crate::gates::Persists::Yes(here(at).span),
            p => p,
        };
        (t.when.raw, here(t.when.span).span, persists)
    });
    let seasons = (!tm.seasons.is_empty()).then(|| {
        let lives = tm
            .seasons
            .keys()
            .map(|n| {
                let at = crate::meta::meta_path_span(&meta, &["seasons", n.as_str(), "live"]);
                (n.clone(), here(at).span)
            })
            .collect();
        (tm.seasons, key("seasons").span, lives)
    });
    let uses = tm.uses;
    let extends = tm.extends;
    (
        ParsedDoc {
            raw_yaml: meta.raw_yaml.clone(),
            state,
            faulty,
            clock_rejected,
            invalid,
            defs,
            domains,
            quest_ids,
            entry_ids,
            rel_kinds,
            rel_relations,
            facts,
            rules,
            state_index,
            per_pending,
            cast,
            clock,
            terminal,
            seasons,
            origins,
            failed_heads,
            kind_adds,
        },
        uses,
        extends,
    )
}
