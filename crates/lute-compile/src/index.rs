//! Project index (whole-project `lute compile`) — the UNION of every document's
//! artifact vocabulary, plus the document table an engine needs to find them.
//!
//! `docs/runtime/execution-model.md` requires an engine to union `entities` /
//! `enums` / `relations` / `seedFacts` / `rules` / `prereqEdges` across every
//! compiled document before it can evaluate anything: a single artifact carries
//! only the vocabulary ITS own `uses:`/inline declarations folded to, and a
//! relation asserted in one scene is queried from another. Before 0.8.0 every
//! adopter re-implemented that union by hand, each with its own conflict
//! policy. [`build_index`] is that union, computed once by the toolchain that
//! produced the artifacts.
//!
//! ## Determinism
//! Every output array is sorted by a total key and deduplicated:
//! - `documents` by `path`;
//! - `entities` / `enums` / `relations` by `name` — the SAME name-sorted rule a
//!   single artifact already follows (`RelVocab`'s maps are `BTreeMap`s);
//! - `prereqEdges` by `node`, matching the single artifact's own rule;
//! - `entries` (dsl 0.19.0 §7) by document `path`, then document order
//!   within each lore document — the declaration order an engine uses as
//!   its eligibility tiebreak;
//! - `beats` (dsl 0.21.0 §8) by the same rule — document `path`, then
//!   declaration order — the selection tiebreak after priority;
//! - `seedFacts` by `(relation, args)` and `rules` by `(head relation, raw)`.
//!   A single artifact emits these two in vocabulary (import-then-inline)
//!   order, which is only meaningful WITHIN one document — a union has no such
//!   order, so it gets an explicit total one instead.
//!
//! ## Conflicts are errors, never a silent pick
//! Two documents declaring the same entity kind / enum / relation / prerequisite
//! node with a DIFFERENT signature cannot both be right, and picking one would
//! silently change what half the project validated against. That is an
//! [`IndexError`], reported with the same wording the composition layer uses for
//! a cross-import duplicate (`E-USES-DUP-RELATION`'s "declared by two imports").
//! `seedFacts` and `rules` have no signature to conflict over — an identical
//! tuple/rule from two documents is one fact, deduplicated (spec §4.1: facts and
//! rules always UNION, never dup-checked).

use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;

use lute_check::seed_keys::{SeedKeys, key_conflict_message};
use lute_ir::{
    BeatKind, IndexBeat, IndexDef, IndexDocument, IndexEntry, IndexOccasion, ProjectIndex,
    RuleEntry, SeedFactEntry, StateDomain,
};

use crate::ir::{ArtifactMeta, Command, ExecutionIr, Stamp};

#[derive(Clone, Debug, Default)]
pub struct IndexUnions {
    pub occasions: BTreeMap<String, IndexOccasion>,
    pub world_events: Vec<String>,
    /// 0.41.0 §4.1: per bridge directive tag, each written result field's
    /// declared type.
    pub bridge_results: BTreeMap<String, BTreeMap<String, lute_manifest::types::Type>>,
    pub cast: BTreeMap<String, String>,
    /// dsl 0.41.0 §4.3: the project defs ([`document_defs`]
    /// unioned over the documents), carried as `ProjectIndex.defs`.
    pub defs: BTreeMap<String, IndexDef>,
    /// dsl 0.47.0 §2.2: the manifest's `defaults.contentLang`, carried as
    /// `ProjectIndex.contentLang`.
    pub content_lang: Option<String>,
}

/// dsl 0.41.0 §4.3: the project defs one document sees — its
/// plugins' `defs:`, then its `uses:` schema imports over them (the
/// checker's precedence; the document's own frontmatter defs are local to it
/// and stay out) — each with its body `@def`-expanded and lowered exactly as
/// a seam condition is, every identifier naming one of its parameters
/// lowered to a `param` node. A def with a parameter of a non-scalar type (a
/// host cannot pass a list, record or map argument), or one whose body does
/// not expand or lower (the checker reports it), is left out. So is an
/// invalid def (§3.2, a `type: number`; the loader already drops a plugin's)
/// and every def that references one: its body is absent from the
/// expansion table, so the dependant does not expand.
pub fn document_defs(input: &lute_check::CheckInput) -> BTreeMap<String, IndexDef> {
    let mut bodies = BTreeMap::new();
    let mut params = BTreeMap::new();
    let mut host = BTreeMap::new();
    for (name, d) in &input.snapshot().defs {
        bodies.insert(name.clone(), d.cel.clone());
        params.insert(
            name.clone(),
            d.params
                .iter()
                .map(|p| (p.name.clone(), p.ty.clone()))
                .collect(),
        );
        host.insert(name.clone(), d.host);
    }
    for (name, v) in &input.imports().defs {
        if lute_check::def_decl::is_invalid(v) {
            // It may shadow a plugin def of the same name: neither is
            // the def this document sees.
            bodies.remove(name);
            continue;
        }
        if let Some(body) = v.get("cel").and_then(yaml_serde::Value::as_str) {
            bodies.insert(name.clone(), body.to_string());
        }
        params.insert(name.clone(), lute_check::params_from_yaml(v));
        host.insert(name.clone(), lute_check::def_decl::is_host(v));
    }
    let table = lute_check::DefTable {
        bodies: &bodies,
        params: &params,
    };
    bodies
        .iter()
        .filter_map(|(name, body)| {
            let declared = params.get(name).map_or(&[][..], Vec::as_slice);
            if !declared.iter().all(|(_, ty)| is_scalar(ty)) {
                return None;
            }
            let raw = lute_check::expand_cel(body, &table, None, &mut vec![name.clone()]).ok()?;
            let names: Vec<&str> = declared.iter().map(|(p, _)| p.as_str()).collect();
            let expr = crate::expr::lower_with_params(&raw, &names)?;
            let authored = (raw != *body).then(|| body.clone());
            let def = IndexDef {
                cel: raw,
                expr,
                authored,
                params: declared
                    .iter()
                    .map(|(name, ty)| lute_manifest::schema::DefParam {
                        name: name.clone(),
                        ty: ty.clone(),
                    })
                    .collect(),
                host: host.get(name).copied().unwrap_or(false),
            };
            Some((name.clone(), def))
        })
        .collect()
}

/// 0.41.0 §4.3: the parameter types a host can pass as one JSON scalar.
fn is_scalar(ty: &lute_manifest::types::Type) -> bool {
    use lute_manifest::types::Type;
    matches!(
        ty,
        Type::Bool
            | Type::Int
            | Type::Double
            | Type::Str
            | Type::Enum(_)
            | Type::Domain(_)
            | Type::Entity(_)
    )
}

/// One document's contribution to the index.
#[derive(Debug)]
pub struct IndexInput<'a> {
    /// Source path, forward-slash relative to the project root.
    pub path: String,
    /// Artifact path, forward-slash relative to the output directory.
    pub artifact_path: String,
    pub artifact: &'a ExecutionIr,
}

/// Why an index could not be built. Both variants name BOTH offending
/// documents — a conflict report that names one side is not actionable.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum IndexError {
    /// Two documents resolved DIFFERENT capability snapshots. A project
    /// resolves one snapshot per document by `profile:`, so this means two
    /// profiles are in play and the index has no single stamp to carry.
    CapabilityMismatch {
        first_doc: String,
        first: String,
        other_doc: String,
        other: String,
    },
    /// Two documents declared `name` with different signatures.
    Conflict {
        noun: &'static str,
        name: String,
        first_doc: String,
        other_doc: String,
    },
    /// Two documents seed one key of a `key:` relation with different facts
    /// (`E-FACT-KEY-CONFLICT`).
    SeedKeyConflict { message: String },
}

impl std::fmt::Display for IndexError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            IndexError::CapabilityMismatch {
                first_doc,
                first,
                other_doc,
                other,
            } => write!(
                f,
                "documents resolve different capability snapshots: `{first_doc}` is `{first}` \
                 but `{other_doc}` is `{other}` — two profiles are in play, so the project \
                 has no single `capabilitySnapshot` to index (plugin §13)"
            ),
            IndexError::Conflict {
                noun,
                name,
                first_doc,
                other_doc,
            } => write!(
                f,
                "{noun} `{name}` is declared with conflicting signatures by two documents \
                 (`{first_doc}` and `{other_doc}`)"
            ),
            IndexError::SeedKeyConflict { message } => f.write_str(message),
        }
    }
}

impl std::error::Error for IndexError {}

/// Accumulate one name-keyed vocabulary axis, rejecting a same-name /
/// different-signature redeclaration. "Signature" is the entry's own SERIALIZED
/// form — exactly the bytes that would reach an artifact — so the comparison can
/// never drift from what the union actually emits.
struct Axis<T> {
    noun: &'static str,
    seen: BTreeMap<String, (String, T, String)>,
}

impl<T: Clone + Serialize> Axis<T> {
    fn new(noun: &'static str) -> Self {
        Self {
            noun,
            seen: BTreeMap::new(),
        }
    }

    fn push(&mut self, name: &str, entry: &T, doc: &str, errors: &mut Vec<IndexError>) {
        // A `Serialize` impl over plain owned data cannot fail; the fallback
        // keeps this total rather than panicking on a hypothetical one.
        let sig = serde_json::to_string(entry).unwrap_or_default();
        match self.seen.get(name) {
            Some((prev_sig, _, prev_doc)) => {
                if *prev_sig != sig {
                    errors.push(IndexError::Conflict {
                        noun: self.noun,
                        name: name.to_string(),
                        first_doc: prev_doc.clone(),
                        other_doc: doc.to_string(),
                    });
                }
            }
            None => {
                self.seen
                    .insert(name.to_string(), (sig, entry.clone(), doc.to_string()));
            }
        }
    }

    /// Name-sorted by construction (`BTreeMap`).
    fn finish(self) -> Vec<T> {
        self.seen.into_values().map(|(_, entry, _)| entry).collect()
    }
}

/// Build the project index over already-compiled artifacts.
///
/// `docs` may arrive in any order — `documents` is sorted by `path` and every
/// vocabulary axis by its own total key, so the output is byte-stable. Conflict
/// reporting IS order-sensitive in one harmless way: the "first" document named
/// in an [`IndexError::Conflict`] is whichever came first in `docs`, so callers
/// pass a path-sorted slice to make the message itself deterministic too.
///
/// `Err` carries EVERY problem found, not just the first — a project with three
/// conflicting relations should report three, not force three rebuilds.
pub fn build_index(
    ir_version: &str,
    docs: &[IndexInput<'_>],
    unions: &IndexUnions,
) -> Result<ProjectIndex, Vec<IndexError>> {
    let mut errors = Vec::new();

    let capability: Option<(&str, &str)> = docs
        .first()
        .map(|d| (d.path.as_str(), d.artifact.capability_snapshot.as_str()));
    errors
        .extend(capability_mismatches(docs.iter().map(|d| {
            (d.path.as_str(), d.artifact.capability_snapshot.as_str())
        })));

    let mut entities = Axis::new("entity kind");
    let mut enums = Axis::new("enum");
    let mut relations = Axis::new("relation");
    let mut prereqs = Axis::new("prerequisite node");
    // dsl 0.24.0 §1: one clock per project — two documents carrying
    // different ones is a conflict like any vocabulary's.
    let mut clocks = Axis::new("clock");
    // dsl 0.27.0 §4: one gate per occasion, one terminal per project.
    let mut gates = Axis::new("occasion gate");
    let mut terminals = Axis::new("terminal");
    // dsl 0.27.0 §5: one declaration per season name across the project.
    let mut seasons = Axis::new("season");
    // Facts and rules always UNION (spec §4.1) — an identical tuple/rule from
    // two documents is ONE declaration, so these dedupe on the whole value and
    // can never conflict.
    let mut seed_facts: BTreeMap<(String, Vec<String>), SeedFactEntry> = BTreeMap::new();
    let mut outside_run: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
    let mut rules: BTreeMap<(String, String), RuleEntry> = BTreeMap::new();
    let mut identity_renames: BTreeMap<String, lute_manifest::project::IdentityRename> =
        BTreeMap::new();
    let mut required_semantics: BTreeSet<String> = BTreeSet::new();
    let mut state_domains: BTreeMap<String, StateDomain> = BTreeMap::new();
    let mut state_docs: Vec<&IndexInput<'_>> = docs.iter().collect();
    state_docs.sort_by(|a, b| a.path.cmp(&b.path));
    for d in &state_docs {
        for entry in &d.artifact.state {
            if let Some((kind, members)) = &entry.member_domain {
                state_domains
                    .entry(entry.path.clone())
                    .or_insert_with(|| StateDomain {
                        kind: kind.clone(),
                        members: members.to_vec(),
                    });
            }
        }
    }

    for d in docs {
        let a = d.artifact;
        if !a.identity_renames.is_empty() {
            required_semantics.insert("lute.identity.renames/1".to_string());
        }
        for rename in &a.identity_renames {
            identity_renames
                .entry(rename.from.clone())
                .or_insert_with(|| rename.clone());
        }
        required_semantics.extend(a.required_semantics.iter().cloned());
        for e in &a.entities {
            entities.push(&e.name, e, &d.path, &mut errors);
        }
        for e in &a.enums {
            enums.push(&e.name, e, &d.path, &mut errors);
        }
        for r in &a.relations {
            relations.push(&r.name, r, &d.path, &mut errors);
        }
        for p in &a.prereq_edges {
            prereqs.push(&p.node, p, &d.path, &mut errors);
        }
        if let Some(c) = &a.clock {
            clocks.push("clock", c, &d.path, &mut errors);
        }
        for g in &a.gates {
            gates.push(&g.occasion, g, &d.path, &mut errors);
        }
        if let Some(t) = &a.terminal {
            terminals.push(
                "terminal",
                &(t.clone(), a.terminal_persists),
                &d.path,
                &mut errors,
            );
        }
        for s in &a.seasons {
            seasons.push(&s.name, s, &d.path, &mut errors);
        }
        outside_run.extend(a.outside_run.iter().cloned());
        for f in &a.seed_facts {
            seed_facts
                .entry((f.relation.clone(), f.args.clone()))
                .or_insert_with(|| f.clone());
        }
        for r in &a.rules {
            rules
                .entry((r.head.relation.clone(), r.raw.clone()))
                .or_insert_with(|| r.clone());
        }
    }

    // dsl 0.3.0 §5: the union holds one fact per `key:`, compared in path
    // order. A seed every importer of a schema carries is reported once.
    let mut keyed = SeedKeys::default();
    let mut reported = BTreeSet::new();
    for d in &state_docs {
        for f in &d.artifact.seed_facts {
            let Some(relation) = d.artifact.relations.iter().find(|r| r.name == f.relation) else {
                continue;
            };
            let Some((first, first_doc)) =
                keyed.add(&f.relation, &relation.key, &f.args, d.path.as_str())
            else {
                continue;
            };
            if reported.insert((&f.relation, &f.args)) {
                errors.push(IndexError::SeedKeyConflict {
                    message: key_conflict_message(
                        &f.relation,
                        &relation.key,
                        &f.args,
                        Some(&d.path),
                        first,
                        Some(first_doc),
                    ),
                });
            }
        }
    }

    if !errors.is_empty() {
        return Err(errors);
    }

    let mut documents: Vec<IndexDocument> = docs
        .iter()
        .map(|d| IndexDocument {
            path: d.path.clone(),
            artifact: d.artifact_path.clone(),
            kind: d.artifact.kind,
            key: document_key(d.artifact),
        })
        .collect();
    documents.sort_by(|a, b| a.path.cmp(&b.path));

    // Entries follow the SAME path order as `documents`, then each lore
    // artifact's own command (= document) order.
    let mut by_path: Vec<&IndexInput<'_>> = docs.iter().collect();
    by_path.sort_by(|a, b| a.path.cmp(&b.path));
    let entries = by_path
        .iter()
        .flat_map(|d| {
            d.artifact.commands.iter().filter_map(move |c| match c {
                Command::Entry(e) => Some(IndexEntry {
                    id: e.id.clone(),
                    document: d.path.clone(),
                    target: e.target.clone(),
                    category: e.category.clone(),
                    series: e.series.clone(),
                    order: e.order,
                }),
                _ => None,
            })
        })
        .collect();

    // Beats (dsl 0.21.0 §8) follow the same path order: a scene document
    // contributes at most its one `meta.beat`, a lore document every entry
    // that names an occasion and every bundle `beat` (dsl 0.23.0 §4), in
    // command (= declaration) order.
    let beats = by_path
        .iter()
        .flat_map(|d| {
            let scene = match &d.artifact.meta {
                ArtifactMeta::Scene(m) => m.beat.as_ref().map(|b| IndexBeat {
                    id: m.id.clone(),
                    kind: BeatKind::Scene,
                    document: d.path.clone(),
                    on: b.on.clone(),
                    target: b.target.clone(),
                    priority: b.priority,
                    once: Some(b.once.clone()),
                    when: b.when.as_ref().map(|w| w.raw.clone()),
                    title: m.title.clone(),
                    share: b.share.clone(),
                    target_kind: b.target_kind.clone(),
                    for_kind: b.for_kind.clone(),
                    spent_by: b.spent_by.as_ref().map(|s| s.raw.clone()),
                    advances: b.advances,
                }),
                ArtifactMeta::Quest(_) | ArtifactMeta::Lore(_) => None,
            };
            let entries = d.artifact.commands.iter().filter_map(move |c| match c {
                Command::Entry(e) => e.on.as_ref().map(|on| IndexBeat {
                    id: e.id.clone(),
                    kind: BeatKind::Entry,
                    document: d.path.clone(),
                    on: on.clone(),
                    target: e.target.clone(),
                    priority: e.priority.unwrap_or(0),
                    once: e.once.clone(),
                    when: e.when.as_ref().map(|w| w.raw.clone()),
                    title: e.title.clone(),
                    share: e.share.clone(),
                    target_kind: e.target_kind.clone(),
                    for_kind: e.for_kind.clone(),
                    spent_by: e.spent_by.as_ref().map(|s| s.raw.clone()),
                    advances: e.advances,
                }),
                Command::Beat(b) => Some(IndexBeat {
                    id: b.id.clone(),
                    kind: BeatKind::Bundle,
                    document: d.path.clone(),
                    on: b.on.clone(),
                    target: b.target.clone(),
                    priority: b.priority,
                    once: Some(b.once.clone()),
                    when: b.when.as_ref().map(|w| w.raw.clone()),
                    title: b.title.clone(),
                    share: b.share.clone(),
                    target_kind: b.target_kind.clone(),
                    for_kind: b.for_kind.clone(),
                    spent_by: b.spent_by.as_ref().map(|s| s.raw.clone()),
                    advances: b.advances,
                }),
                _ => None,
            });
            scene.into_iter().chain(entries)
        })
        .collect();

    let (terminal, terminal_persists) = terminals
        .finish()
        .into_iter()
        .next()
        .map_or((None, false), |(t, p)| (Some(t), p));
    Ok(ProjectIndex {
        ir_version: ir_version.to_string(),
        capability_snapshot: capability.map_or_default(|(_, v)| v.to_string()),
        required_semantics: required_semantics.into_iter().collect(),
        identity_renames: identity_renames.into_values().collect(),
        content_lang: unions.content_lang.clone(),
        documents,
        entities: entities.finish(),
        enums: enums.finish(),
        relations: relations.finish(),
        seed_facts: seed_facts.into_values().collect(),
        rules: rules.into_values().collect(),
        prereq_edges: prereqs.finish(),
        entries,
        beats,
        clock: clocks.finish().into_iter().next(),
        gates: gates.finish(),
        terminal,
        terminal_persists,
        seasons: seasons.finish(),
        outside_run: outside_run.into_iter().collect(),
        occasions: unions.occasions.clone(),
        world_events: unions.world_events.clone(),
        bridge_results: unions.bridge_results.clone(),
        cast: unions.cast.clone(),
        state_domains,
        defs: unions.defs.clone(),
    })
}

/// `E-CAPABILITY-MISMATCH`: the code whole-project `check` reports an
/// [`IndexError::CapabilityMismatch`] under (0.21.1 T1-11).
pub const E_CAPABILITY_MISMATCH: &str = "E-CAPABILITY-MISMATCH";

/// The single-snapshot gate [`build_index`] enforces, over `(document,
/// capabilitySnapshot)` pairs: one [`IndexError::CapabilityMismatch`] per
/// document whose snapshot differs from the FIRST document's. Shared with
/// whole-project `check` (0.21.1 T1-11), which runs it over each project root's
/// resolved snapshots so a project `play`/whole-project `compile` will refuse cannot
/// pass the check first.
pub fn capability_mismatches<'a>(
    docs: impl IntoIterator<Item = (&'a str, &'a str)>,
) -> Vec<IndexError> {
    let mut docs = docs.into_iter();
    let Some((first_doc, first)) = docs.next() else {
        return Vec::new();
    };
    docs.filter(|(_, v)| *v != first)
        .map(|(other_doc, other)| IndexError::CapabilityMismatch {
            first_doc: first_doc.to_string(),
            first: first.to_string(),
            other_doc: other_doc.to_string(),
            other: other.to_string(),
        })
        .collect()
}

/// `E-DUP-VOICEKEY` (0.21.1 T1-9, dsl 0.37.0 D6): two lines with DIFFERENT
/// plain text (dsl 0.37.0 §3.6 — inline modifier markup never counts)
/// compiled to one `voiceKey`.
pub const E_DUP_VOICEKEY: &str = "E-DUP-VOICEKEY";

/// One voice asset key shared by lines that say different things. `lines`
/// holds every `(document, lineId, text)` carrying `key`, in `docs` order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VoiceKeyCollision {
    pub key: String,
    pub lines: Vec<(String, String, String)>,
}

impl std::fmt::Display for VoiceKeyCollision {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "voiceKey `{}` is shared by {} lines with different text, so one recording would \
             voice all of them:",
            self.key,
            self.lines.len()
        )?;
        for (doc, line_id, text) in &self.lines {
            write!(f, " `{doc}` {line_id} \"{text}\";")?;
        }
        write!(
            f,
            " a voiceKey template without `{{prefix}}` (such as the 0.21 default \
             `{{speaker}}-{{code}}`) repeats across documents — use the default \
             `{{prefix}}.{{speaker}}-{{code}}` in lute.project.yaml's `identity.voiceKey` \
             (renames every voice asset) or give the lines distinct `code=`s"
        )
    }
}

/// Every `voiceKey` carried by two or more lines (any role) whose `text` — the
/// plain derivation, markup removed (dsl 0.37.0 §3.6) — differs,
/// across ALL of `docs` (a project's documents compile independently, so
/// only a project-wide pass can see the collision). Lines repeating the same
/// text under one key share a recording legitimately and are not reported.
/// Sorted by key.
pub fn voice_key_collisions(docs: &[IndexInput<'_>]) -> Vec<VoiceKeyCollision> {
    let mut by_key: BTreeMap<&str, Vec<(&str, &str, &str)>> = BTreeMap::new();
    for d in docs {
        for c in &d.artifact.commands {
            if let Command::Line(l) = c {
                by_key.entry(l.voice_key.as_str()).or_default().push((
                    d.path.as_str(),
                    l.line_id.as_str(),
                    l.text.as_str(),
                ));
            }
        }
    }
    by_key
        .into_iter()
        .filter(|(_, lines)| lines.iter().any(|(_, _, t)| *t != lines[0].2))
        .map(|(key, lines)| VoiceKeyCollision {
            key: key.to_string(),
            lines: lines
                .into_iter()
                .map(|(d, id, t)| (d.to_string(), id.to_string(), t.to_string()))
                .collect(),
        })
        .collect()
}

/// `E-LINE-ID-DUP` (0.51.0 §5.3): two localization units with one final
/// `lineId` — the backstop for every identity shape, custom templates
/// without `{prefix}` included.
pub const E_LINE_ID_DUP: &str = "E-LINE-ID-DUP";

/// What a localization unit is (`E-LINE-ID-DUP`'s wording).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnitKind {
    Line,
    Option,
    Prompt,
    DirectiveText,
}

impl UnitKind {
    /// The author's name for the unit.
    pub fn noun(self) -> &'static str {
        match self {
            UnitKind::Line => "line",
            UnitKind::Option => "choice option",
            UnitKind::Prompt => "prompt",
            UnitKind::DirectiveText => "directive text",
        }
    }
}

/// One localization unit: its document, kind and record `addr`, and the
/// component (innermost) its record was expanded from — whose file the
/// record's source span is in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnitSite {
    pub doc: String,
    pub kind: UnitKind,
    pub addr: String,
    pub component: Option<String>,
}

/// A `lineId` a later unit (`unit`) shares with an earlier one (`first`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LineIdDup {
    pub line_id: String,
    pub first: UnitSite,
    pub unit: UnitSite,
}

impl LineIdDup {
    /// The diagnostic message, naming the first unit at `first_at` (a
    /// `path:line` when the caller can place it, else its document).
    pub fn message(&self, first_at: &str) -> String {
        format!(
            "lineId `{}` of this {} is also the lineId of the {} at {first_at} — a lineId keys \
             one translation",
            self.line_id,
            self.unit.kind.noun(),
            self.first.kind.noun()
        )
    }
}

/// Every unit of `docs` (lines, choice and hub options, prompts, directive
/// texts; in `docs` order, then record order) whose final `lineId` an
/// earlier unit already carries. Units expanded from one component at
/// several `::use` sites differ by their instance segment under a template
/// with `{prefix}`; one without it (`{speaker}_{code}`) makes them meet.
pub fn line_id_duplicates(docs: &[IndexInput<'_>]) -> Vec<LineIdDup> {
    let mut first: BTreeMap<&str, UnitSite> = BTreeMap::new();
    let mut dups = Vec::new();
    for d in docs {
        let mut units: Vec<(&str, UnitKind, &str, &Stamp)> = Vec::new();
        for c in &d.artifact.commands {
            match c {
                Command::Line(l) => units.push((&l.line_id, UnitKind::Line, &l.position, &l.stamp)),
                Command::Choice(ch) => {
                    for o in &ch.options {
                        units.push((&o.line_id, UnitKind::Option, &ch.position, &ch.stamp));
                    }
                    if let Some(id) = &ch.prompt_line_id {
                        units.push((id, UnitKind::Prompt, &ch.position, &ch.stamp));
                    }
                }
                Command::Hub(h) => {
                    for o in &h.options {
                        units.push((&o.line_id, UnitKind::Option, &h.position, &h.stamp));
                    }
                    if let Some(id) = &h.prompt_line_id {
                        units.push((id, UnitKind::Prompt, &h.position, &h.stamp));
                    }
                }
                Command::Plugin(p) => {
                    for text in p.localized.values() {
                        units.push((
                            &text.line_id,
                            UnitKind::DirectiveText,
                            &p.position,
                            &p.stamp,
                        ));
                    }
                }
                _ => {}
            }
        }
        for (line_id, kind, addr, stamp) in units {
            if line_id.is_empty() {
                continue;
            }
            let site = UnitSite {
                doc: d.path.clone(),
                kind,
                addr: addr.to_string(),
                component: stamp.source.as_ref().map(|s| s.component.clone()),
            };
            match first.get(line_id) {
                Some(earlier) => dups.push(LineIdDup {
                    line_id: line_id.to_string(),
                    first: earlier.clone(),
                    unit: site,
                }),
                None => {
                    first.insert(line_id, site);
                }
            }
        }
    }
    dups
}

/// The document's canonical node key (see [`IndexDocument::key`]). A scene's
/// key is [`SceneMeta::id`] verbatim — the shared canonical scene key
/// ([`lute_check::meta::canonical_scene_key`], dsl 0.15.0 §2) already
/// stamped into the artifact by `artifact_meta`, so the index can never
/// name a scene differently from the addressing prefix or whole-project `check`'s
/// scene-key grouping. A quest or lore document with an authored `id:` is
/// keyed by it (dsl 0.19.0 §2.1); without one, by its first declared
/// `<quest id>` (`<entry id>`). A quest/lore document with neither has no
/// key; that shape never survives the check gate, so the empty string is a
/// total fallback, not a real output.
pub fn document_key(artifact: &ExecutionIr) -> String {
    let authored = match &artifact.meta {
        ArtifactMeta::Scene(m) => return m.id.clone(),
        ArtifactMeta::Quest(m) => m.id.as_ref(),
        ArtifactMeta::Lore(m) => m.id.as_ref(),
    };
    if let Some(id) = authored {
        return id.clone();
    }
    artifact
        .commands
        .iter()
        .find_map(|c| match c {
            Command::Quest(q) => Some(q.id.clone()),
            Command::Entry(e) => Some(e.id.clone()),
            _ => None,
        })
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ir::{BeatIr, CelPairExt, SceneMeta};
    use lute_ir::{
        AtomEntry, BeatOnce, CelPair, DocKind, PrereqEdge, PrereqEdgeEntry, RelationEntry,
    };

    fn scene(character: &str, capability: &str) -> ExecutionIr {
        ExecutionIr {
            kind: DocKind::Scene,
            lute: "0.11.0".to_string(),
            ir_version: "0.11.0".to_string(),
            capability_snapshot: capability.to_string(),
            identity_renames: Vec::new(),
            required_semantics: Vec::new(),
            meta: ArtifactMeta::Scene(SceneMeta {
                id: format!("{character}.s01ep02"),
                character: Some(character.to_string()),
                season: Some(1),
                episode: Some(2),
                episode_id: Some("s01ep02".to_string()),
                title: None,
                extra: BTreeMap::new(),
                plugin: BTreeMap::new(),
                beat: None,
            }),
            state: crate::StateTable::default(),
            entities: Vec::new(),
            enums: Vec::new(),
            relations: Vec::new(),
            seed_facts: Vec::new(),
            rules: Vec::new(),
            commands: Vec::new(),
            prereq_edges: Vec::new(),
            sections: Vec::new(),
            clock: None,
            gates: Vec::new(),
            terminal: None,
            terminal_persists: false,
            seasons: Vec::new(),
            outside_run: Vec::new(),
            cel_env: Default::default(),
        }
    }

    fn relation(name: &str, args: &[&str]) -> RelationEntry {
        RelationEntry {
            name: name.to_string(),
            args: args.iter().map(std::string::ToString::to_string).collect(),
            tier: Some("run".to_string()),
            derive: false,
            reserved: false,
            key: Vec::new(),
            excludes: Vec::new(),
        }
    }

    fn fact(relation: &str, arg: &str) -> SeedFactEntry {
        SeedFactEntry {
            relation: relation.to_string(),
            args: vec![arg.to_string()],
        }
    }

    fn rule(head: &str, raw: &str) -> RuleEntry {
        RuleEntry {
            head: AtomEntry {
                relation: head.to_string(),
                terms: Vec::new(),
            },
            body: Vec::new(),
            raw: raw.to_string(),
        }
    }

    fn inputs<'a>(docs: &'a [(&str, ExecutionIr)]) -> Vec<IndexInput<'a>> {
        docs.iter()
            .map(|(p, a)| IndexInput {
                path: (*p).to_string(),
                artifact_path: format!("{p}.json"),
                artifact: a,
            })
            .collect()
    }

    #[test]
    fn unions_dedupes_and_sorts_every_axis() {
        let mut a = scene("marina", "cap-1");
        a.required_semantics = vec!["lute.core/1".into(), "lute.knowledge.facts/1".into()];
        a.relations = vec![relation("knows", &["npc"]), relation("owns", &["item"])];
        a.seed_facts = vec![fact("knows", "kai"), fact("owns", "key")];
        a.rules = vec![rule("trusts", "trusts(X) :- knows(X)")];
        a.prereq_edges = vec![PrereqEdgeEntry {
            node: "marina.s01ep02".to_string(),
            edge: PrereqEdge::After("visited(\"a.b\")".to_string()),
            formula: None,
        }];
        let mut b = scene("kai", "cap-1");
        b.required_semantics = vec!["lute.core/1".into(), "lute.quest.lifecycle/1".into()];
        // Same relation + same fact + same rule as `a`: one union entry each.
        b.relations = vec![relation("knows", &["npc"]), relation("aware", &["npc"])];
        b.seed_facts = vec![fact("knows", "kai")];
        b.rules = vec![rule("trusts", "trusts(X) :- knows(X)")];

        // Deliberately UNSORTED input: `documents` must still come out sorted.
        let docs = [("z/b.lute", b), ("a/a.lute", a)];
        let index =
            build_index("0.9.0", &inputs(&docs), &IndexUnions::default()).expect("no conflicts");

        assert_eq!(
            index
                .documents
                .iter()
                .map(|d| d.path.as_str())
                .collect::<Vec<_>>(),
            vec!["a/a.lute", "z/b.lute"],
            "documents sort by path"
        );
        assert_eq!(index.documents[0].artifact, "a/a.lute.json");
        assert_eq!(index.documents[0].key, "marina.s01ep02");
        assert_eq!(
            index.required_semantics,
            vec![
                "lute.core/1",
                "lute.knowledge.facts/1",
                "lute.quest.lifecycle/1",
            ]
        );
        assert_eq!(index.capability_snapshot, "cap-1");
        assert_eq!(
            index
                .relations
                .iter()
                .map(|r| r.name.as_str())
                .collect::<Vec<_>>(),
            vec!["aware", "knows", "owns"],
            "relations union, dedupe, and sort by name"
        );
        assert_eq!(index.seed_facts.len(), 2, "the shared fact dedupes");
        assert_eq!(index.rules.len(), 1, "the shared rule dedupes");
        assert_eq!(index.prereq_edges.len(), 1);
    }

    #[test]
    fn two_documents_seeding_one_key_differently_are_an_error() {
        let doc = |character: &str, place: &str| {
            let mut a = scene(character, "cap-1");
            let mut at = relation("at", &["who", "place"]);
            at.key = vec![0];
            a.relations = vec![at];
            a.seed_facts = vec![SeedFactEntry {
                relation: "at".to_string(),
                args: vec!["mira".to_string(), place.to_string()],
            }];
            a
        };
        // Unsorted: the later seed is the later path's.
        let docs = [
            ("b.lute", doc("kai", "tower")),
            ("a.lute", doc("marina", "harbor")),
        ];
        let errors = build_index("0.9.0", &inputs(&docs), &IndexUnions::default())
            .expect_err("one key, two places");
        let message = errors[0].to_string();
        assert!(
            errors.len() == 1
                && message.contains("`at(mira, tower)` in `b.lute`")
                && message.contains("`at(mira, harbor)` in `a.lute`"),
            "{message}"
        );
    }

    #[test]
    fn a_conflicting_signature_is_an_error_not_a_silent_pick() {
        let mut a = scene("marina", "cap-1");
        a.relations = vec![relation("knows", &["npc"])];
        let mut b = scene("kai", "cap-1");
        b.relations = vec![relation("knows", &["npc", "item"])];
        let docs = [("a.lute", a), ("b.lute", b)];
        let errors = build_index("0.9.0", &inputs(&docs), &IndexUnions::default())
            .expect_err("arity differs");
        assert_eq!(
            errors,
            vec![IndexError::Conflict {
                noun: "relation",
                name: "knows".to_string(),
                first_doc: "a.lute".to_string(),
                other_doc: "b.lute".to_string(),
            }]
        );
        assert!(
            errors[0].to_string().contains("conflicting signatures"),
            "{}",
            errors[0]
        );
    }

    #[test]
    fn two_capability_snapshots_are_an_error() {
        let docs = [
            ("a.lute", scene("marina", "cap-1")),
            ("b.lute", scene("kai", "cap-2")),
        ];
        let errors = build_index("0.9.0", &inputs(&docs), &IndexUnions::default())
            .expect_err("two profiles");
        assert!(
            matches!(errors[0], IndexError::CapabilityMismatch { .. }),
            "{errors:?}"
        );
    }

    #[test]
    fn empty_vocabulary_arrays_are_still_emitted() {
        let docs = [("a.lute", scene("marina", "cap-1"))];
        let index = build_index("0.9.0", &inputs(&docs), &IndexUnions::default()).unwrap();
        let json = index.to_json().unwrap();
        for key in [
            "entities",
            "enums",
            "relations",
            "seedFacts",
            "rules",
            "prereqEdges",
        ] {
            assert!(
                json.contains(&format!("\"{key}\": []")),
                "missing empty `{key}`: {json}"
            );
        }
        // Declaration order, not alphabetical.
        let pos = |k: &str| json.find(k).unwrap_or(usize::MAX);
        assert!(pos("\"irVersion\"") < pos("\"capabilitySnapshot\""));
        assert!(pos("\"capabilitySnapshot\"") < pos("\"documents\""));
        assert!(pos("\"documents\"") < pos("\"entities\""));
        assert!(json.ends_with('\n'));
        // dsl 0.19.0: no lore → no `entries` key (0.18 byte-identity);
        // dsl 0.21.0: no beats → no `beats` key (0.20 byte-identity).
        assert!(!json.contains("\"entries\""), "{json}");
        assert!(!json.contains("\"beats\""), "{json}");
    }

    fn lore(capability: &str, entries: &[(&str, Option<&str>, Option<u32>)]) -> ExecutionIr {
        use crate::ir::{EntryCmd, LoreMeta};
        let mut a = scene("unused", capability);
        a.kind = DocKind::Lore;
        a.meta = ArtifactMeta::Lore(LoreMeta {
            id: None,
            title: None,
            series: None,
            content_lang: None,
            extra: BTreeMap::new(),
            plugin: BTreeMap::new(),
        });
        a.commands = entries
            .iter()
            .enumerate()
            .map(|(i, (id, series, order))| {
                Command::Entry(EntryCmd {
                    position: format!("{:03}-0100", i + 1),
                    id: (*id).to_string(),
                    target: Some(format!("item.{id}")),
                    category: Some("note".to_string()),
                    title: None,
                    title_line_id: None,
                    series: series.map(str::to_string),
                    order: *order,
                    when: None,
                    body: format!("{:03}-0200", i + 1),
                    on: None,
                    priority: None,
                    once: None,
                    share: None,
                    target_kind: None,
                    for_kind: None,
                    advances: None,
                    spent_by: None,
                    stamp: Stamp::default(),
                })
            })
            .collect();
        a
    }

    /// dsl 0.19.0 §7: `entries` rows follow `documents`' path order, then
    /// each lore document's own declaration order (NOT id order — the
    /// engine's eligibility tiebreak); `document` is the row's
    /// `documents[].path`; a lore document's key is its first entry id.
    #[test]
    fn entries_rows_follow_document_path_then_declaration_order() {
        let docs = [
            (
                "lore/z.lute",
                lore("cap-1", &[("zeta", None, None), ("alpha", None, None)]),
            ),
            ("scene.lute", scene("marina", "cap-1")),
            (
                "lore/a.lute",
                lore(
                    "cap-1",
                    &[
                        ("log2", Some("log"), Some(2)),
                        ("log1", Some("log"), Some(1)),
                    ],
                ),
            ),
        ];
        let index =
            build_index("0.19.0", &inputs(&docs), &IndexUnions::default()).expect("no conflicts");
        let rows: Vec<(&str, &str)> = index
            .entries
            .iter()
            .map(|e| (e.document.as_str(), e.id.as_str()))
            .collect();
        assert_eq!(
            rows,
            vec![
                ("lore/a.lute", "log2"),
                ("lore/a.lute", "log1"),
                ("lore/z.lute", "zeta"),
                ("lore/z.lute", "alpha"),
            ]
        );
        let lore_a = index
            .documents
            .iter()
            .find(|d| d.path == "lore/a.lute")
            .unwrap();
        assert_eq!(lore_a.key, "log2", "first declared entry id");
        assert_eq!(lore_a.kind, DocKind::Lore);
        let json = index.to_json().unwrap();
        let v: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(
            v["entries"][0],
            serde_json::json!({
                "id": "log2",
                "document": "lore/a.lute",
                "target": "item.log2",
                "category": "note",
                "series": "log",
                "order": 2
            })
        );
        assert_eq!(
            v["entries"][2],
            serde_json::json!({
                "id": "zeta",
                "document": "lore/z.lute",
                "target": "item.zeta",
                "category": "note"
            }),
            "unauthored series/order are omitted"
        );
        assert_eq!(v["documents"][0]["kind"], "lore");
    }

    fn beat_scene(id: &str, beat: Option<BeatIr>) -> ExecutionIr {
        let mut a = scene("unused", "cap-1");
        if let ArtifactMeta::Scene(m) = &mut a.meta {
            m.id = id.to_string();
            m.beat = beat.map(Box::new);
        }
        a
    }

    fn beat(on: &str, target: Option<&str>, priority: i64, once: BeatOnce) -> Option<BeatIr> {
        Some(BeatIr {
            on: on.to_string(),
            target: target.map(str::to_string),
            when: None,
            priority,
            once,
            also: false,
            share: None,
            target_kind: None,
            for_kind: None,
            advances: None,
            spent_by: None,
        })
    }

    /// `(id, on, priority)` per entry, in declaration order.
    fn beat_lore(entries: &[(&str, Option<&str>, Option<i64>)]) -> ExecutionIr {
        let plain: Vec<(&str, Option<&str>, Option<u32>)> =
            entries.iter().map(|(id, _, _)| (*id, None, None)).collect();
        let mut a = lore("cap-1", &plain);
        for (c, (_, on, priority)) in a.commands.iter_mut().zip(entries) {
            if let Command::Entry(e) = c {
                e.on = on.map(str::to_string);
                e.priority = *priority;
            }
        }
        a
    }

    /// Rows follow `documents`' path order, then declaration order within a
    /// document (NOT id or priority order — priority is the engine's first
    /// key, this order its tiebreak); non-beat scenes and entries without
    /// `on` contribute nothing; `once` rides on scene rows only; an
    /// unauthored entry priority resolves to `0`.
    #[test]
    fn beats_rows_follow_path_then_declaration_order() {
        let docs = [
            (
                "scenes/b.lute",
                beat_scene(
                    "hades.achilles.run12",
                    beat("talk", Some("npc.achilles"), 50, BeatOnce::User),
                ),
            ),
            ("scenes/a.lute", beat_scene("plain.scene", None)),
            (
                "lore/barks.lute",
                beat_lore(&[
                    ("zBark", Some("talk"), Some(10)),
                    ("lookedUpOnly", None, None),
                    ("aBark", Some("hubVisit"), None),
                ]),
            ),
            (
                "scenes/c.lute",
                beat_scene("dawn", beat("dayStart", None, 0, BeatOnce::None)),
            ),
        ];
        let index =
            build_index("0.21.0", &inputs(&docs), &IndexUnions::default()).expect("no conflicts");
        let rows: Vec<(&str, BeatKind, &str)> = index
            .beats
            .iter()
            .map(|b| (b.document.as_str(), b.kind, b.id.as_str()))
            .collect();
        assert_eq!(
            rows,
            vec![
                ("lore/barks.lute", BeatKind::Entry, "zBark"),
                ("lore/barks.lute", BeatKind::Entry, "aBark"),
                ("scenes/b.lute", BeatKind::Scene, "hades.achilles.run12"),
                ("scenes/c.lute", BeatKind::Scene, "dawn"),
            ]
        );
        let v: serde_json::Value = serde_json::from_str(&index.to_json().unwrap()).unwrap();
        assert_eq!(
            v["beats"][0],
            serde_json::json!({
                "id": "zBark",
                "kind": "entry",
                "document": "lore/barks.lute",
                "on": "talk",
                "target": "item.zBark",
                "priority": 10
            }),
            "entry rows carry no `once`"
        );
        assert_eq!(v["beats"][1]["priority"], 0, "unauthored priority is 0");
        assert_eq!(
            v["beats"][2],
            serde_json::json!({
                "id": "hades.achilles.run12",
                "kind": "scene",
                "document": "scenes/b.lute",
                "on": "talk",
                "target": "npc.achilles",
                "priority": 50,
                "once": "user"
            })
        );
        assert_eq!(
            v["beats"][3],
            serde_json::json!({
                "id": "dawn",
                "kind": "scene",
                "document": "scenes/c.lute",
                "on": "dayStart",
                "priority": 0,
                "once": "none"
            }),
            "an untargeted beat omits `target`"
        );
    }

    /// dsl 0.23.0 §1/§11: a row carries the beat's expanded `when` and its
    /// title — the scene's `title:`, an entry's own `title` — each omitted
    /// when unauthored.
    #[test]
    fn beats_rows_carry_when_and_title() {
        let mut scene_beat = beat("dayStart", None, 5, BeatOnce::Run);
        if let Some(b) = &mut scene_beat {
            b.when = Some(CelPair::from_raw("run.day == 3 && run.slot == \"night\""));
        }
        let mut titled = beat_scene("wed.night", scene_beat);
        if let ArtifactMeta::Scene(m) = &mut titled.meta {
            m.title = Some("Wednesday night".to_string());
        }
        let mut barks = beat_lore(&[("shopBark", Some("placeVisit"), None)]);
        if let Some(Command::Entry(e)) = barks.commands.first_mut() {
            e.title = Some("At the shop".to_string());
            e.when = Some(CelPair::from_raw("run.slot != \"night\""));
        }
        let docs = [
            ("scenes/wed.lute", titled),
            ("lore/barks.lute", barks),
            (
                "scenes/plain.lute",
                beat_scene("plain", beat("dayStart", None, 0, BeatOnce::Run)),
            ),
        ];
        let index =
            build_index("0.23.0", &inputs(&docs), &IndexUnions::default()).expect("no conflicts");
        let v: serde_json::Value = serde_json::from_str(&index.to_json().unwrap()).unwrap();
        assert_eq!(v["beats"][0]["when"], "run.slot != \"night\"");
        assert_eq!(v["beats"][0]["title"], "At the shop");
        assert_eq!(v["beats"][1]["id"], "plain");
        assert!(
            v["beats"][1].get("when").is_none() && v["beats"][1].get("title").is_none(),
            "unauthored `when`/`title` are omitted: {}",
            v["beats"][1]
        );
        assert_eq!(
            v["beats"][2]["when"],
            "run.day == 3 && run.slot == \"night\""
        );
        assert_eq!(v["beats"][2]["title"], "Wednesday night");
    }
}
