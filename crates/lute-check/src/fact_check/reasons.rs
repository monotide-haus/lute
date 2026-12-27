//! The words a relational verdict is explained with.

use super::{Atom, Guards, HoldsOutcome, SlotVerdict};
use crate::decide::Decided;
use crate::fact_env::{CountInterval, MustFact, Provenance, QueryPattern};

pub(crate) fn impossible_reason(pattern: &QueryPattern) -> String {
    format!(
        "no seed, assert, rule, or engine relation produces `holds{pattern}` under your declared routes"
    )
}

/// HW27-10: an impossible derived fact named by the rule premise nothing
/// produces — `` `canEnter(office)` can only come from `canEnter(R) :-
/// holding(R)`, which needs `holding(office)`, and no seed, … produces it
/// `` — `None` when no rule concludes it.
pub(crate) fn starved_reason(pattern: &QueryPattern, starved: &[(&str, String)]) -> Option<String> {
    if starved.is_empty() {
        return None;
    }
    let rules: Vec<String> = starved
        .iter()
        .map(|(rule, premise)| format!("`{}`, which needs `{premise}`", rule.trim()))
        .collect();
    let premises: Vec<String> = starved.iter().map(|(_, p)| format!("`{p}`")).collect();
    Some(format!(
        "`holds{pattern}` can only come from {}, and no seed, assert, rule, or engine relation \
         produces {} under your declared routes",
        rules.join(" or "),
        premises.join(" or ")
    ))
}

/// Why a guaranteed fact holds at the slot, naming where it is established.
pub(crate) fn guaranteed_reason(m: &MustFact) -> String {
    let fact = &m.fact;
    let query = QueryPattern {
        relation: fact.relation.clone(),
        args: fact.args.iter().cloned().map(Some).collect(),
    };
    let shown = format!("holds{query}");
    match &m.provenance {
        Provenance::Assert { .. } => {
            format!(
                "`{shown}` is asserted on every route to here ({})",
                m.provenance
            )
        }
        Provenance::Guard { .. } => format!(
            "`{shown}` already holds here: the enclosing guard at {} requires it",
            m.provenance
        ),
        Provenance::Seed => format!("`{shown}` is a `facts:` seed that nothing retracts"),
        Provenance::Derived(inner) => format!(
            "`{shown}` follows by rule from facts that hold on every route to here ({inner})"
        ),
    }
}

/// dsl 0.25.0 §1: why `pattern` cannot hold where the must fact `m` does.
pub(crate) fn excluded_reason(pattern: &QueryPattern, m: &MustFact) -> String {
    format!(
        "`holds{pattern}` cannot hold here: {}, and relation `{}` excludes relation `{}` \
         (dsl 0.25.0 §1)",
        guaranteed_reason(m),
        m.fact.relation,
        pattern.relation
    )
}

pub(crate) fn count_reason(
    pattern: &QueryPattern,
    column: Option<usize>,
    iv: &CountInterval,
) -> String {
    let range = match iv.hi {
        Some(hi) if hi == iv.lo => format!("exactly {hi}"),
        Some(hi) if iv.lo == 0 => format!("at most {hi}"),
        Some(hi) => format!("between {} and {hi}", iv.lo),
        None => format!("at least {}", iv.lo),
    };
    match column {
        None => format!("`count{pattern}` is {range} under your declared routes"),
        Some(i) => format!(
            "the number of distinct values at argument {} of `{pattern}` is {range} under your \
             declared routes",
            i + 1
        ),
    }
}

impl<'a> Guards<'a> {
    /// Why a dead guard's verdict decided, and what that took as closed.
    pub(crate) fn dead_reasons(&self, v: &SlotVerdict) -> String {
        v.atom_reasons() + &self.closed_note(std::slice::from_ref(v))
    }

    /// How verdicts that lean on a relation nothing here writes say so, and
    /// how to undo it. The rules are walked only here, for a message.
    pub(crate) fn closed_note(&self, verdicts: &[SlotVerdict]) -> String {
        let mut causes = Vec::new();
        for v in verdicts {
            self.causes(v, &mut causes);
        }
        let closed = self.env.may.closed_under(self.vocab, &causes);
        if closed.is_empty() {
            return String::new();
        }
        let names: Vec<String> = closed.iter().map(|r| format!("`{r}`")).collect();
        let them = if closed.len() == 1 { "it" } else { "them" };
        format!(
            " (the check takes {} as closed — no `::assert`, `::retract` or reward writes {them}; \
             if the engine or host does, declare `reserved: true` on {them})",
            names.join(", "),
        )
    }

    /// The queries that made `v` what the facts decided, each with whether it
    /// held: a query that pulls the other way changes nothing by changing.
    fn causes(&self, v: &SlotVerdict, out: &mut Vec<(String, bool)>) {
        for (_, member) in &v.members {
            self.causes(member, out);
        }
        let Some(Decided::Bool(decided)) = v.with else {
            return;
        };
        if v.base == v.with {
            return;
        }
        for atom in &v.atoms {
            match atom {
                Atom::Holds {
                    pattern,
                    verdict,
                    negated,
                } => {
                    let held = match verdict {
                        HoldsOutcome::Impossible(_) | HoldsOutcome::Excluded(..) => false,
                        HoldsOutcome::Guaranteed(_) => true,
                        HoldsOutcome::Possible => continue,
                    };
                    if (held != *negated) != decided {
                        continue;
                    }
                    match verdict {
                        // The excluding fact has to come into doubt.
                        HoldsOutcome::Excluded(_, excluder) => out.push((excluder.clone(), true)),
                        _ => out.push((pattern.relation.clone(), held)),
                    }
                    if let HoldsOutcome::Impossible(_) = verdict
                        && let Some((_, denied)) = self.env.may.defeat(pattern)
                    {
                        out.push((denied.relation.clone(), true));
                    }
                }
                Atom::Count {
                    pattern,
                    value,
                    negated,
                    ..
                } => {
                    if (*value != *negated) == decided {
                        out.push((pattern.relation.clone(), false));
                        out.push((pattern.relation.clone(), true));
                    }
                }
                Atom::Undecided => {}
            }
        }
    }
}
