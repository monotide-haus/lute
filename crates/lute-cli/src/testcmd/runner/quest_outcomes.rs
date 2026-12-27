//! Where a traced walk left each quest, for `expect.quests` and `expect.state`.

use crate::testcmd::{BTreeMap, BTreeSet, TraceReport};

/// Every quest the traced document declares, mapped to where the walk left
/// it (dsl 0.21.0 §7a.4): the LAST `quest` decision's `active`/`complete`/
/// `failed` outcome, else `unset` — a quest whose `start` never held, that
/// awaited an accept, or that was never decided at all never left `unset`.
/// Read off the transcript's decisions, the same record the human report
/// prints, never a second lifecycle model.
pub(crate) fn final_quests(
    report: &TraceReport,
    doc: &lute_syntax::ast::Document,
) -> BTreeMap<String, String> {
    let mut out: BTreeMap<String, String> = doc
        .quests
        .iter()
        .filter(|q| !q.id.is_empty())
        .map(|q| (q.id.clone(), "unset".to_string()))
        .collect();
    for d in &report.decisions {
        if d.construct != "quest" {
            continue;
        }
        if let Some(slot) = out.get_mut(&d.id)
            && matches!(d.outcome.as_str(), "active" | "complete" | "failed")
        {
            *slot = d.outcome.clone();
        }
    }
    out
}

/// T3-65: what a reserved path of one of `doc`'s own quests reads before the
/// engine writes it, as a play reads it — `quest.<q>.state` / `.failedBy`
/// `unset`, `quest.<q>.objectives.<o>.done` / `.failed` `false`. `None` for
/// any other path.
pub(crate) fn reserved_quest_default(
    doc: &lute_syntax::ast::Document,
    path: &str,
) -> Option<&'static str> {
    let segs: Vec<&str> = path.split('.').collect();
    let quest = |id: &str| doc.quests.iter().find(|q| q.id == id);
    match segs.as_slice() {
        ["quest", q, "state" | "failedBy"] => quest(q).map(|_| "unset"),
        ["quest", q, "objectives", o, "done" | "failed"] => quest(q)?
            .body
            .iter()
            .any(|n| matches!(n, lute_syntax::ast::Node::Objective(obj) if obj.id == *o))
            .then_some("false"),
        _ => None,
    }
}

/// The quest id a `quest.<id>.state` seed (a `quests:` entry, or a `state:`
/// seed of the reserved path) names.
pub(crate) fn seeded_quest(path: &str) -> Option<&str> {
    path.strip_prefix("quest.")?.strip_suffix(".state")
}

/// Round-5 T3-24: what `expect.quests` needs to judge a quest another
/// document of the project declares. The walk holds no such quest — it
/// never judges its `start` or objectives — so the quest ends the walk as
/// it began (its `quests:` / `state:` seed, else `unset`), except that an
/// accept — `accepts:`, or a `::accept` the walk ran that is not queued for
/// the next run — activates it while `unset`, as the engine's settle does.
pub(crate) struct ForeignQuestStart {
    /// Every quest id of the resolved project (`None`: no project resolved,
    /// or the test names no quest outside the traced document).
    pub(crate) project: Option<BTreeSet<String>>,
    pub(crate) seeds: BTreeMap<String, String>,
    pub(crate) accepted: Vec<String>,
}

impl ForeignQuestStart {
    /// `(observed state, why)` for `id`, which the traced document does not
    /// declare (`own` is [`final_quests`]). The state is `None` when no
    /// quest of the project — or, with no project, of the document —
    /// declares `id`; `why` then says so, with the nearest id.
    pub(crate) fn judge(
        &self,
        report: &TraceReport,
        id: &str,
        own: &BTreeMap<String, String>,
    ) -> (Option<String>, Option<String>) {
        if !self.project.as_ref().is_some_and(|p| p.contains(id)) {
            let (unknown, candidates): (String, Vec<&str>) = match &self.project {
                Some(p) => (
                    format!("no document of the project declares quest `{id}`"),
                    p.iter().map(String::as_str).collect(),
                ),
                None => (
                    format!("the traced document declares no quest `{id}`"),
                    own.keys().map(String::as_str).collect(),
                ),
            };
            let hint = lute_manifest::suggest::nearest(id, candidates, 2)
                .map_or_default(|c| format!(" — did you mean `{c}`?"));
            return (None, Some(format!("{unknown}{hint}")));
        }
        let seeded = self
            .seeds
            .get(id)
            .map(|s| s.trim_matches(['\'', '"']).to_string());
        let accepted = self.accepted.iter().any(|a| a == id)
            || report.steps.iter().any(|s| {
                matches!(s, lute_trace::Step::Accept { quest, next_run: false, .. } if quest == id)
            });
        let state = match seeded {
            Some(s) if s != "unset" => s,
            _ if accepted => "active".to_string(),
            _ => "unset".to_string(),
        };
        let why = format!(
            "quest `{id}` is declared in another document of the project, so the walk does not \
             judge its `start` or objectives: it is its state at the start of the walk (a \
             `quests:` seed, else `unset`), made `active` by an accept"
        );
        (Some(state), Some(why))
    }
}
