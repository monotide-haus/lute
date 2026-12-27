//! The relational vocabulary of a whole project root (`RootVocab`) and its member universes.

use std::collections::{BTreeMap, BTreeSet};

use lute_manifest::fact::{FactPattern, FactTerm};
use lute_manifest::relations::{KindShape, RelationDecl};
use lute_manifest::snapshot::Domain;
use lute_syntax::datalog::Rule;

use crate::ProjectDoc;
use crate::fact_env::GroundFact;
#[cfg(doc)]
use crate::fact_env::MaySet;
use crate::rel_schema::RelVocab;

/// One argument's (or one rule-body predicate's) member set: closed and
/// enumerable, or open — the engine may mint members (`open:` kinds, open
/// plugin/core domains).
pub(crate) enum Universe<'v> {
    Closed(Vec<&'v str>),
    Open,
}

/// The relational vocabulary of a whole project root, unioned over every
/// document's merged [`RelVocab`] (§3 reads "every seed", "every rule"
/// project-wide). Documents of one root normally fold the same imported
/// schema; where two documents disagree on a relation's declaration the
/// relation is treated as unbounded, and entity kinds / enums union their
/// members — both only ever enlarge `May`, which keeps an *impossible*
/// verdict sound.
#[derive(Clone, Debug, Default)]
pub struct RootVocab {
    pub(crate) relations: BTreeMap<String, RelationDecl>,
    conflicting: BTreeSet<String>,
    kinds: BTreeMap<String, KindShape>,
    /// The members of each `kinds` entry listing members, as a set: a
    /// document's members are merged in O(1) each, in first-seen order.
    kind_members: BTreeMap<String, std::collections::HashSet<String>>,
    enums: BTreeMap<String, BTreeSet<String>>,
    /// Plugin/core/project domains (`Env::domains`): `None` = open.
    domains: BTreeMap<String, Option<BTreeSet<String>>>,
    pub(crate) seeds: BTreeSet<GroundFact>,
    pub(crate) rules: Vec<Rule>,
    rule_texts: BTreeSet<String>,
    /// seven F3 (dsl 0.23.1): some document of the root has a frontmatter
    /// that does not parse, so its `uses:` vocabulary, seeds, rules — and
    /// whether its asserts ever run — are unknown. [`MaySet::build`] then
    /// reads every relation as unbounded, so no fact is impossible, as
    /// connectivity already declines to call a `visited()` key unknown.
    pub(crate) incomplete: bool,
    /// dsl 0.24 T3-6: relations heading a rule that failed to parse — their
    /// derivation is unknown, so they are unbounded (no verdict cascades).
    /// Also each relation the body of a template asserts when a `<beat
    /// use>` of it was refused (a bad argument): that use is not expanded,
    /// so what it would have asserted is unknown.
    unparsed_heads: BTreeSet<String>,
    /// dsl 0.27.0 §4: the directives declaring fact effects, by tag
    /// ([`RelVocab::effect_directives`], unioned).
    effect_directives: BTreeMap<String, lute_manifest::schema::DirectiveDecl>,
    /// 0.55.0 §6.3: the `reserved:` scene and quest relations no bridge answer
    /// of the root can write ([`RootVocab::note_bridge_calls`]).
    unanswerable: BTreeSet<String>,
    /// The relations content writes itself
    /// ([`crate::fact_must::content_written`]).
    pub(crate) content_written: BTreeSet<String>,
}

thread_local! {
    /// Members [`RootVocab::add`] has merged into a kind another document
    /// already listed, each one lookup.
    static ROOT_MEMBER_PROBES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// How many members this thread's [`RootVocab::add`] calls merged into an
/// already-listed kind: a test bounds the merge's work with it.
#[doc(hidden)]
pub fn root_member_probe_count() -> usize {
    ROOT_MEMBER_PROBES.with(std::cell::Cell::get)
}

impl RootVocab {
    /// Fold one document's merged vocabulary and domain catalog in.
    pub fn add(&mut self, vocab: &RelVocab, domains: &BTreeMap<String, Domain>) {
        for (name, decl) in &vocab.relations {
            match self.relations.get(name) {
                None => {
                    self.relations.insert(name.clone(), decl.clone());
                }
                Some(existing) if existing != decl => {
                    self.conflicting.insert(name.clone());
                }
                Some(_) => {}
            }
        }
        for (name, kind) in &vocab.kinds {
            let merged = match (self.kinds.remove(name), &kind.shape) {
                (None, shape) => {
                    if let KindShape::Members(a) = shape {
                        self.kind_members
                            .insert(name.clone(), a.iter().cloned().collect());
                    }
                    shape.clone()
                }
                (Some(KindShape::Members(mut a)), KindShape::Members(b)) => {
                    let seen = self
                        .kind_members
                        .entry(name.clone())
                        .or_insert_with(|| a.iter().cloned().collect());
                    ROOT_MEMBER_PROBES.with(|n| n.set(n.get() + b.len()));
                    for m in b {
                        if !seen.contains(m) {
                            seen.insert(m.clone());
                            a.push(m.clone());
                        }
                    }
                    KindShape::Members(a)
                }
                (Some(_), _) => {
                    self.kind_members.remove(name);
                    KindShape::Open
                }
            };
            self.kinds.insert(name.clone(), merged);
        }
        for (name, members) in &vocab.enums {
            self.enums
                .entry(name.clone())
                .or_default()
                .extend(members.iter().cloned());
        }
        for (name, dom) in domains {
            let slot = self
                .domains
                .entry(name.clone())
                .or_insert_with(|| Some(BTreeSet::new()));
            if dom.open {
                *slot = None;
            } else if let Some(set) = slot {
                set.extend(dom.members.iter().cloned());
            }
        }
        for seed in &vocab.facts {
            if let Some(fact) = GroundFact::from_pattern(&seed.fact) {
                self.seeds.insert(fact);
            }
        }
        for rule in &vocab.rules {
            if self.rule_texts.insert(rule.raw.trim().to_string()) {
                self.rules.push(rule.rule.clone());
            }
        }
        self.unparsed_heads
            .extend(vocab.unparsed_heads.iter().cloned());
        for (tag, decl) in &vocab.effect_directives {
            self.effect_directives
                .entry(tag.clone())
                .or_insert_with(|| decl.clone());
        }
    }

    /// dsl 0.27.0 §4: the root's directives declaring fact effects — what
    /// resolves a call to the facts it writes
    /// ([`crate::directive_facts::lookup`]).
    pub fn effect_directives(&self) -> &crate::directive_facts::EffectDirectives {
        &self.effect_directives
    }

    /// seven F3 (dsl 0.23.1): mark the root incomplete when any of `docs`
    /// has a frontmatter that does not parse (`E-META-PARSE` —
    /// [`crate::meta::frontmatter_parses`]). An `::assert` whose pattern does
    /// not parse writes a fact nothing can know: the relation it names is
    /// unbounded. And a `<beat use>` refused at its use is not expanded:
    /// every relation its template's body asserts is unbounded — the
    /// template it names, or the one a misspelt name stands for. Nothing
    /// reading such a relation is called impossible for want of the dropped
    /// [`MaySet::build`]. Call after every document's vocabulary is folded in.
    pub fn note_documents(&mut self, docs: &[ProjectDoc<'_>]) {
        self.note_bridge_calls(docs);
        self.content_written
            .extend(crate::fact_must::content_written(docs));
        self.incomplete |= docs.iter().any(|item| item.meta.yaml().is_none());
        fn body_asserts(d: &lute_syntax::ast::Document) -> Vec<&lute_syntax::ast::Assert> {
            let mut asserts = Vec::new();
            let bodies = d
                .sections
                .iter()
                .map(|s| &s.body)
                .chain(d.quests.iter().map(|q| &q.body))
                .chain(d.entries.iter().map(|e| &e.body))
                .chain(d.beats.iter().map(|b| &b.body));
            for body in bodies {
                crate::connectivity::collect_asserts(body, &mut asserts);
            }
            asserts
        }
        for item in docs {
            let d = item.doc;
            self.unparsed_heads.extend(
                body_asserts(d)
                    .iter()
                    .filter(|a| a.pattern.relation.is_empty())
                    .map(|a| {
                        a.raw
                            .trim_start()
                            .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                            .next()
                            .unwrap_or_default()
                            .to_string()
                    })
                    .filter(|name| !name.is_empty()),
            );
        }
        let refused: BTreeSet<&str> = docs
            .iter()
            .flat_map(|item| &item.doc.beats)
            .filter_map(|b| b.template.as_ref().filter(|t| t.failed))
            .map(|t| t.name.as_str())
            .collect();
        if refused.is_empty() {
            return;
        }
        let components: Vec<(String, &lute_syntax::ast::Document)> = docs
            .iter()
            .filter_map(|item| {
                let name = item.meta.component.clone()?;
                Some((name, item.doc))
            })
            .collect();
        let names = || components.iter().map(|(n, _)| n.as_str());
        let meant: BTreeSet<&str> = refused
            .iter()
            .filter_map(|r| {
                names()
                    .find(|n| n == r)
                    .or_else(|| lute_manifest::suggest::nearest(r, names(), 2))
            })
            .collect();
        for (name, d) in &components {
            if meant.contains(name.as_str()) {
                self.unparsed_heads
                    .extend(body_asserts(d).iter().map(|a| a.pattern.relation.clone()));
            }
        }
    }

    /// The ground facts an asserted `pattern` may produce: the one it names,
    /// or — for an `occasion.target` argument (dsl 0.28.0 §3) — one per
    /// member the argument's domain admits, the same member at every
    /// `occasion.target` position. The member the write runs for is checked
    /// against that domain at the write, so this covers every member of the
    /// bound kind. Empty for a wildcard or `@param` pattern, and for an
    /// `occasion.target` over an undeclared relation or an open domain (the
    /// relation is then unbounded anyway).
    pub fn asserted_facts(&self, pattern: &FactPattern) -> Vec<GroundFact> {
        let targets: Vec<usize> = pattern
            .args
            .iter()
            .enumerate()
            .filter(|(_, a)| a.term == FactTerm::Target)
            .map(|(i, _)| i)
            .collect();
        let Some(&first) = targets.first() else {
            return GroundFact::from_pattern(pattern).into_iter().collect();
        };
        let Some(decl) = self.relations.get(&pattern.relation) else {
            return Vec::new();
        };
        let closed = |i: usize| match decl.args.get(i).map(|a| self.universe(a)) {
            Some(Universe::Closed(m)) => Some(m),
            _ => None,
        };
        let Some(members) = closed(first) else {
            return Vec::new();
        };
        let others: Option<Vec<Vec<&str>>> = targets[1..].iter().map(|&i| closed(i)).collect();
        let Some(others) = others else {
            return Vec::new();
        };
        members
            .into_iter()
            .filter(|m| others.iter().all(|o| o.contains(m)))
            .filter_map(|m| {
                GroundFact::from_pattern(&crate::target_writes::instantiate_pattern(pattern, m))
            })
            .collect()
    }

    /// The member universe a domain / predicate name denotes. `bool` is the
    /// two literals; an unresolvable name (already `E-RELATION-DOMAIN`) is
    /// open — never a basis for an impossibility claim.
    pub(crate) fn universe(&self, name: &str) -> Universe<'_> {
        const BOOLS: [&str; 2] = ["true", "false"];
        if name == "bool" {
            return Universe::Closed(BOOLS.to_vec());
        }
        if let Some(kind) = self.kinds.get(name) {
            return match kind {
                KindShape::Members(m) => Universe::Closed(m.iter().map(String::as_str).collect()),
                KindShape::Open | KindShape::Invalid => Universe::Open,
            };
        }
        if let Some(members) = self.enums.get(name) {
            return Universe::Closed(members.iter().map(String::as_str).collect());
        }
        match self.domains.get(name) {
            Some(Some(members)) => Universe::Closed(members.iter().map(String::as_str).collect()),
            _ => Universe::Open,
        }
    }

    /// 0.55.0 §6.3: a `reserved:` relation of `tier: scene` or `tier: quest`
    /// is engine-filled only where a bridge answer may write it, so without
    /// such a call in `docs` its facts are those of its seeds and effects.
    fn note_bridge_calls(&mut self, docs: &[ProjectDoc<'_>]) {
        let (scene, quest) = crate::directive_facts::bridge_written_tiers(docs);
        self.unanswerable = self
            .relations
            .iter()
            .filter(|(_, decl)| {
                decl.reserved
                    && match decl.tier.as_deref() {
                        Some("scene") => !scene,
                        Some("quest") => !quest,
                        _ => false,
                    }
            })
            .map(|(name, _)| name.clone())
            .collect();
    }

    /// §2/§3: a relation whose universe is "anything" — `reserved: true`
    /// (the engine populates any fact of it), any argument over an open
    /// domain, or a declaration two documents disagree on.
    pub(crate) fn is_unbounded(&self, name: &str, decl: &RelationDecl) -> bool {
        (decl.reserved && !self.unanswerable.contains(name))
            || self.unparsed_heads.contains(name)
            || self.conflicting.contains(name)
            || decl
                .args
                .iter()
                .any(|a| matches!(self.universe(a), Universe::Open))
    }

    /// dsl 0.23.0 §10: the declared relations nothing can produce at all —
    /// not reserved, no seed, no rule deriving them, and none of `asserted`
    /// (every relation some `::assert` anywhere in the root writes).
    pub(crate) fn unproduced(&self, asserted: &BTreeSet<String>) -> BTreeSet<String> {
        self.relations
            .iter()
            .filter(|(name, decl)| {
                !decl.reserved
                    && !self.unparsed_heads.contains(*name)
                    && !asserted.contains(*name)
                    && !self.seeds.iter().any(|s| &s.relation == *name)
                    && !self.rules.iter().any(|r| &r.head.relation == *name)
            })
            .map(|(name, _)| name.clone())
            .collect()
    }

    /// A rule-body predicate name that denotes a member set (entity kind,
    /// enum, or domain) rather than a relation.
    pub(crate) fn is_predicate(&self, name: &str) -> bool {
        self.kinds.contains_key(name)
            || self.enums.contains_key(name)
            || self.domains.contains_key(name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vocab(kind: &str, members: &[String]) -> RelVocab {
        let mut v = RelVocab::default();
        v.kinds.insert(
            kind.to_string(),
            lute_manifest::relations::EntityKindDecl {
                shape: KindShape::Members(members.to_vec()),
                subset_of: None,
                labels: BTreeMap::new(),
            },
        );
        v
    }

    fn members(root: &RootVocab, kind: &str) -> Vec<String> {
        match &root.kinds[kind] {
            KindShape::Members(m) => m.clone(),
            other => panic!("{other:?}"),
        }
    }

    /// A kind's members union in first-seen order: a document's own
    /// repeats kept, a later document's repeats and known members dropped.
    #[test]
    fn kind_members_union_in_first_seen_order() {
        let s = |v: &[&str]| v.iter().map(ToString::to_string).collect::<Vec<_>>();
        let mut root = RootVocab::default();
        let none = BTreeMap::new();
        root.add(&vocab("npc", &s(&["b", "a", "b"])), &none);
        root.add(&vocab("npc", &s(&["c", "a", "d", "c"])), &none);
        root.add(&vocab("npc", &s(&["d", "e"])), &none);
        assert_eq!(members(&root, "npc"), s(&["b", "a", "b", "c", "d", "e"]));
    }

    /// #191: 100 documents seeing one 10 000-member kind merge it in one
    /// lookup per member per document, not a scan of the members so far.
    #[test]
    fn a_large_kind_merges_linearly_across_documents() {
        const DOCS: usize = 100;
        const MEMBERS: usize = 10_000;
        let all: Vec<String> = (0..MEMBERS).map(|i| format!("m{i:05}")).collect();
        let none = BTreeMap::new();
        let mut root = RootVocab::default();
        let before = root_member_probe_count();
        for d in 0..DOCS {
            // Each document lists the kind rotated, so every one brings
            // members in a new order.
            let mut own = all.clone();
            own.rotate_left(d * 37 % MEMBERS);
            root.add(&vocab("npc", &own), &none);
        }
        let probes = root_member_probe_count() - before;
        assert!(
            probes <= DOCS * MEMBERS,
            "{probes} member comparisons for {DOCS} documents of {MEMBERS} members"
        );
        assert_eq!(members(&root, "npc"), all, "the first document's order");
    }
}
