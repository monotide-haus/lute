//! `lute scenario knowledge [--node <node>]` (dsl 0.23.0 §1, 0.24.0
//! T3-1): the knowledge map of a project. For every fact-guarded condition —
//! one that queries a relation (`holds(…)`, `count(…)`, `countDistinct(…)`,
//! `validAt(…)`) — in every guard slot (scene and bundle beat `when`, entry
//! `when`, quest `start`/`fail`, objective `done`/`visibleWhen`/`by`/`until`, reward
//! `when`, `<on when>`, line `when=`, `<choice when>`, `<when>` arm tests,
//! `::jump{when}`, `::set{when}`),
//! grouped by document: the relations it reads, and for each relation who
//! makes it true — the documents that `::assert` it, the seed facts, the
//! engine (a `reserved` relation), or the rules that derive it, traced
//! through each rule's premises to their own producers. A derived atom's
//! rules are printed once per report and referenced after that.
//!
//! A negated premise (`not X` in a rule, `!holds(X)` in a guard) is read as
//! a premise that holds until something defeats it: it names the facts that
//! can defeat it and who produces them, or says it cannot be defeated.
//! Constants the rule's positive premises force (over the may set) are
//! propagated into it, so `alibied(S) :- sawAt(W, S, …), not liar(W)` under
//! `S = tobias` reads `not liar(hollis)` when only Hollis saw Tobias.
//!
//! Read-only, over the same per-root document collection `lute scenario`
//! and whole-project `check` use; documents need not check clean.

mod defeat;
mod derivation;
mod guards;
mod json_view;
mod pattern;
mod producers;
mod text_view;

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use lute_check::{MaySet, RelVocab};

use crate::{ByRoot, DocGroup};
use guards::{Guarded, guarded};
use producers::{Asserters, asserters, vocab};

pub(crate) use derivation::{DerivedFact, derived};
pub(crate) use json_view::json;
pub(crate) use producers::{
    component_asserts, components, condition_atoms, relation_producers, reward_site, site_label,
};
pub(crate) use text_view::run_text;

fn rel_path(root: &Path, p: &Path) -> String {
    p.strip_prefix(root).unwrap_or(p).display().to_string()
}

/// One root's view: its fact-guarded elements, vocabulary, asserting sites
/// and may set.
pub(crate) struct RootKnowledge {
    root: PathBuf,
    elements: Vec<Guarded>,
    vocab: RelVocab,
    asserted: Asserters,
    /// Every ground fact that may hold at some point of some run — built as
    /// whole-project `check` builds it, with every assert site counted live (this
    /// view does not run reachability).
    may: MaySet,
    /// The root vocabulary `may` was built over: what a rule's positive
    /// premises range over ([`MaySet::atom_rows`](lute_check::fact_env::MaySet::atom_rows), entity kinds included).
    root_vocab: lute_check::RootVocab,
}

/// The root's may set (`compute_conn_fixpoint`'s construction) and the
/// root vocabulary it was built over.
fn may_set(
    group: &DocGroup,
    docs: &[lute_check::ProjectDoc<'_>],
) -> (MaySet, lute_check::RootVocab) {
    let mut vocab = lute_check::RootVocab::default();
    for (_, _, folded) in group {
        vocab.add(&folded.env.rel_vocab, &folded.env.domains);
    }
    vocab.note_documents(docs);
    let stable = lute_check::stable_seeds(docs, &vocab);
    let none = BTreeSet::new();
    let facts = lute_check::connectivity::live_assert_sites(
        docs,
        &BTreeMap::new(),
        &none,
        &none,
        vocab.effect_directives(),
    )
    .into_iter()
    .flat_map(|(_, p)| vocab.asserted_facts(&p));
    (MaySet::build(&vocab, facts, &stable), vocab)
}

/// The `--node` selection over every root's elements; `Err` names the miss.
fn select<'a>(
    roots: &'a [RootKnowledge],
    node: Option<&str>,
) -> Result<Vec<(&'a RootKnowledge, Vec<&'a Guarded>)>, String> {
    let picked: Vec<_> = roots
        .iter()
        .map(|k| {
            let chosen = k
                .elements
                .iter()
                .filter(|g| node.is_none_or(|n| g.handles.iter().any(|h| h == n)))
                .collect::<Vec<_>>();
            (k, chosen)
        })
        .collect();
    if let Some(n) = node
        && picked.iter().all(|(_, chosen)| chosen.is_empty())
    {
        let handles: BTreeSet<&str> = roots
            .iter()
            .flat_map(|k| {
                k.elements
                    .iter()
                    .flat_map(|g| g.handles.iter().map(String::as_str))
            })
            .collect();
        let hint = lute_manifest::suggest::nearest(n, handles.iter().copied(), 3)
            .map_or_default(|s| format!(" — did you mean `{s}`?"));
        return Err(format!(
            "`--node {n}` names no fact-guarded condition (a scene, bundle beat, entry, \
                 `quest:<id>`, `<quest>.<objective>` or `<scene>#<branch>.<choice>`){hint}"
        ));
    }
    Ok(picked)
}

pub(crate) fn collect(by_root: &ByRoot) -> Vec<RootKnowledge> {
    by_root
        .iter()
        .map(|(root, group)| {
            let docs = lute_model::project_docs(group);
            let (may, root_vocab) = may_set(group, &docs);
            RootKnowledge {
                root: root.clone(),
                elements: guarded(root, group, &docs),
                vocab: vocab(group),
                asserted: asserters(root, group),
                may,
                root_vocab,
            }
        })
        .collect()
}
