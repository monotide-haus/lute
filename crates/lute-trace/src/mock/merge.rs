//! Composing a mock file with the command line's flags.

use super::MockSet;

/// Compose a `--mock <file.yaml>`'s [`MockSet`] with the CLI's own
/// `--state`/`--fact`/`--choice`/`--event`/`--accepted-quest` flags (dsl 0.4.0
/// §4.3): "CLI flags compose with the file; on a conflict the flag wins
/// (facts union; a flag `choose` replaces that id's file entry)".
///
/// * `facts` — set UNION: every distinct fact text from either source,
///   file-then-flags order, duplicates collapsed to the last one written
///   (facts apply in order, and a `key:` lets a later one supersede an
///   earlier, so a flag wins).
/// * `choose` — per-id REPLACE: a flag entry for an id overwrites that same
///   id's file entry wholesale; an id present in only one source passes
///   through unchanged.
/// * `state` — per-PATH REPLACE, flag wins: a flag entry for a path drops
///   the file's entry for that SAME path entirely (not merely reordered —
///   [`validate`](fn@super::validate) never sees the shadowed file value); a path present in
///   only one source passes through.
/// * `events` — compose file-then-flags, in that relative order (§4.3
///   specifies no override rule for this surface; events are impulses to
///   fire, not declarations to shadow).
/// * `accepts` — set UNION, same idiom as `facts` (accepting a quest twice,
///   from the file and a flag, is the same accept — not a shadow to
///   resolve).
/// * `visited` — set UNION, the same idiom (a scene presented is presented).
/// * `occasions` — compose file-then-flags, in that relative order (the
///   `events` rule: occasions are raised in sequence, not declared).
/// * `derive` — the flag (`--no-derive`) wins over the file's `derive:`.
pub fn merge(file: MockSet, flags: MockSet) -> MockSet {
    let flag_paths: std::collections::BTreeSet<&str> =
        flags.state.iter().map(|(p, _, _)| p.as_str()).collect();
    let mut state: Vec<_> = file
        .state
        .into_iter()
        .filter(|(p, _, _)| !flag_paths.contains(p.as_str()))
        .collect();
    state.extend(flags.state);

    let mut seen_facts = std::collections::BTreeSet::new();
    let mut facts: Vec<String> = file
        .facts
        .into_iter()
        .chain(flags.facts)
        .rev()
        .filter(|f| seen_facts.insert(f.clone()))
        .collect();
    facts.reverse();

    // A flag entry replaces the file's entry for its id, and has no text.
    let mut choose_spans = file.choose_spans;
    for id in flags.choose.keys() {
        choose_spans.0.remove(id);
    }
    choose_spans.0.extend(flags.choose_spans.0);
    let mut choose = file.choose;
    choose.extend(flags.choose);

    let mut events = file.events;
    events.extend(flags.events);

    let mut seen_accepts = std::collections::BTreeSet::new();
    let accepts: Vec<String> = file
        .accepts
        .into_iter()
        .chain(flags.accepts)
        .filter(|id| seen_accepts.insert(id.clone()))
        .collect();

    let mut seen_visited = std::collections::BTreeSet::new();
    let visited: Vec<String> = file
        .visited
        .into_iter()
        .chain(flags.visited)
        .filter(|id| seen_visited.insert(id.clone()))
        .collect();

    let mut occasions = file.occasions;
    occasions.extend(flags.occasions);
    let mut bridges = file.bridges;
    bridges.extend(flags.bridges);
    let mut bridge_spans = file.bridge_spans;
    bridge_spans.0.extend(flags.bridge_spans.0);

    MockSet {
        state,
        facts,
        choose,
        events,
        accepts,
        visited,
        occasions,
        derive: flags.derive.or(file.derive),
        bridges,
        bridge_spans,
        choose_spans,
        gate_eligibility: file.gate_eligibility || flags.gate_eligibility,
        project_quests: flags.project_quests.or(file.project_quests),
    }
}
