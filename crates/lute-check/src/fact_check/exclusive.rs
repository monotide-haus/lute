//! `E-FACT-EXCLUSIVE`: asserts that would make excluding facts both hold.

use super::reasons::guaranteed_reason;
use super::{E_FACT_EXCLUSIVE, Guards, diag};
use crate::decide::exclusive_pairs;
use crate::fact_env::GroundFact;
use lute_core_span::{Diagnostic, Severity};
use lute_syntax::ast::Node;

impl<'a> Guards<'a> {
    /// dsl 0.25.0 §1: an `::assert{A(x)}` where a fact `B(x)` of a relation
    /// excluding `A` holds on every route to it would make both hold —
    /// [`E_FACT_EXCLUSIVE`].
    pub(crate) fn exclusive_assert(&self, a: &lute_syntax::ast::Assert, out: &mut Vec<Diagnostic>) {
        let Some(fact) = GroundFact::from_pattern(&a.pattern) else {
            return;
        };
        let Some(m) = self
            .env
            .must
            .at(self.path, a.span)
            .iter()
            .find(|m| !exclusive_pairs(&[fact.clone(), m.fact.clone()], self.vocab).is_empty())
        else {
            return;
        };
        out.push(diag(
            E_FACT_EXCLUSIVE,
            Severity::Error,
            format!(
                "`::assert{{{fact}}}` would make `{fact}` and `{}` both hold: {}, and `{}` \
                 excludes `{}` (dsl 0.25.0 §1) — retract `{}` first, or assert only where it \
                 does not hold",
                m.fact,
                guaranteed_reason(m),
                fact.relation,
                m.fact.relation,
                m.fact
            ),
            a.span,
        ));
    }

    /// dsl 0.27.0 §4: the same judgment for the facts a directive call's
    /// declared `effects.asserts` write, against what holds at the call
    /// minus what its declared `retracts` drop first.
    pub(crate) fn exclusive_call(
        &self,
        d: &lute_syntax::ast::Directive,
        out: &mut Vec<Diagnostic>,
    ) {
        let Some(facts) = self.vocab.call_facts(d) else {
            return;
        };
        let dropped: Vec<crate::fact_env::QueryPattern> = facts
            .retracts
            .iter()
            .filter_map(crate::fact_env::QueryPattern::from_fact_pattern)
            .collect();
        let held = self.env.must.at(self.path, d.span);
        for p in &facts.asserts {
            let Some(fact) = GroundFact::from_pattern(p) else {
                continue;
            };
            let Some(m) = held.iter().find(|m| {
                !dropped.iter().any(|q| q.matches(&m.fact))
                    && !exclusive_pairs(&[fact.clone(), m.fact.clone()], self.vocab).is_empty()
            }) else {
                continue;
            };
            out.push(diag(
                E_FACT_EXCLUSIVE,
                Severity::Error,
                format!(
                    "`::{}` asserts `{fact}` (its declared `effects.asserts`), which would make \
                     `{fact}` and `{}` both hold: {}, and `{}` excludes `{}` (dsl 0.25.0 §1, \
                     dsl 0.27.0 §4) — declare `retracts: [\"{}\"]` on the directive, or call it \
                     only where `{}` does not hold",
                    d.tag,
                    m.fact,
                    guaranteed_reason(m),
                    fact.relation,
                    m.fact.relation,
                    m.fact,
                    m.fact
                ),
                d.span,
            ));
        }
    }

    /// 0.50.0 §5.4: the same judgment for the facts a reward's kind asserts
    /// (`effects.asserts`), against what holds at its grant point minus what
    /// the reward's own `retracts` drop first.
    pub(crate) fn exclusive_rewards(
        &self,
        quest: &lute_syntax::ast::Quest,
        kinds: &crate::reward_effects::RewardKinds,
        out: &mut Vec<Diagnostic>,
    ) {
        let objective_rewards = quest.body.iter().flat_map(|n| match n {
            Node::Objective(o) => o.rewards.as_slice(),
            _ => &[],
        });
        for reward in objective_rewards.chain(&quest.rewards) {
            let Some((kind, _)) = crate::reward_effects::kind_effects(kinds, reward) else {
                continue;
            };
            let facts = crate::reward_effects::reward_facts(kind, reward);
            let dropped: Vec<crate::fact_env::QueryPattern> = facts
                .retracts
                .iter()
                .filter_map(crate::fact_env::QueryPattern::from_fact_pattern)
                .collect();
            let held = self.env.must.at(self.path, reward.kind_span);
            for p in &facts.asserts {
                let Some(fact) = GroundFact::from_pattern(p) else {
                    continue;
                };
                let Some(m) = held.iter().find(|m| {
                    !dropped.iter().any(|q| q.matches(&m.fact))
                        && !exclusive_pairs(&[fact.clone(), m.fact.clone()], self.vocab).is_empty()
                }) else {
                    continue;
                };
                out.push(diag(
                    E_FACT_EXCLUSIVE,
                    Severity::Error,
                    format!(
                        "`<reward kind=\"{}\">` asserts `{fact}` (its kind's `effects.asserts`), \
                         which would make `{fact}` and `{}` both hold: {}, and `{}` excludes `{}` \
                         (dsl 0.25.0 §1, 0.50.0 §5.4) — declare `retracts: [\"{}\"]` on the \
                         reward kind, or grant it only where `{}` does not hold",
                        reward.kind.trim(),
                        m.fact,
                        guaranteed_reason(m),
                        fact.relation,
                        m.fact.relation,
                        m.fact,
                        m.fact
                    ),
                    reward.kind_span,
                ));
            }
        }
    }
}
