//! dsl 0.3.0 §5: a relation with `key:` holds one fact per key, so two
//! `facts:` seeds that agree on the key arguments and differ elsewhere
//! contradict each other ([`E_FACT_KEY_CONFLICT`]). [`SeedKeys`] is the one
//! comparison: over a document's own seeds (`rel_schema`), over a whole
//! project's ([`check_project_seed_keys`]) and in the project index build.

use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use lute_core_span::{Diagnostic, Span};
use lute_manifest::deps::DependencySink;
use lute_manifest::fact::FactPattern;

use crate::fact_env::GroundFact;
use crate::project_doc::ProjectDoc;
use crate::rel_schema::{diag, origin_display, RelVocab, E_FACT_KEY_CONFLICT};
use crate::FoldedEnv;

/// The first seed of each (relation, key values), each with the `T` that says
/// where it is written.
#[derive(Debug)]
pub struct SeedKeys<T>(BTreeMap<(String, Vec<String>), (Vec<String>, T)>);

impl<T> Default for SeedKeys<T> {
    fn default() -> Self {
        Self(BTreeMap::new())
    }
}

impl<T> SeedKeys<T> {
    /// Add a seed of `relation`, whose `key:` names the argument positions
    /// `key`: the arguments and `T` of an earlier seed on the same key that
    /// differs from it. A relation without `key:` never conflicts.
    pub fn add(
        &mut self,
        relation: &str,
        key: &[usize],
        args: &[String],
        at: T,
    ) -> Option<(&[String], &T)> {
        if key.is_empty() {
            return None;
        }
        // `None`: an index outside the arity, already `E-RELATION-DOMAIN`.
        let values = key
            .iter()
            .map(|&i| args.get(i).cloned())
            .collect::<Option<Vec<_>>>()?;
        match self.0.entry((relation.to_string(), values)) {
            Entry::Vacant(slot) => {
                slot.insert((args.to_vec(), at));
                None
            }
            Entry::Occupied(slot) => {
                let (first, at) = slot.into_mut();
                (first.as_slice() != args).then_some((first.as_slice(), &*at))
            }
        }
    }
}

/// What [`E_FACT_KEY_CONFLICT`] says of the seed `later` against the earlier
/// seed `first` of `relation`. `later_in` and `first_in` name the file of a
/// seed that is not written where the message is reported.
pub fn key_conflict_message(
    relation: &str,
    key: &[usize],
    later: &[String],
    later_in: Option<&str>,
    first: &[String],
    first_in: Option<&str>,
) -> String {
    let values: Vec<&str> = key
        .iter()
        .filter_map(|&i| later.get(i))
        .map(String::as_str)
        .collect();
    let home = |file: Option<&str>| file.map(|f| format!(" in `{f}`")).unwrap_or_default();
    format!(
        "seed fact `{relation}({})`{} has the same `key:` ({}) as the earlier seed \
         `{relation}({})`{}, and relation `{relation}` holds one fact per key; remove one of \
         the two seeds (dsl 0.3.0 §5)",
        later.join(", "),
        home(later_in),
        values.join(", "),
        first.join(", "),
        home(first_in),
    )
}

/// The `key:` positions and ground atom of the seed `pattern`, when its
/// relation declares a key.
pub(crate) fn keyed_seed(
    vocab: &RelVocab,
    pattern: &FactPattern,
) -> Option<(Vec<usize>, GroundFact)> {
    let decl = vocab.relations.get(&pattern.relation)?;
    if decl.key.is_empty() {
        return None;
    }
    // A negative index is already `E-RELATION-DOMAIN`.
    let key = decl
        .key
        .iter()
        .map(|&i| usize::try_from(i).ok())
        .collect::<Option<Vec<_>>>()?;
    Some((key, GroundFact::from_pattern(pattern)?))
}

/// [`E_FACT_KEY_CONFLICT`] across the documents of a project, in the
/// documents' order with each one's imported seeds before its own, reported
/// where the later seed is written. A pair that one document seeds both of is
/// that document's own report. A component's seeds reach no artifact, so they
/// meet no other document's.
pub fn check_project_seed_keys(
    docs: &[ProjectDoc<'_>],
    foldeds: &[&FoldedEnv],
) -> Vec<(PathBuf, Diagnostic)> {
    // Each seed of a `key:` relation with where it is written, and what each
    // vocabulary seeds. Documents sharing a vocabulary seed the same facts.
    let mut seeds: Vec<(GroundFact, Vec<usize>, &Path, Span)> = Vec::new();
    let mut vocabs: Vec<BTreeSet<GroundFact>> = Vec::new();
    let mut seen = BTreeSet::new();
    for (item, folded) in docs.iter().zip(foldeds) {
        let vocab = &folded.env.rel_vocab;
        if item.meta.component.is_some() || !seen.insert(Arc::as_ptr(vocab)) {
            continue;
        }
        let mut own = BTreeSet::new();
        for f in &vocab.facts {
            let Some((key, fact)) = keyed_seed(vocab, &f.fact) else {
                continue;
            };
            let (file, span) = vocab
                .origins
                .facts
                .get(&f.raw)
                .map_or((item.path, f.span), |o| (o.file.as_path(), o.span));
            own.insert(fact.clone());
            seeds.push((fact, key, file, span));
        }
        vocabs.push(own);
    }

    let mut keyed = SeedKeys::default();
    // A schema's seed is met once per document importing it.
    let mut written = BTreeSet::new();
    let mut out = Vec::new();
    for (fact, key, file, span) in &seeds {
        if !written.insert((*file, span.byte_start)) {
            continue;
        }
        let Some((first, first_file)) = keyed.add(&fact.relation, key, &fact.args, *file) else {
            continue;
        };
        let earlier = GroundFact {
            relation: fact.relation.clone(),
            args: first.to_vec(),
        };
        if vocabs
            .iter()
            .any(|own| own.contains(fact) && own.contains(&earlier))
        {
            continue;
        }
        let first_in = origin_display(first_file, DependencySink::none());
        let message = key_conflict_message(
            &fact.relation,
            key,
            &fact.args,
            None,
            first,
            Some(&first_in),
        );
        out.push((
            file.to_path_buf(),
            diag(E_FACT_KEY_CONFLICT, message, *span),
        ));
    }
    out
}
