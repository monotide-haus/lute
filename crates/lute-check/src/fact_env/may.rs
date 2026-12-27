//! The project-wide may set (§3): its fixpoint and the queries it answers.

use std::collections::{BTreeMap, BTreeSet};

use lute_syntax::datalog::{BodyLiteral, Rule, RuleAtom, RuleTerm};

use super::binding::{guard_is_dead, term_value, unify};
use super::query::tally;
use super::vocab::Universe;
use crate::fact_env::{
    GroundFact, MustFact, Provenance, QueryPattern, RootVocab, bind_equalities, derive_guaranteed,
};

/// The project-wide may set (§3).
#[derive(Clone, Debug, Default)]
pub struct MaySet {
    /// Declared relations' argument universes (`None` = open) — a query over
    /// any other relation, with the wrong arity, or naming a non-member of a
    /// closed argument domain is `E-RELATION-UNKNOWN`/`E-RELATION-ARITY`/
    /// `E-FACT-DOMAIN`'s problem and is never decided here (no cascade).
    signature: BTreeMap<String, Vec<Option<BTreeSet<String>>>>,
    facts: BTreeMap<String, BTreeSet<Vec<String>>>,
    unbounded: BTreeSet<String>,
    /// [`RootVocab::content_written`].
    content_written: BTreeSet<String>,
    /// dsl 0.23.0 §9: the facts that hold at every point of every run
    /// (`crate::fact_must::stable_seeds`, closed under the rules whose every
    /// premise is stable — dsl 0.23.1) — a negated rule atom over one of
    /// them is false, so the clause instance never fires.
    stable: BTreeSet<GroundFact>,
    /// Each derived fact a stable fact defeats, with the first stable fact
    /// a negated premise of one of its clauses denies — why an impossible
    /// derived fact is impossible (`opp(crane)`: `alibi(crane)` is stable).
    defeats: BTreeMap<GroundFact, GroundFact>,
    /// The stable seeds `build` started from — [`Self::widened`]'s stable
    /// set: the rule closure over them read a relation nothing produces yet
    /// as never holding, which `--wip` no longer assumes.
    stable_seeds: BTreeSet<GroundFact>,
}

/// One rule application's result: concrete head tuples, or "the head may be
/// anything" (a body over an unbounded relation / open predicate, or a head
/// variable no positive atom binds).
enum Derived {
    Tuples(Vec<Vec<String>>),
    Unbounded,
}

impl MaySet {
    /// §3's least fixpoint over `vocab`'s seeds and rules plus `asserts` — the
    /// facts of every live assert site in the root. `stable` are the facts
    /// that hold throughout every run (dsl 0.23.0 §9); the set closes them
    /// under the rules that prove a fact from stable facts alone (a negated
    /// premise outside `May`, [`derive_guaranteed`]) and rebuilds until that
    /// closure stops growing (dsl 0.23.1: `not alibi(crane)` with `alibi`
    /// derived from seeds nothing removes never holds either).
    pub fn build(
        vocab: &RootVocab,
        asserts: impl IntoIterator<Item = GroundFact>,
        stable: &BTreeSet<GroundFact>,
    ) -> Self {
        let asserts: Vec<GroundFact> = asserts.into_iter().collect();
        let mut closure = stable.clone();
        loop {
            let mut may = Self::build_once(vocab, &asserts, &closure);
            let base: Vec<MustFact> = closure
                .iter()
                .map(|fact| MustFact {
                    fact: fact.clone(),
                    provenance: Provenance::Seed,
                })
                .collect();
            let derived = derive_guaranteed(vocab, &may, &base);
            if derived.is_empty() {
                may.stable_seeds = stable.clone();
                return may;
            }
            // Sound: every closure fact holds at every point of every run
            // over the current (sound) `May`, and a larger stable set only
            // shrinks the next `May`.
            closure.extend(derived.into_iter().map(|m| m.fact));
        }
    }

    fn build_once(
        vocab: &RootVocab,
        asserts: &[GroundFact],
        stable: &BTreeSet<GroundFact>,
    ) -> Self {
        let mut may = MaySet {
            stable: stable.clone(),
            content_written: vocab.content_written.clone(),
            ..MaySet::default()
        };
        for (name, decl) in &vocab.relations {
            let sig = decl
                .args
                .iter()
                .map(|a| match vocab.universe(a) {
                    Universe::Closed(m) => Some(m.into_iter().map(str::to_string).collect()),
                    Universe::Open => None,
                })
                .collect();
            may.signature.insert(name.clone(), sig);
            // seven F3: an incomplete root may produce any fact of any
            // relation — every relation is unbounded, nothing impossible.
            if vocab.incomplete || vocab.is_unbounded(name, decl) {
                may.unbounded.insert(name.clone());
            }
        }
        for fact in vocab.seeds.iter().chain(asserts).cloned() {
            may.insert(fact);
        }
        may.saturate(vocab);
        if !may.stable.is_empty() {
            let mut defeats = BTreeMap::new();
            for rule in &vocab.rules {
                if vocab
                    .relations
                    .get(&rule.head.relation)
                    .is_some_and(|d| d.derive)
                {
                    may.apply_rule(vocab, rule, Some(&mut defeats));
                }
            }
            defeats.retain(|head, _| !may.contains(head));
            may.defeats = defeats;
        }
        may
    }

    /// Why no fact matching `q` can hold although a rule derives its
    /// relation: the first defeated head matching `q` and the stable fact a
    /// negated premise of its clause denies.
    pub fn defeat(&self, q: &QueryPattern) -> Option<(&GroundFact, &GroundFact)> {
        self.defeats.iter().find(|(head, _)| q.matches(head))
    }

    /// The stored relations a dead verdict took as closed: those whose
    /// writing from outside could change it. `causes` are the queried
    /// relations that made it, each with whether its query held (then a fact
    /// has to come into doubt) or not (a fact has to appear); a rule is
    /// followed only through the premises that can tip it that way. A
    /// relation content writes cannot be `reserved:` and is not one.
    pub(crate) fn closed_under(
        &self,
        vocab: &crate::rel_schema::RelVocab,
        causes: &[(String, bool)],
    ) -> BTreeSet<String> {
        let mut out = BTreeSet::new();
        let mut seen = BTreeSet::new();
        // The last field: reached through a rule, not queried by the guard.
        let mut todo: Vec<(&str, bool, bool)> = causes
            .iter()
            .map(|(relation, held)| (relation.as_str(), *held, false))
            .collect();
        while let Some((name, held, premise)) = todo.pop() {
            let Some(decl) = vocab.relations.get(name) else {
                continue;
            };
            if !seen.insert((name, held)) {
                continue;
            }
            if !decl.derive {
                if !decl.reserved
                    && !self.is_unbounded(name)
                    && !self.content_written.contains(name)
                {
                    out.insert(name.to_string());
                }
                continue;
            }
            // A premise that cannot hold because a stable fact denies it: that
            // fact has to come into doubt. The caller asks this of the
            // guard's own query.
            if premise && !held {
                todo.extend(
                    self.defeats
                        .iter()
                        .filter(|(head, _)| head.relation == name)
                        .map(|(_, denied)| (denied.relation.as_str(), true, true)),
                );
            }
            for r in vocab.rules.iter().filter(|r| r.rule.head.relation == name) {
                for literal in &r.rule.body {
                    match literal {
                        BodyLiteral::Pos(a) => todo.push((&a.relation, held, true)),
                        // A negation holds while its fact cannot appear.
                        BodyLiteral::Neg(a) if held => todo.push((&a.relation, false, true)),
                        BodyLiteral::Count { atom, .. } => {
                            todo.push((&atom.relation, false, true));
                            todo.push((&atom.relation, true, true));
                        }
                        BodyLiteral::Neg(_)
                        | BodyLiteral::Guard { .. }
                        | BodyLiteral::Cmp { .. } => {}
                    }
                }
            }
        }
        out
    }

    /// HW27-10: why no fact matching `q` can hold although `rule` concludes
    /// its relation — the first positive premise of the rule (the head's
    /// arguments substituted, `_` for a variable nothing binds) that no fact
    /// of this set matches: what nothing produces (`canEnter(office) :-
    /// holding(office)` → `holding(office)`). `None` when the rule's head
    /// cannot match `q`, or no declared-relation premise starves it (a
    /// predicate or an open relation is read as satisfiable).
    pub fn starved(&self, rule: &Rule, q: &QueryPattern) -> Option<String> {
        if rule.head.relation != q.relation || rule.head.terms.len() != q.args.len() {
            return None;
        }
        let mut b: BTreeMap<&str, &str> = BTreeMap::new();
        for (t, a) in rule.head.terms.iter().zip(&q.args) {
            let Some(a) = a.as_deref() else { continue };
            match t {
                RuleTerm::Var(v) => match b.get(v.as_str()) {
                    Some(bound) if *bound != a => return None,
                    Some(_) => {}
                    None => {
                        b.insert(v.as_str(), a);
                    }
                },
                _ if term_value(t, &b) != Some(a) => return None,
                _ => {}
            }
        }
        let mut bindings = vec![b];
        for lit in &rule.body {
            let BodyLiteral::Pos(atom) = lit else {
                continue;
            };
            if !self.signature.contains_key(&atom.relation)
                || self.unbounded.contains(&atom.relation)
            {
                continue;
            }
            let rows: Vec<Vec<&str>> = self.facts.get(&atom.relation).map_or_default(|set| {
                set.iter()
                    .map(|row| row.iter().map(String::as_str).collect())
                    .collect()
            });
            let next: Vec<BTreeMap<&str, &str>> = bindings
                .iter()
                .flat_map(|b| rows.iter().filter_map(|row| unify(&atom.terms, row, b)))
                .collect();
            if next.is_empty() {
                let args: Vec<&str> = atom
                    .terms
                    .iter()
                    .map(|t| term_value(t, &bindings[0]).unwrap_or("_"))
                    .collect();
                return Some(format!("{}({})", atom.relation, args.join(", ")));
            }
            bindings = next;
        }
        None
    }

    /// The ground tuples of `relation` this set may hold — `None` for a
    /// relation it holds none of. Meaningless for an
    /// [unbounded](Self::is_unbounded) relation, which may hold anything.
    pub fn instances(&self, relation: &str) -> Option<&BTreeSet<Vec<String>>> {
        self.facts.get(relation)
    }

    /// dsl 0.23.0 §10 (whole-project `check --wip`): this set with every relation
    /// in `open` unbounded — as if content not yet written could produce any
    /// fact of it — and the rules re-run to their fixpoint. Starting from
    /// this set's facts is sound: widening only ever adds facts.
    pub fn widened(&self, vocab: &RootVocab, open: &BTreeSet<String>) -> Self {
        let mut may = self.clone();
        may.unbounded.extend(
            open.iter()
                .filter(|r| may.signature.contains_key(*r))
                .cloned(),
        );
        may.stable = self.stable_seeds.clone();
        may.defeats.clear();
        may.saturate(vocab);
        may
    }

    /// Apply the derived relations' rules until nothing changes.
    fn saturate(&mut self, vocab: &RootVocab) {
        loop {
            let mut changed = false;
            for rule in &vocab.rules {
                let head = &rule.head.relation;
                let Some(decl) = vocab.relations.get(head) else {
                    continue; // `E-DERIVE-UNDECLARED`'s problem
                };
                if !decl.derive || self.unbounded.contains(head) {
                    continue;
                }
                match self.apply_rule(vocab, rule, None) {
                    Derived::Unbounded => {
                        self.unbounded.insert(head.clone());
                        changed = true;
                    }
                    Derived::Tuples(tuples) => {
                        for args in tuples {
                            changed |= self.insert(GroundFact {
                                relation: head.clone(),
                                args,
                            });
                        }
                    }
                }
            }
            if !changed {
                return;
            }
        }
    }

    /// Insert a fact of a declared relation with the declared arity; anything
    /// else is already diagnosed and never feeds the set. `true` iff new.
    fn insert(&mut self, fact: GroundFact) -> bool {
        if self
            .signature
            .get(&fact.relation)
            .is_none_or(|sig| sig.len() != fact.args.len())
        {
            return false;
        }
        self.facts
            .entry(fact.relation)
            .or_default()
            .insert(fact.args)
    }

    /// Evaluate one clause over the current set: join the positive atoms,
    /// then filter by `=`/`!=` and drop the clause if a CEL guard decides
    /// false. A negated atom is satisfiable (§3 rule 4) unless it denies a
    /// stable fact (dsl 0.23.0 §9: `not alibi(crane, tunnel)` with the alibi
    /// a seed nothing removes) — each head so defeated is recorded in
    /// `defeats` when given. A positive atom over an unbounded relation
    /// may match anything: it is satisfiable and binds nothing, so the head
    /// is unbounded only when it needs a variable no other atom binds.
    fn apply_rule(
        &self,
        vocab: &RootVocab,
        rule: &Rule,
        mut defeats: Option<&mut BTreeMap<GroundFact, GroundFact>>,
    ) -> Derived {
        let mut bindings: Vec<BTreeMap<&str, &str>> = vec![BTreeMap::new()];
        for lit in &rule.body {
            let BodyLiteral::Pos(atom) = lit else {
                continue;
            };
            let Some(rows) = self.atom_rows(vocab, atom) else {
                continue;
            };
            let mut next = Vec::new();
            for b in &bindings {
                for row in &rows {
                    if let Some(extended) = unify(&atom.terms, row, b) {
                        next.push(extended);
                    }
                }
            }
            bindings = next;
            if bindings.is_empty() {
                return Derived::Tuples(Vec::new());
            }
        }
        for b in &mut bindings {
            bind_equalities(&rule.body, b);
        }
        for lit in &rule.body {
            match lit {
                BodyLiteral::Guard { cel, .. } if guard_is_dead(cel) => {
                    return Derived::Tuples(Vec::new());
                }
                BodyLiteral::Cmp {
                    lhs, rhs, negated, ..
                } => bindings.retain(|b| match (term_value(lhs, b), term_value(rhs, b)) {
                    (Some(l), Some(r)) => (l == r) != *negated,
                    _ => true, // unbound: never a basis for dropping a clause
                }),
                BodyLiteral::Neg(atom) if !self.stable.is_empty() => bindings.retain(|b| {
                    let Some(args) = atom
                        .terms
                        .iter()
                        .map(|t| term_value(t, b).map(str::to_string))
                        .collect::<Option<Vec<_>>>()
                    else {
                        return true; // unbound: never a basis for dropping a clause
                    };
                    let denied = GroundFact {
                        relation: atom.relation.clone(),
                        args,
                    };
                    if !self.stable.contains(&denied) {
                        return true;
                    }
                    if let Some(sink) = defeats.as_deref_mut() {
                        let head = rule
                            .head
                            .terms
                            .iter()
                            .map(|t| term_value(t, b).map(str::to_string))
                            .collect::<Option<Vec<_>>>();
                        if let Some(args) = head {
                            sink.entry(GroundFact {
                                relation: rule.head.relation.clone(),
                                args,
                            })
                            .or_insert(denied);
                        }
                    }
                    false
                }),
                _ => {}
            }
        }
        let mut out = Vec::with_capacity(bindings.len());
        for b in &bindings {
            let Some(args) = rule
                .head
                .terms
                .iter()
                .map(|t| term_value(t, b).map(str::to_string))
                .collect::<Option<Vec<_>>>()
            else {
                return Derived::Unbounded;
            };
            out.push(args);
        }
        Derived::Tuples(out)
    }

    /// The rows a positive body atom ranges over: a declared relation's `May`
    /// tuples, or a one-place domain predicate's members (`K(X)` over an
    /// entity kind / enum / domain). `None` = unbounded (an unbounded
    /// relation, an open predicate, or a name nothing declares). The one
    /// join source rule instantiation reads — `apply_rule` here and `lute
    /// scenario knowledge` (dsl 0.27.0 §2, T1-8).
    pub fn atom_rows<'s>(
        &'s self,
        vocab: &'s RootVocab,
        atom: &RuleAtom,
    ) -> Option<Vec<Vec<&'s str>>> {
        if self.signature.contains_key(&atom.relation) {
            if self.unbounded.contains(&atom.relation) {
                return None;
            }
            return Some(self.facts.get(&atom.relation).map_or_default(|set| {
                set.iter()
                    .map(|row| row.iter().map(String::as_str).collect())
                    .collect()
            }));
        }
        if atom.terms.len() != 1 {
            return None;
        }
        match vocab.universe(&atom.relation) {
            Universe::Closed(members) if vocab.is_predicate(&atom.relation) => {
                Some(members.into_iter().map(|m| vec![m]).collect())
            }
            _ => None,
        }
    }

    /// `true` iff `relation` is declared and unbounded.
    pub fn is_unbounded(&self, relation: &str) -> bool {
        self.unbounded.contains(relation)
    }

    /// `true` iff `q` names a declared relation with the declared arity and
    /// every ground argument inside its (closed) domain — the only queries
    /// this set decides.
    pub fn decides(&self, q: &QueryPattern) -> bool {
        self.signature.get(&q.relation).is_some_and(|sig| {
            sig.len() == q.args.len()
                && sig.iter().zip(&q.args).all(|(dom, arg)| match (dom, arg) {
                    (Some(members), Some(a)) => members.contains(a),
                    _ => true,
                })
        })
    }

    /// `|May ∩ q|`; `None` = unbounded (∞).
    pub fn count_matching(&self, q: &QueryPattern) -> Option<usize> {
        self.count_matching_in(q, None)
    }

    /// `|May ∩ q|`, or the number of distinct values at `column` among those
    /// facts (`countDistinct`); `None` = unbounded (∞).
    pub(crate) fn count_matching_in(
        &self,
        q: &QueryPattern,
        column: Option<usize>,
    ) -> Option<usize> {
        if self.unbounded.contains(&q.relation) {
            return None;
        }
        Some(self.facts.get(&q.relation).map_or(0, |set| {
            tally(
                set.iter().filter(|a| q.matches_args(a)).map(Vec::as_slice),
                column,
            )
        }))
    }

    /// `true` iff some fact in `May` may match `q`.
    pub fn any_match(&self, q: &QueryPattern) -> bool {
        self.count_matching(q).is_none_or(|n| n > 0)
    }

    /// `true` iff `fact` is in `May` (an unbounded relation may hold any
    /// fact of its universe).
    pub fn contains(&self, fact: &GroundFact) -> bool {
        self.unbounded.contains(&fact.relation)
            || self
                .facts
                .get(&fact.relation)
                .is_some_and(|set| set.contains(&fact.args))
    }
}
