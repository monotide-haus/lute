//! Rendering the artifact's state table from the folded schema.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};

use lute_check::CheckInput;
use lute_manifest::types::{Literal, Type};
use lute_syntax::ast::{Arm, Document, Node};

use crate::{StateEntry, StateTable, ir};

/// The RESOLVED + FOLDED state table (§4.1): sorted by path (deterministic).
/// Implicit `scene.choices.*` entries append `unset` to
/// their domain and carry `branch:<id>` provenance (§11.1, plan note 10);
/// reserved quest entries (`quest.<id>.state`, `quest.<id>.activatedAt`,
/// `quest.<id>.objectives.<oid>.done`, IR addendum §1–2, dsl 0.8.0 §5) carry
/// `quest:<id>` provenance and reserved entry entries (`entry.<id>.read`,
/// dsl 0.19.0 §5) carry `entry:<id>` — a `quest.<id>.state` enum
/// ALSO appends `unset` to its domain (mirrors the branch convention) but is
/// NOT seeded a forced default (unlike a branch slot: the engine populates it,
/// maybe-unset, before the quest is known — addendum §3.1's "no default"). The
/// `.state` suffix gate on `append_unset` keeps the opaque `narrativeTime`
/// anchor out of that convention: it has no enumerable domain at all.
///
/// spec 0.49.0 §9.4: the rows of the project vocab's base state are
/// rendered once per vocab ([`ProjectVocab::derived`]) and shared; this
/// document renders only the paths it may render differently
/// ([`lute_check::StateView::own_paths`], its branch and reserved paths).
/// A document whose domains or kind labels differ from the vocab's — what
/// a base row renders — gets a table of its own rows only.
///
/// [`ProjectVocab::derived`]: lute_check::ProjectVocab::derived
pub(crate) fn state_table(
    input: &CheckInput,
    folded: &lute_check::FoldedEnv,
    branch_paths: &BTreeSet<String>,
    reserved: &BTreeMap<String, String>,
) -> StateTable {
    let view = &folded.env.state;
    let vocab = &input.vocab;
    let rows = RowInputs {
        view,
        branch_paths,
        reserved,
        domains: &folded.domains,
        kinds: &folded.env.rel_vocab.kinds,
    };
    let shared = view.shares_base(vocab.view())
        && std::sync::Arc::ptr_eq(&folded.domains, vocab.domains())
        && same_kind_labels(&folded.env.rel_vocab.kinds, &vocab.rel().kinds);
    if !shared {
        return StateTable::from(rows.render(view.iter()).collect::<Vec<_>>());
    }
    let base = vocab.derived(|vocab| {
        let none = BTreeMap::new();
        let base = RowInputs {
            view: vocab.view(),
            branch_paths: &BTreeSet::new(),
            reserved: &none,
            domains: vocab.domains(),
            kinds: &vocab.rel().kinds,
        };
        ir::BaseStateEntries::new(base.render(vocab.view().iter()).collect())
    });
    let mut own: BTreeSet<Cow<'_, str>> = view.own_paths();
    own.extend(
        branch_paths
            .iter()
            .chain(reserved.keys())
            .map(|p| Cow::Borrowed(p.as_str())),
    );
    let own = own
        .into_iter()
        .filter_map(|path| view.get(&path).map(|decl| (path, decl)));
    StateTable::new(base, rows.render(own).collect())
}

/// Whether two kind tables give every kind the same labels (all a state
/// row reads of a kind).
fn same_kind_labels(
    a: &BTreeMap<String, lute_manifest::relations::EntityKindDecl>,
    b: &BTreeMap<String, lute_manifest::relations::EntityKindDecl>,
) -> bool {
    a.len() == b.len()
        && a.iter()
            .zip(b)
            .all(|((na, ka), (nb, kb))| na == nb && ka.labels == kb.labels)
}

/// What a state row is rendered from.
struct RowInputs<'a> {
    view: &'a lute_check::StateView,
    branch_paths: &'a BTreeSet<String>,
    reserved: &'a BTreeMap<String, String>,
    domains: &'a BTreeMap<String, lute_manifest::snapshot::Domain>,
    kinds: &'a BTreeMap<String, lute_manifest::relations::EntityKindDecl>,
}

impl<'a> RowInputs<'a> {
    /// The rows of `decls` (in path order), without the paths the table
    /// leaves implied.
    fn render<'d>(
        &'d self,
        decls: impl Iterator<Item = (Cow<'d, str>, &'d lute_check::StateDecl)> + 'd,
    ) -> impl Iterator<Item = StateEntry> + 'd {
        decls
            // dsl 0.23.0 §6: the checker's `prev.run.*` mirror decls are
            // implied by the `run.*` entries (the engine snapshots them at
            // run end), and dsl 0.24.0 §1's `clock.*` decls by the
            // artifact's `clock` — so the table carries only what content
            // declares or quests reserve.
            .filter(|(path, _)| {
                !lute_manifest::semantics::cel_paths::is_prev_path(path)
                    && !lute_manifest::clock::is_clock_path(path)
            })
            .map(|(path, decl)| self.row(&path, decl))
    }

    fn row(&self, path: &str, decl: &lute_check::StateDecl) -> StateEntry {
        // An entry is an IMPLICIT branch-choice slot (§11.1) IFF its path is
        // one of the `scene.choices.<branchId>` paths folded in from an actual
        // `<branch>`/`<hub>` in the document. (`state:` cannot declare a
        // `scene.choices.*` path, `E-STATE-NAMESPACE`, dsl 0.28.0.)
        let is_implicit = self.branch_paths.contains(path);
        // Same membership discriminator for the reserved quest/entry
        // namespaces (NOT a `quest.`/`entry.` prefix guess): only a path
        // the checker actually folded from a real `<quest>`/`<objective>`/
        // `<entry>` counts. The map value IS the provenance stamp.
        let reserved_owner = self.reserved.get(path);
        let append_unset = is_implicit
            || (reserved_owner.is_some() && path.starts_with("quest.") && path.ends_with(".state"));
        let (ty, domain) = type_label(append_unset, &decl.ty);
        // §4.1 seeds implicit choice slots `default: "unset"` (their domain is
        // choice ids ∪ `unset`, no author default) so the runtime can init the
        // branch record key before any choice is taken. Every other entry —
        // a quest-reserved one included (keeps `lute-check`'s own
        // `None`/`Some(false)` default verbatim) — keeps its declared default;
        // the `or_else` fires only when `default` is absent AND the slot is a
        // real branch.
        let default = decl
            .default
            .as_ref()
            .map(literal_json)
            .or_else(|| is_implicit.then(|| serde_json::Value::String("unset".to_string())));
        let provenance = if is_implicit {
            // `branch:<id>` provenance is exclusive to real implicit slots.
            path.strip_prefix("scene.choices.")
                .map(|id| format!("branch:{id}"))
        } else {
            reserved_owner.cloned()
        };
        StateEntry {
            path: path.to_string(),
            ty,
            domain,
            default,
            owner: decl.owner,
            provenance,
            // dsl 0.24.0 §1: a path typed against a named enum or an
            // entity kind (`{ domain: K }` and `{ entity: K }` are one
            // type to the checker) carries that domain's member labels,
            // so an engine renders `{{path}}` from this one entry.
            labels: match &decl.ty {
                Type::Domain(name) | Type::Entity(name) => {
                    self.domains.get(name).map_or_default(|d| d.labels.clone())
                }
                _ => BTreeMap::new(),
            },
            label_forms: match &decl.ty {
                Type::Domain(name) | Type::Entity(name) => self
                    .kinds
                    .get(name)
                    .map_or_default(|k| lute_ir::LabelForms::of(&k.labels)),
                _ => BTreeMap::new(),
            },
            member_domain: self
                .view
                .domain_members(path)
                .map(|(kind, members)| (kind.clone(), members.as_slice().into())),
        }
    }
}

/// The set of ACTUAL implicit branch-choice slots (§11.1): one
/// `scene.choices.<branchId>` path per `<branch>` in the document, recursing
/// into choice / match-arm bodies (branches nest). This mirrors `lute_check`'s
/// `fold_branches` pre-pass exactly — a component body can never carry a
/// `<branch>` (`E-COMPONENT-BODY`) and normalize/expand preserve branches, so
/// the post-expand document yields the same set the folded schema was built
/// from. Membership here — NOT a `scene.choices.` prefix + `enum` guess — is the
/// discriminator for a real branch slot (folded with `default: None`, seeded
/// `"unset"` in the envelope).
///
/// `pub` so `lute context` (D4) can reuse the SAME discriminator: it appends
/// `unset` to exactly these implicit-slot enum domains, never to author enums —
/// no divergence from this table. The set is expansion-invariant (branches
/// survive normalize/expand, components can't carry them), so a caller may pass
/// the RAW parsed document and get the same paths the folded schema was built on.
pub fn collect_branch_paths(doc: &Document) -> BTreeSet<String> {
    let mut paths = BTreeSet::new();
    for shot in &doc.sections {
        collect_branch_paths_nodes(&shot.body, &mut paths);
    }
    for quest in &doc.quests {
        collect_branch_paths_nodes(&quest.body, &mut paths);
    }
    // dsl 0.23.0 §4: a bundle beat body is a scene body (`fold_branches`).
    for beat in &doc.beats {
        collect_branch_paths_nodes(&beat.body, &mut paths);
    }
    paths
}

fn collect_branch_paths_nodes(nodes: &[Node], paths: &mut BTreeSet<String>) {
    for node in nodes {
        match node {
            Node::Branch(b) => {
                paths.insert(format!("scene.choices.{}", b.id));
                for choice in &b.choices {
                    collect_branch_paths_nodes(&choice.body, paths);
                }
            }
            Node::Match(m) => {
                for arm in &m.arms {
                    match arm {
                        Arm::When { body, .. } | Arm::Otherwise { body, .. } => {
                            collect_branch_paths_nodes(body, paths);
                        }
                    }
                }
            }
            Node::Hub(h) => {
                // The hub folds an implicit `scene.choices.<hubId>` enum slot
                // (same shape/provenance as a `<branch>`, A2). The hub id is the
                // `id` attr (no dedicated AST field); read it via `lower::attr_string`,
                // matching the walker + the B6 schema fold.
                let id = crate::lower::attr_string(&h.attrs, "id").unwrap_or_default();
                paths.insert(format!("scene.choices.{id}"));
                for b in h.bodies() {
                    collect_branch_paths_nodes(b, paths);
                }
            }
            // Quest-only arms (dsl 0.2.0 §4, §6.4): a `<branch>`/`<match>`
            // may live directly in a quest body or inside an `<on>`/
            // `<objective>` arm — recurse through them too (mirrors
            // `lute_check::check::fold_branches_nodes`).
            Node::On(o) => collect_branch_paths_nodes(&o.body, paths),
            Node::Objective(o) => collect_branch_paths_nodes(&o.body, paths),
            // Lines/directives/sets carry no branches; timeline clips are
            // `Directive|Set` only (mirrors `fold_branches`, which skips them).
            _ => {}
        }
    }
}

/// The set of RESERVED quest state paths (dsl 0.2.0 §5.2, dsl 0.8.0 §5, IR
/// addendum §1–2): `quest.<id>.state` and `quest.<id>.activatedAt` (one each
/// per `<quest>`) and, per top-level `<objective>` (grammar admission
/// guarantees objectives appear only directly in a quest body, never nested —
/// mirrors `lute_check::match_check::check_quest`),
/// `quest.<id>.objectives.<oid>.done` — mapped to the owning quest's
/// `"quest:<id>"` provenance stamp. Membership here — NOT a `quest.`
/// prefix guess — is the reliable discriminator between a checker-folded
/// reserved decl and an author's own `quest.<id>.*` scratch declaration.
pub(crate) fn collect_quest_reserved_paths(doc: &Document) -> BTreeMap<String, String> {
    let mut paths = BTreeMap::new();
    for quest in &doc.quests {
        let owner = format!("quest:{}", quest.id);
        paths.insert(format!("quest.{}.state", quest.id), owner.clone());
        paths.insert(format!("quest.{}.activatedAt", quest.id), owner.clone());
        for node in &quest.body {
            if let Node::Objective(o) = node {
                paths.insert(
                    format!("quest.{}.objectives.{}.done", quest.id, o.id),
                    owner.clone(),
                );
            }
        }
    }
    paths
}

/// The RESERVED entry state paths (dsl 0.19.0 §5): one
/// `entry.<id>.read` per `<entry>`, mapped to its `"entry:<id>"` provenance
/// stamp — the [`collect_quest_reserved_paths`] discriminator for lore.
pub(crate) fn collect_entry_reserved_paths(doc: &Document) -> BTreeMap<String, String> {
    doc.entries
        .iter()
        .map(|e| (format!("entry.{}.read", e.id), format!("entry:{}", e.id)))
        .collect()
}

fn type_label(append_unset: bool, ty: &Type) -> (String, Option<Vec<String>>) {
    match ty {
        Type::Bool => ("bool".to_string(), None),
        Type::Int => ("int".to_string(), None),
        Type::Double => ("double".to_string(), None),
        // `text` (0.51.0 §5.1) is a string at the value level.
        Type::Str | Type::Text => ("string".to_string(), None),
        Type::Enum(members) => {
            let mut domain = members.clone();
            // Only a real implicit branch slot's (or quest state's) domain gains
            // `unset`; an author enum keeps its declared members.
            if append_unset {
                domain.push("unset".to_string());
            }
            ("enum".to_string(), Some(domain))
        }
        Type::List(_) => ("list".to_string(), None),
        Type::Record(_) => ("record".to_string(), None),
        Type::Map { .. } => ("map".to_string(), None),
        // Id-flavored types are strings at the value level (§7 plugin types).
        Type::EnumFromOption(_) => ("enum".to_string(), None),
        Type::ProviderRef(_)
        | Type::Domain(_)
        | Type::Entity(_)
        | Type::SlotId { .. }
        | Type::AssetKind(_) => ("string".to_string(), None),
        // dsl 0.3.0 §6: an engine-declared narrative-time anchor's wire label
        // matches the state-decl `type:` form. Never author-writable (D11);
        // only reachable here via a folded plugin capability anchor path.
        Type::NarrativeTime => ("narrativeTime".to_string(), None),
    }
}

/// Manifest literal -> JSON, preserving explicit int/double types.
pub(crate) fn literal_json(l: &Literal) -> serde_json::Value {
    match l {
        Literal::Bool(b) => serde_json::Value::Bool(*b),
        Literal::Int(n) => serde_json::Value::from(*n),
        Literal::Double(n) => serde_json::Value::from(*n),
        Literal::Str(s) => serde_json::Value::String(s.clone()),
        Literal::List(xs) => serde_json::Value::Array(xs.iter().map(literal_json).collect()),
        Literal::Map(m) => serde_json::Value::Object(
            m.iter()
                .map(|(k, v)| (k.clone(), literal_json(v)))
                .collect(),
        ),
    }
}
