//! Project-wide graph assembly across parsed `.lute` documents.

mod graph_assembly;
mod graph_nodes;
mod graph_sources;
mod identity;
mod reachability;
mod start_cycles;
#[cfg(test)]
mod tests;

pub use graph_assembly::assemble_graph;
pub use graph_nodes::{
    Anchor, ConnGraph, CyclePath, E_CONN_CYCLE, E_CONN_UNKNOWN_NODE, EdgeKind, FollowsDecl,
    HostGate, NodeId, NodeInfo, PrereqState, StartBlock, cycle_diag, quest_id_set, resolve_nodes,
};
pub use graph_sources::{OmittedRef, omitted_refs};
pub use identity::{
    E_CONN_EPISODE_ID_DUP, bundle_beat_after, bundle_beat_key_set, bundle_id,
    check_conn_episode_dup, scene_key, scene_key_set, when_visited_unanchored,
};
pub use reachability::{
    E_CONN_FORMULA_TOO_COMPLEX, E_CONN_UNREACHABLE, Reachability, ambiguous_quest_ids,
    assert_relations_per_doc, check_reachability, collect_asserted, collect_asserts,
    host_heuristic_nodes, live_assert_relations, live_assert_sites, unreachable_quest_ids,
};
pub use start_cycles::{E_QUEST_START_CYCLE, resolve_start_blocks};
