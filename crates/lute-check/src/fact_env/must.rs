//! The path-sensitive must sets (§4) by guard slot, and where each fact is established.

use std::collections::BTreeMap;
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use lute_core_span::Span;

use crate::fact_env::{GroundFact, MustClosure};

/// Where a guaranteed fact is established — what the `W-FACT-GUARANTEED`
/// message names (§5: "asserted on every route to here
/// (scenes/archive.lute:21)").
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Provenance {
    /// An `::assert` site that every route to the slot passes.
    Assert { path: PathBuf, line: u32 },
    /// An enclosing guard whose positive `holds(F)` conjunct makes `F` true
    /// throughout its region (§4, D-D).
    Guard { path: PathBuf, line: u32 },
    /// A `facts:` seed that no document can retract or displace.
    Seed,
    /// A derived fact whose rule body holds over guaranteed facts, carrying
    /// the provenance of the first fact that supports it.
    Derived(Box<Provenance>),
}

impl fmt::Display for Provenance {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Provenance::Assert { path, line } | Provenance::Guard { path, line } => {
                write!(f, "{}:{line}", path.display())
            }
            Provenance::Seed => f.write_str("`facts:` seed"),
            Provenance::Derived(inner) => inner.fmt(f),
        }
    }
}

/// One fact of a slot's must set, with its provenance.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct MustFact {
    pub fact: GroundFact,
    pub provenance: Provenance,
}

/// The path-sensitive must sets (§4), keyed by slot identity: the document
/// path and the guard slot's byte range. A slot with no entry — a beat's
/// `on` with no `when`, a gate judged at a raise — has the baseline: the
/// facts that hold at every point of every run (the root's stable seeds and
/// their derived closure), or none before [`MustMap::set_baseline`].
#[derive(Clone, Debug, Default)]
pub struct MustMap {
    slots: BTreeMap<PathBuf, BTreeMap<(usize, usize), Arc<SlotFacts>>>,
    baseline: Option<Arc<SlotFacts>>,
}

/// One slot's must set, assembled when first read: the facts it shares with
/// other slots, its own, and their derived closure.
#[derive(Debug)]
struct SlotFacts {
    /// Facts shared with other slots (fact-sorted); an `own` fact overrides
    /// the shared one's provenance.
    shared: Option<Arc<Vec<MustFact>>>,
    /// The slot's own facts, fact-sorted.
    own: Vec<MustFact>,
    closure: Option<Arc<MustClosure>>,
    /// The whole set, filled on the first read.
    full: OnceLock<Arc<Vec<MustFact>>>,
}

impl SlotFacts {
    fn facts(&self) -> &[MustFact] {
        if self.shared.is_none() && self.closure.is_none() {
            return &self.own;
        }
        self.full
            .get_or_init(|| {
                let mut all = match &self.shared {
                    Some(shared) => merge_facts(shared, &self.own),
                    None => self.own.clone(),
                };
                if let Some(closure) = &self.closure {
                    let derived = closure.derived(&all);
                    all.extend(derived.iter().cloned());
                }
                Arc::new(all)
            })
            .as_slice()
    }
}

/// Two fact-sorted must sets as one; a fact in both keeps `over`'s entry.
fn merge_facts(under: &[MustFact], over: &[MustFact]) -> Vec<MustFact> {
    let mut out = Vec::with_capacity(under.len() + over.len());
    let (mut u, mut o) = (under.iter().peekable(), over.iter().peekable());
    loop {
        let next = match (u.peek(), o.peek()) {
            (None, None) => return out,
            (Some(_), None) => u.next(),
            (None, Some(_)) => o.next(),
            (Some(a), Some(b)) => match a.fact.cmp(&b.fact) {
                std::cmp::Ordering::Less => u.next(),
                std::cmp::Ordering::Greater => o.next(),
                std::cmp::Ordering::Equal => {
                    u.next();
                    o.next()
                }
            },
        };
        out.extend(next.cloned());
    }
}

impl MustMap {
    /// HW27-11: the must set of a slot with no entry — `seeds` (fact-sorted,
    /// holding at every point of every run) and the facts `closure` derives
    /// over them, assembled when first read.
    pub fn set_baseline(&mut self, seeds: &Arc<Vec<MustFact>>, closure: &Arc<MustClosure>) {
        self.baseline = Some(Arc::new(SlotFacts {
            shared: Some(Arc::clone(seeds)),
            own: Vec::new(),
            closure: Some(Arc::clone(closure)),
            full: OnceLock::new(),
        }));
    }

    /// Record the facts guaranteed at the slot `span` of document `path`
    /// (appending to anything already recorded there).
    pub fn insert(&mut self, path: &Path, span: Span, facts: impl IntoIterator<Item = MustFact>) {
        self.put(
            path,
            span,
            SlotFacts {
                shared: None,
                own: facts.into_iter().collect(),
                closure: None,
                full: OnceLock::new(),
            },
        );
    }

    /// Record the must set `shared` ∪ `own` at the slot (both fact-sorted;
    /// an `own` fact overrides a shared one's provenance). It is assembled,
    /// with the facts `closure` derives over it, when the slot is first read
    /// — a slot nothing reads never computes them (T2-1).
    pub fn insert_closed(
        &mut self,
        path: &Path,
        span: Span,
        shared: &Arc<Vec<MustFact>>,
        own: Vec<MustFact>,
        closure: &Arc<MustClosure>,
    ) {
        self.put(
            path,
            span,
            SlotFacts {
                shared: Some(Arc::clone(shared)),
                own,
                closure: Some(Arc::clone(closure)),
                full: OnceLock::new(),
            },
        );
    }

    fn put(&mut self, path: &Path, span: Span, new: SlotFacts) {
        match self
            .slots
            .entry(path.to_path_buf())
            .or_default()
            .entry((span.byte_start, span.byte_end))
        {
            std::collections::btree_map::Entry::Vacant(v) => {
                v.insert(Arc::new(new));
            }
            std::collections::btree_map::Entry::Occupied(mut o) => {
                let mut all = o.get().facts().to_vec();
                all.extend_from_slice(new.facts());
                o.insert(Arc::new(SlotFacts {
                    shared: None,
                    own: all,
                    closure: None,
                    full: OnceLock::new(),
                }));
            }
        }
    }

    /// The facts guaranteed at the slot `span` of document `path`.
    pub fn at(&self, path: &Path, span: Span) -> &[MustFact] {
        self.slots
            .get(path)
            .and_then(|slots| slots.get(&(span.byte_start, span.byte_end)))
            .or(self.baseline.as_ref())
            .map_or(&[], |slot| slot.facts())
    }
}
