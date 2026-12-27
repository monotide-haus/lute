//! The `<reward/>` entry and its lowering from the syntax tree.

use std::collections::BTreeMap;

use serde::Serialize;

use lute_ir::CelPair;

use super::{CelPairExt, FactRecord, RaiseRecord};

/// One `<reward/>` entry inlined in `QuestCmd.rewards` / `ObjectiveEntry.rewards`
/// (dsl 0.16.0 §2/§3). Pure declaration data — the engine grants at the
/// spec's fresh transitions (§3 D-D); the compiler NEVER synthesizes
/// handler bodies or `Command::Set` records here (0.14.0 subquest inverse:
/// declarative rewards are lifted OUT of executable content). Field
/// declaration order is serialized order (byte-stability contract).
///
/// Wire (dsl 0.16.0 Global Constraints): exactly one of `amount` XOR
/// (`amountMin`+`amountMax`) is present after amount defaulting
/// (unauthored → `amount: 1`). `outcome` is only ever `Some("failed")`, and
/// only on a quest-level entry.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RewardEntry {
    /// dsl 0.37.0 D10: the authored `<reward id>`, unique within its quest.
    /// Omitted when unauthored (the declaration index is the fallback key).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    pub kind: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub amount: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub amount_min: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub amount_max: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub when: Option<CelPair>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub outcome: Option<String>,
    /// dsl 0.23.0 §8: the state path the reward kind's `credits:` names —
    /// a grant adds its amount there. Stamped from the capability snapshot
    /// at compile; omitted when the kind credits nothing.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub credits: Option<String>,
    /// 0.50.0 §5.5: the facts the reward kind's `effects.retracts` names,
    /// `@target` bound to `target` (a pattern left unbound is not written).
    /// Stamped at compile; applied at the grant, before `asserts`.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub retracts: Vec<FactRecord>,
    /// 0.50.0 §5.5: the facts the kind's `effects.asserts` names, applied
    /// after `retracts`.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub asserts: Vec<FactRecord>,
    /// 0.50.0 §5.5: the quest ids the kind's `effects.accepts` resolves to,
    /// applied after the facts through `::accept`'s path.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub accepts: Vec<String>,
    /// 0.51.0 §4.6: the occasions the kind's `effects.raises` names, each
    /// `@<attr>` bound as `attrs` is (one left unbound is not written).
    /// Stamped at compile; the host raises them once the grant settles.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub raises: Vec<RaiseRecord>,
    /// 0.52.0 §7.4: the kind's declared attributes as the reward binds them
    /// — each authored one, else its declared `default:`
    /// ([`lute_check::reward_effects::reward_attr_value`]) — typed as a
    /// `plugin` record's `fields` are. Descriptive: a host reads it by the
    /// plugin's reward-kind contract. Omitted when empty.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub attrs: BTreeMap<String, serde_json::Value>,
}

impl RewardEntry {
    /// Lower an AST [`lute_syntax::ast::Reward`] into the wire record.
    /// `owner_is_quest = true` preserves `outcome="failed"` (spec §2 — only legal
    /// on a quest-level entry); every other `outcome` value is dropped (the
    /// checker rejects it upstream, but this stays defensive so a stray
    /// value never reaches the wire). Amount defaulting (§3 Global
    /// Constraints): unauthored → `amount: 1`; a scalar fills `amount`; a
    /// range fills `amountMin`/`amountMax` verbatim (never pre-rolled,
    /// spec D-C).
    ///
    /// `kind` is the reward's kind declaration in the capability snapshot,
    /// when it declares one: dsl 0.23.0 §8 and 0.50.0 §5.5 stamp what it
    /// declares — the `credits:` path a grant adds its amount to and the
    /// `effects` it applies (`retracts` / `asserts` and, 0.51.0 §4.6, the
    /// `raises` on an occasion of `occasions`, each `@<attr>` bound by the
    /// checker's own rule; the quests it `accepts`) — and 0.52.0 §7.4 its
    /// bound `attrs`, so `lute run` / `lute play` (and an engine) grant
    /// without the snapshot at hand. Without a kind the entry is as
    /// authored.
    pub fn from_ast(
        reward: &lute_syntax::ast::Reward,
        kind: Option<&lute_manifest::schema::RewardKindDecl>,
        occasions: &BTreeMap<String, lute_manifest::schema::OccasionDecl>,
        owner_is_quest: bool,
    ) -> Self {
        use lute_check::reward_effects::RewardAttrValue;
        use lute_check::reward_effects::{reward_accepts, reward_attr_value, reward_facts};
        use lute_syntax::ast::RewardAmount;
        let (amount, amount_min, amount_max) = match reward.amount {
            None => (Some(1), None, None),
            Some(RewardAmount::Scalar(n)) => (Some(n), None, None),
            Some(RewardAmount::Range(lo, hi)) => (None, Some(lo), Some(hi)),
        };
        let outcome = if owner_is_quest {
            reward
                .outcome
                .as_deref()
                .and_then(|v| (v == "failed").then(|| "failed".to_string()))
        } else {
            None
        };
        let mut entry = RewardEntry {
            id: reward.id.as_ref().map(|(id, _)| id.clone()),
            kind: reward.kind.clone(),
            target: reward.target.clone(),
            amount,
            amount_min,
            amount_max,
            when: reward.when.as_ref().map(CelPair::from_slot),
            outcome,
            credits: None,
            retracts: Vec::new(),
            asserts: Vec::new(),
            accepts: Vec::new(),
            raises: Vec::new(),
            attrs: BTreeMap::new(),
        };
        let Some(kind) = kind else {
            return entry;
        };
        entry.credits.clone_from(&kind.credits);
        if let Some(effects) = &kind.effects {
            let facts = reward_facts(kind, reward);
            entry.retracts = crate::lower::fact_records(&facts.retracts);
            entry.asserts = crate::lower::fact_records(&facts.asserts);
            entry.accepts = reward_accepts(effects, reward)
                .into_iter()
                .map(|(quest, _)| quest)
                .collect();
            entry.raises = lute_check::raises::reward_raises(kind, reward, occasions)
                .into_iter()
                .map(RaiseRecord::from)
                .collect();
        }
        for decl in &kind.attrs {
            let value = match reward_attr_value(kind, reward, &decl.name) {
                Some(RewardAttrValue::Authored(a)) => {
                    crate::lower::attr_json_typed(a, Some(&decl.ty))
                }
                Some(RewardAttrValue::Default(d)) => crate::lower::default_json(d, &decl.ty),
                Some(RewardAttrValue::Target(_)) | None => continue,
            };
            entry.attrs.insert(decl.name.clone(), value);
        }
        entry
    }
}
