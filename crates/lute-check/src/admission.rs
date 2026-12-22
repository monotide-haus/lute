//! Table-driven grammar admission (dsl 0.2.0 §3.3, §6.7): per-kind, per-context
//! construct legality.
//!
//! The parser is kind-agnostic (Plan A): it happily parses a `<hub>` inside a
//! quest doc, or an `<on>` inside a scene shot — [`check_admission`] is the
//! layer that rejects such documents. Admission is **table-driven**
//! (0.3.0-forward, deliberately): [`NodeKind`] classifies a [`Node`] by its
//! grammar terminal, and [`admits`] is an EXHAUSTIVE `match` over every
//! `(GrammarContext, NodeKind)` pair — NO wildcard on [`NodeKind`], so a future
//! `Node` variant (0.3.0's `::assert`/`::retract`) is a compiler-flagged arm at
//! every dispatch site here, not a silently-accepted default.
//!
//! ## Grammar positions (dsl 0.2.0 §6.7)
//! - **document top level** — `<quest>` only (quest docs) or `## `/`# ` shot
//!   headings only (scene docs); checked directly against `doc.shots`/
//!   `doc.quests`, not through the [`NodeKind`] table (a shot heading is not a
//!   [`Node`] at all).
//! - **[`GrammarContext::SceneBody`]** — anywhere inside a scene shot body (dsl
//!   0.1.0 grammar, unchanged): admits `Line`/`Directive`/`Set`/`Branch`/
//!   `Match`/`Hub`/`Timeline`. Recursing into a `<branch>`/`<match>`/`<hub>`
//!   child body STAYS `SceneBody` — 0.1.0 has no context split.
//! - **[`GrammarContext::QuestBody`]** — directly inside a `<quest>` body:
//!   admits `On`/`Objective` only (dsl 0.52.0 §4). A quest runs only its
//!   `<on>` handlers and `<objective>` bodies, so anything else at its top
//!   level would compile to records no run reaches; `Hub`/`Timeline` keep the
//!   message they have everywhere in a quest doc (dsl 0.2.0 §6.7).
//! - **[`GrammarContext::Emittable`]** — inside an `<objective>`/`<on>` body, OR
//!   inside any `<match>`/`<branch>` NESTED within a quest doc (i.e. the moment
//!   you descend past a quest-body-level `<branch>`/`<match>` into its own
//!   choice/arm bodies): admits only `Line`/`Directive`/`Set`/`Branch`/`Match`.
//!   No `<objective>`/`<on>`/`<hub>`/`<timeline>` — declarations and triggers
//!   are quest-body-level only; `<match>`/`<branch>` may nest freely within
//!   `Emittable` (staying `Emittable`).
//! - **[`GrammarContext::EntryBody`]** — anywhere inside a lore document's
//!   `<entry>` body (dsl 0.19.0 §4): admits only `Line`/`Match`/`Set`/
//!   `Assert`/`Retract`; a nested `<match>` arm body stays `EntryBody`. An
//!   entry is looked up, not played: no choices, staging, directives, or
//!   handlers.
//! - **[`GrammarContext::BeatBody`]** — anywhere inside a lore document's
//!   `<beat>` body (dsl 0.23.0 §4, beat bundles): a beat is a scene beat
//!   written in a lore file, so it admits exactly what a scene shot body does
//!   (`SceneBody`), nested bodies included.

use lute_core_span::{Diagnostic, Layer, Severity, Span};
use lute_syntax::ast::{Arm, Document, Node};

use crate::meta::DocKind;

/// The syntactic KIND of a [`Node`] (dsl grammar terminal), independent of its
/// payload. [`node_kind`] is exhaustive (no wildcard arm) — the compiler-forced
/// canary: adding a `Node` variant is a compile error here until this enum AND
/// every [`admits`] arm are updated.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NodeKind {
    Line,
    Directive,
    Set,
    Branch,
    Match,
    Hub,
    Timeline,
    On,
    Objective,
    Assert,
    Retract,
    /// A block component of a screen document.
    Element,
}

/// Classify a [`Node`] by its grammar terminal (exhaustive — see [`NodeKind`]).
pub fn node_kind(node: &Node) -> NodeKind {
    match node {
        Node::Line(_) => NodeKind::Line,
        Node::Directive(_) => NodeKind::Directive,
        Node::Set(_) => NodeKind::Set,
        Node::Branch(_) => NodeKind::Branch,
        Node::Match(_) => NodeKind::Match,
        Node::Hub(_) => NodeKind::Hub,
        Node::Timeline(_) => NodeKind::Timeline,
        Node::On(_) => NodeKind::On,
        Node::Objective(_) => NodeKind::Objective,
        Node::Assert(_) => NodeKind::Assert,
        Node::Retract(_) => NodeKind::Retract,
        Node::Element(_) => NodeKind::Element,
    }
}

/// The grammar POSITION a node stream is being validated in (dsl 0.2.0 §6.7).
/// See the module docs for the exact node sets each position admits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum GrammarContext<'d> {
    SceneBody,
    /// Directly inside `<quest id="quest">`; the id names it in the message.
    QuestBody {
        quest: &'d str,
    },
    Emittable,
    EntryBody,
    BeatBody,
}

/// EXHAUSTIVE `(DocKind, GrammarContext, NodeKind) -> bool` admission table
/// (dsl 0.2.0 §3.3, §6.7). `doc` is not itself part of the `(ctx, nk)` match —
/// every reachable `ctx` already implies its owning `doc` kind (`SceneBody`
/// only arises walking a scene, `QuestBody`/`Emittable` only walking a quest) —
/// but it is threaded through and asserted against `ctx` in DEBUG builds so a
/// future caller wiring a new `DocKind` cannot silently produce an
/// inconsistent `(doc, ctx)` pair. The inner match is exhaustive over EVERY
/// [`NodeKind`] variant with NO wildcard (0.3.0-forward: `::assert`/`::retract`
/// slot in as one arm each, compiler-flagged everywhere until handled).
fn admits(doc: DocKind, ctx: GrammarContext<'_>, nk: NodeKind) -> bool {
    debug_assert!(
        matches!(
            (doc, ctx),
            (DocKind::Scene, GrammarContext::SceneBody)
                | (
                    DocKind::Quest,
                    GrammarContext::QuestBody { .. } | GrammarContext::Emittable
                )
                | (
                    DocKind::Lore,
                    GrammarContext::EntryBody | GrammarContext::BeatBody
                )
        ),
        "admits called with a (doc, ctx) pair that never occurs: {doc:?} {ctx:?}"
    );
    match ctx {
        GrammarContext::SceneBody | GrammarContext::BeatBody => match nk {
            NodeKind::Line
            | NodeKind::Directive
            | NodeKind::Set
            | NodeKind::Branch
            | NodeKind::Match
            | NodeKind::Hub
            | NodeKind::Timeline
            | NodeKind::Assert
            | NodeKind::Retract => true,
            NodeKind::On | NodeKind::Objective | NodeKind::Element => false,
        },
        GrammarContext::QuestBody { .. } => match nk {
            NodeKind::On | NodeKind::Objective => true,
            NodeKind::Line
            | NodeKind::Directive
            | NodeKind::Set
            | NodeKind::Branch
            | NodeKind::Match
            | NodeKind::Hub
            | NodeKind::Timeline
            | NodeKind::Assert
            | NodeKind::Retract
            | NodeKind::Element => false,
        },
        GrammarContext::Emittable => match nk {
            NodeKind::Line
            | NodeKind::Directive
            | NodeKind::Set
            | NodeKind::Branch
            | NodeKind::Match
            | NodeKind::Assert
            | NodeKind::Retract => true,
            NodeKind::Hub
            | NodeKind::Timeline
            | NodeKind::On
            | NodeKind::Objective
            | NodeKind::Element => false,
        },
        GrammarContext::EntryBody => match nk {
            NodeKind::Line
            | NodeKind::Match
            | NodeKind::Set
            | NodeKind::Assert
            | NodeKind::Retract => true,
            NodeKind::Directive
            | NodeKind::Branch
            | NodeKind::Hub
            | NodeKind::Timeline
            | NodeKind::On
            | NodeKind::Objective
            | NodeKind::Element => false,
        },
    }
}

/// Validate the whole document's grammar admission against its resolved `kind`
/// (dsl 0.2.0 §3.3, §6.7). Emits `E-GRAMMAR-NOT-ADMITTED` for:
///
/// (a) a scene doc with a non-empty `doc.quests` (a `<quest>` where scene
///     forbids it — top-level `<quest>` is parsed independently of `doc.shots`,
///     Plan A, so it needs an explicit check here);
/// (b) a quest doc with a non-empty `doc.shots` (a `## ` heading — quest
///     forbids headings everywhere, dsl 0.2.0 §6.2/§6.7; a `# ` line is the
///     parser's `E-INERT-TITLE` in every kind, dsl 0.37.0 §3.1);
/// (c) a quest doc with an EMPTY `doc.quests` (dsl 0.2.0 §6.2:
///     `QuestDoc ::= Meta QuestDecl+` requires at least one `<quest>`; a quest
///     doc that declares none is not a well-formed `QuestDoc` at all);
/// (d) any [`Node`] whose [`NodeKind`] is not admitted by its `(kind, context)`
///     position, walking `doc.shots` (scene), `doc.quests` (quest), or
///     `doc.entries` (lore) with the context transitions described in the
///     module docs;
/// (e) a top-level `<entry>` in a scene or quest document (dsl 0.19.0 §2 —
///     `<entry>` belongs only in a lore document), and in a lore document a
///     `## ` section, a `<quest>`, or an EMPTY `doc.entries` (the lore
///     mirror of (b)–(c)).
///
/// `snapshot` decides which plugin directives an entry body admits (dsl
/// 0.27.0 §4: one whose only behaviour is its declared effects).
pub fn check_admission(
    doc: &Document,
    kind: DocKind,
    snapshot: &lute_manifest::snapshot::CapabilitySnapshot,
) -> Vec<Diagnostic> {
    let mut diags = Vec::new();

    match kind {
        DocKind::Scene => {
            for quest in &doc.quests {
                diags.push(diag(
                    format!(
                        "`<quest id=\"{}\">` is not admitted at the document top level of a \
                         scene document; only `<quest>` declarations belong in a quest-kind \
                         document (dsl 0.2.0 §3.3, §6.2)",
                        quest.id
                    ),
                    quest.span,
                ));
            }
            reject_entries(doc, "scene", &mut diags);
            reject_beats(doc, "scene", &mut diags);
            for shot in &doc.sections {
                walk(
                    &shot.body,
                    DocKind::Scene,
                    GrammarContext::SceneBody,
                    &mut diags,
                );
            }
        }
        DocKind::Quest => {
            for shot in &doc.sections {
                diags.push(diag(
                    format!(
                        "a `{}` heading is not admitted in a quest document; the quest kind \
                         forbids `# `/`## ` headings everywhere and admits only `<quest>` at \
                         the document top level (dsl 0.2.0 §6.2, §6.7)",
                        shot.heading
                    ),
                    shot.span,
                ));
            }
            if doc.quests.is_empty() {
                diags.push(diag(
                    "a quest document declares no `<quest>`; a quest doc is a pack of one \
                     or more `<quest>` declarations (dsl 0.2.0 §6.2: `QuestDoc ::= Meta \
                     QuestDecl+`)"
                        .to_string(),
                    doc.span,
                ));
            }
            reject_entries(doc, "quest", &mut diags);
            reject_beats(doc, "quest", &mut diags);
            for quest in &doc.quests {
                walk(
                    &quest.body,
                    DocKind::Quest,
                    GrammarContext::QuestBody { quest: &quest.id },
                    &mut diags,
                );
            }
        }
        DocKind::Lore => {
            for shot in &doc.sections {
                diags.push(diag(
                    format!(
                        "a `{}` heading is not admitted in a lore document; the lore kind \
                         forbids `# `/`## ` headings and admits only `<entry>` and `<beat>` at \
                         the document top level (dsl 0.19.0 §2, dsl 0.23.0 §4)",
                        shot.heading
                    ),
                    shot.span,
                ));
            }
            for quest in &doc.quests {
                diags.push(diag(
                    format!(
                        "`<quest id=\"{}\">` is not admitted at the document top level of a \
                         lore document; a lore document admits only `<entry>` and `<beat>` \
                         declarations (dsl 0.19.0 §2, dsl 0.23.0 §4)",
                        quest.id
                    ),
                    quest.span,
                ));
            }
            if doc.entries.is_empty() && doc.beats.is_empty() {
                diags.push(diag(
                    "a lore document declares no `<entry>` or `<beat>`; a lore doc is a set of \
                     one or more `<entry>` / `<beat>` declarations (dsl 0.19.0 §2, dsl 0.23.0 \
                     §4)"
                    .to_string(),
                    doc.span,
                ));
            }
            let effect_only =
                |tag: &str| crate::directive_facts::effect_only_blocker(snapshot, tag);
            for entry in &doc.entries {
                walk_in(
                    &entry.body,
                    DocKind::Lore,
                    GrammarContext::EntryBody,
                    None,
                    &effect_only,
                    &mut diags,
                );
            }
            for beat in &doc.beats {
                walk(
                    &beat.body,
                    DocKind::Lore,
                    GrammarContext::BeatBody,
                    &mut diags,
                );
            }
        }
        // The screen grammar is the screen checker's (second wave): nothing
        // is admitted or refused here.
        DocKind::Screen => {}
    }

    diags
}

/// (f): a top-level `<entry>` in a document whose kind is not `lore` — the
/// mirror of a `<quest>` in a scene document. The entry's body is NOT walked
/// (as a misplaced quest's is not): the declaration itself is the fault.
fn reject_entries(doc: &Document, kind: &str, diags: &mut Vec<Diagnostic>) {
    for entry in &doc.entries {
        diags.push(diag(
            format!(
                "`<entry id=\"{}\">` is not admitted at the document top level of a {kind} \
                 document; only a lore-kind document declares `<entry>` (dsl 0.19.0 §2)",
                entry.id
            ),
            entry.span,
        ));
    }
}

/// A top-level `<beat>` in a document whose kind is not `lore` (dsl 0.23.0
/// §4 — a beat bundle is a lore document; a scene answers an occasion through
/// its own frontmatter). Reported like a misplaced `<entry>`, body unwalked.
fn reject_beats(doc: &Document, kind: &str, diags: &mut Vec<Diagnostic>) {
    for beat in &doc.beats {
        diags.push(diag(
            format!(
                "`<beat id=\"{}\">` is not admitted at the document top level of a {kind} \
                 document; only a lore-kind document bundles `<beat>` declarations — a scene \
                 answers an occasion through its frontmatter `on:` (dsl 0.23.0 §4)",
                beat.id
            ),
            beat.span,
        ));
    }
}

/// Validate a COMPONENT document's top level (dsl §13 x dsl 0.4.0 §6.1): a
/// component file must not carry top-level content the component walker does
/// not process.
///
/// Deliberately NOT a component-kind admission table — no `DocKind` variant, no
/// new `(GrammarContext, NodeKind)` rows, and every §6 body rule left exactly
/// as-is. The defect this closes is narrower and structural: `check()` runs
/// [`check_admission`] over the ROOT document only, and `validate_components`
/// walks `body.shots` only, so a component file's `doc.quests` reached NEITHER.
/// A top-level `<quest>` therefore errored `E-GRAMMAR-NOT-ADMITTED` when the
/// file was checked STANDALONE (a component file resolves to `DocKind::Scene`,
/// which admits no top-level `<quest>`) yet checked CLEAN through a `::use`,
/// and lowering then dropped the whole declaration — its `::set` state write
/// included — without a word. Hence the rule: **content present at a component
/// document's top level but processed by nothing is an ERROR, never a silent
/// drop.**
///
/// The [`Document`] destructuring below is EXHAUSTIVE (no `..`), the same
/// compiler-forced canary [`NodeKind`] is for `Node`: adding a field to
/// `Document` fails to compile here until that field is classified as walked or
/// rejected. Per-field verdicts:
///
/// * `meta` — PROCESSED: `component_import::parse_component` runs
///   `parse_meta_kind(.., MetaKind::Component)` over it and turns any parse or
///   frontmatter error into `E-COMPONENT-PARSE`.
/// * `shots` — WALKED: `validate_components` runs `walk_component_body` over
///   each `shot.body`, plus the whole-body `check_line_codes` (Task 7c) and
///   `check_reachability_in` (Task 7e) passes. A shot's `heading` is required
///   scaffolding, not content — the parser refuses body content outside a shot
///   (`E-CONTENT-OUTSIDE-SECTION`) — and is discarded on `::use` expansion by
///   design, since an expanded component contributes nodes to the consuming
///   shot rather than a shot of its own.
/// * `quests` — UNWALKED: the instance this pass reports.
/// * `entries` — UNWALKED (dsl 0.19.0 §2): a top-level `<entry>` is a lore
///   declaration, never presentational content, and reported exactly like a
///   `<quest>`.
/// * `screen` — empty: only a `kind: screen` document has screen nodes, and a
///   component file refuses the `kind:` key.
/// * `span` — the document's own byte extent, not content.
///
/// Reported at each declaration's own span; `validate_components` re-anchors
/// these to the consuming scene the same way it re-anchors every other
/// component-body diagnostic, so the `component `name` (path): …` prefix and
/// the `E-GRAMMAR-NOT-ADMITTED` code both match what the standalone check says
/// about the same file.
pub fn check_component_toplevel(doc: &Document) -> Vec<Diagnostic> {
    #[expect(
        clippy::unneeded_field_pattern,
        reason = "exhaustive on purpose (see above): a new `Document` field must fail to compile here until it is classified"
    )]
    let Document {
        meta: _,
        sections: _,
        quests,
        entries,
        beats,
        screen: _,
        span: _,
    } = doc;
    let quest_diags = quests.iter().map(|quest| {
        diag(
            format!(
                "`<quest id=\"{}\">` is not admitted at the document top level of a \
                 component document; a component is presentational content only, and \
                 top-level content the component walker never processes would be \
                 silently dropped on `::use` (dsl §13, dsl 0.4.0 §6.1)",
                quest.id
            ),
            quest.span,
        )
    });
    let entry_diags = entries.iter().map(|entry| {
        diag(
            format!(
                "`<entry id=\"{}\">` is not admitted at the document top level of a \
                 component document; a component is presentational content only, and \
                 top-level content the component walker never processes would be \
                 silently dropped on `::use` (dsl §13, dsl 0.19.0 §2)",
                entry.id
            ),
            entry.span,
        )
    });
    let beat_diags = beats.iter().map(|beat| {
        diag(
            format!(
                "`<beat id=\"{}\">` is not admitted at the document top level of a \
                 component document; a component is presentational content only, and \
                 top-level content the component walker never processes would be \
                 silently dropped on `::use` (dsl §13, dsl 0.23.0 §4)",
                beat.id
            ),
            beat.span,
        )
    });
    quest_diags.chain(entry_diags).chain(beat_diags).collect()
}

/// Walk a node stream, flagging every [`Node`] not admitted at `ctx`, and
/// recursing into nested bodies with the context transition the construct
/// implies (see the module docs). Always recurses (even into a node just
/// flagged as not-admitted) so a deeper violation is never masked by an outer
/// one. `parent` is the construct whose body `nodes` is (T3-17: a handler
/// nested in a handler is almost always a missing `</on>`, and says so).
fn walk(nodes: &[Node], doc: DocKind, ctx: GrammarContext<'_>, diags: &mut Vec<Diagnostic>) {
    walk_in(nodes, doc, ctx, None, &|_| Some(""), diags);
}

/// `effect_only` says why a directive tag is not a plugin directive whose
/// one behaviour is its declared effects, or `None` when it is (dsl 0.27.0
/// §4, [`crate::directive_facts::effect_only_blocker`]): an entry body
/// admits such a call, like the entry's own `::set`.
fn walk_in(
    nodes: &[Node],
    doc: DocKind,
    ctx: GrammarContext<'_>,
    parent: Option<NodeKind>,
    effect_only: &dyn Fn(&str) -> Option<&'static str>,
    diags: &mut Vec<Diagnostic>,
) {
    for node in nodes {
        let nk = node_kind(node);
        let blocker = match node {
            Node::Directive(d) if ctx == GrammarContext::EntryBody => {
                effect_only(&d.tag).map(|why| (d, why))
            }
            _ => None,
        };
        let effect_call = matches!(node, Node::Directive(_))
            && ctx == GrammarContext::EntryBody
            && blocker.is_none();
        if !admits(doc, ctx, nk) && !effect_call {
            let message = match blocker {
                Some((d, why)) => format!(
                    "`::{}` is not admitted in an entry: an entry body is looked up, not \
                     played, so it may call a directive only when the directive's whole \
                     behaviour is its declared `effects:`, and `::{}` {why} (dsl 0.27.0 §4)",
                    d.tag, d.tag
                ),
                None => not_admitted_message(doc, ctx, nk, parent),
            };
            diags.push(diag(message, node_span(node)));
        }
        match node {
            Node::Branch(b) => {
                let child_ctx = nested_ctx(doc, ctx);
                for choice in &b.choices {
                    walk_in(&choice.body, doc, child_ctx, Some(nk), effect_only, diags);
                }
            }
            Node::Match(m) => {
                let child_ctx = nested_ctx(doc, ctx);
                for arm in &m.arms {
                    match arm {
                        Arm::When { body, .. } | Arm::Otherwise { body, .. } => {
                            walk_in(body, doc, child_ctx, Some(nk), effect_only, diags);
                        }
                    }
                }
            }
            Node::Hub(h) => {
                // Only legal in `SceneBody`/`BeatBody`; if present elsewhere
                // the whole construct is already flagged above. Its option
                // bodies are nested bodies like a `<branch>`'s: `nested_ctx`
                // keeps every context but a quest's top level, so a `<hub>`
                // there is one refusal, not one more per option line.
                let child_ctx = nested_ctx(doc, ctx);
                for b in h.bodies() {
                    walk_in(b, doc, child_ctx, Some(nk), effect_only, diags);
                }
            }
            Node::On(o) => walk_in(
                &o.body,
                doc,
                nested_ctx(doc, ctx),
                Some(nk),
                effect_only,
                diags,
            ),
            Node::Objective(o) => walk_in(
                &o.body,
                doc,
                nested_ctx(doc, ctx),
                Some(nk),
                effect_only,
                diags,
            ),
            Node::Element(e) => walk_in(
                &e.body,
                doc,
                nested_ctx(doc, ctx),
                Some(nk),
                effect_only,
                diags,
            ),
            // `Timeline`'s clips are `ClipNode` (`Directive`/`Set` only) — a
            // strictly narrower shape than `Node` that cannot carry an
            // inadmissible construct, so there is nothing further to walk.
            Node::Line(_) | Node::Directive(_) | Node::Set(_) | Node::Timeline(_) => {}
            Node::Assert(_) | Node::Retract(_) => {}
        }
    }
}

/// Why `nk` is not admitted at `ctx`: in plain words when a quest construct
/// sits inside another one (T3-17 — `<on>` inside `<on>` is a missing `</on>`
/// far more often than a design) or when content sits at a quest's top level
/// (dsl 0.52.0 §4), else the grammar rule for the context.
fn not_admitted_message(
    doc: DocKind,
    ctx: GrammarContext<'_>,
    nk: NodeKind,
    parent: Option<NodeKind>,
) -> String {
    if nk == NodeKind::Element {
        return "a component block is not admitted here: components belong to a `kind: screen` \
                document"
            .to_string();
    }
    if let GrammarContext::QuestBody { quest } = ctx {
        if !matches!(nk, NodeKind::Hub | NodeKind::Timeline) {
            return format!(
                "{} at the top level of `<quest id=\"{quest}\">` never runs — a quest runs only \
                 its `<on>` handlers and `<objective>` bodies: move it into the `<on event=…>` \
                 or `<objective>` whose moment it belongs to (dsl 0.2.0 §6.7)",
                describe(nk)
            );
        }
    }
    match (doc, nk, parent) {
        (DocKind::Quest, NodeKind::On | NodeKind::Objective, Some(p)) if p == nk => {
            let tag = if nk == NodeKind::On {
                "on"
            } else {
                "objective"
            };
            format!(
                "an `<{tag}>` cannot sit inside another `<{tag}>` — close the first with \
                 `</{tag}>` before this one opens (dsl 0.2.0 §6.7)"
            )
        }
        (DocKind::Quest, NodeKind::On | NodeKind::Objective, Some(p)) => format!(
            "{} cannot sit inside {} — `<on>` and `<objective>` belong at the top level of \
             the `<quest>`; close {} first (dsl 0.2.0 §6.7)",
            describe(nk),
            describe(p),
            describe(p)
        ),
        _ => format!(
            "{} is not admitted here (dsl 0.2.0 §3.3, §6.7): {}",
            describe(nk),
            context_reason(doc, ctx)
        ),
    }
}

/// The context a `<branch>`/`<match>`/`<on>`/`<objective>` child body walks in.
/// Driven ENTIRELY by `doc` (not the incoming `ctx`): `SceneBody` for a scene
/// document — dsl 0.1.0 has no context split, so even a rogue `<on>`/
/// `<objective>` wrongly nested in a scene body still recurses as ordinary
/// scene content — `Emittable` for a quest document (`QuestBody` or
/// already-`Emittable`, both collapse to `Emittable` once nested), and
/// `EntryBody` for a lore document (dsl 0.19.0 §4: a nested `<match>` keeps
/// the entry admission) — except inside a `<beat>` body, which stays
/// `BeatBody` (dsl 0.23.0 §4). This keeps every `(doc, ctx)` pair [`admits`]
/// ever sees consistent with its `debug_assert`.
fn nested_ctx(doc: DocKind, ctx: GrammarContext<'_>) -> GrammarContext<'static> {
    match doc {
        DocKind::Scene => GrammarContext::SceneBody,
        DocKind::Quest => GrammarContext::Emittable,
        DocKind::Lore if ctx == GrammarContext::BeatBody => GrammarContext::BeatBody,
        DocKind::Lore => GrammarContext::EntryBody,
        DocKind::Screen => unreachable!("the story admission walk never starts on a screen"),
    }
}

fn describe(nk: NodeKind) -> &'static str {
    match nk {
        NodeKind::Line => "a content line",
        NodeKind::Directive => "a `::directive`",
        NodeKind::Set => "a `::set`",
        NodeKind::Branch => "a `<branch>`",
        NodeKind::Match => "a `<match>`",
        NodeKind::Hub => "a `<hub>`",
        NodeKind::Timeline => "a `<timeline>`",
        NodeKind::On => "an `<on>`",
        NodeKind::Objective => "an `<objective>`",
        NodeKind::Assert => "an `::assert`",
        NodeKind::Retract => "a `::retract`",
        NodeKind::Element => "a component block",
    }
}

fn context_reason(doc: DocKind, ctx: GrammarContext<'_>) -> &'static str {
    match (doc, ctx) {
        (DocKind::Scene, _) | (DocKind::Lore, GrammarContext::BeatBody) => {
            "the scene grammar admits no `<on>`/`<objective>` (quest-only constructs)"
        }
        (DocKind::Quest, GrammarContext::QuestBody { .. }) => {
            "a quest body forbids `<hub>`/`<timeline>` (dsl 0.2.0 §6.7)"
        }
        (DocKind::Quest, _) => {
            "an emittable body (an `<objective>`/`<on>` arm, or nested `<match>`/`<branch>`) \
             admits no `<hub>`/`<timeline>`/`<on>`/`<objective>` (dsl 0.2.0 §6.7)"
        }
        (DocKind::Lore, _) => {
            "entry bodies are looked up, not played — no choices, staging, or handlers; an \
             entry admits content lines, `<match>`, `::set`, `::assert`, `::retract`, and a \
             plugin directive whose whole behaviour is its declared `effects:` (dsl 0.19.0 \
             §4, dsl 0.27.0 §4)"
        }
        (DocKind::Screen, _) => "a screen body is a tree of components",
    }
}

/// The span a [`Node`] anchors a diagnostic at. `pub(crate)`: the §5.2
/// reachability pass reuses it verbatim for `W-CODE-AFTER-END` so both
/// point at the same byte range for the same node.
pub(crate) fn node_span(node: &Node) -> Span {
    match node {
        Node::Line(l) => l.span,
        Node::Directive(d) => d.span,
        Node::Set(s) => s.span,
        Node::Branch(b) => b.span,
        Node::Match(m) => m.span,
        Node::Hub(h) => h.span,
        Node::Timeline(t) => t.span,
        Node::On(o) => o.span,
        Node::Objective(o) => o.span,
        Node::Assert(a) => a.span,
        Node::Retract(r) => r.span,
        Node::Element(e) => e.span,
    }
}

fn diag(message: String, span: Span) -> Diagnostic {
    Diagnostic {
        code: "E-GRAMMAR-NOT-ADMITTED".to_string(),
        severity: Severity::Error,
        message,
        evidence: None,
        span,
        layer: Layer::Logic,
        fixits: Vec::new(),
        provenance: None,
        covered: Vec::new(),
        related: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn assert_retract_admitted_wherever_set_is() {
        // scene body: admitted
        let scene =
            "---\nkind: scene\ncharacter: x\nseason: 1\nepisode: 1\n---\n## S.\n::assert{ a(b) }\n";
        let (doc, _) = lute_syntax::parse(scene);
        let snap = lute_manifest::snapshot::CapabilitySnapshot::default();
        assert!(check_admission(&doc, DocKind::Scene, &snap).is_empty());
        // <on> arm: admitted; the quest's top level: refused (dsl 0.52.0 §4)
        let quest = "---\nkind: quest\n---\n<quest id=\"q\" title=\"t\" start=\"true\">\n::retract{ a(b) }\n<on event=\"questComplete\">\n::assert{ a(b) }\n</on>\n</quest>\n";
        let (qdoc, _) = lute_syntax::parse(quest);
        let diags = check_admission(&qdoc, DocKind::Quest, &snap);
        let messages: Vec<&str> = diags.iter().map(|d| d.message.as_str()).collect();
        assert_eq!(
            messages,
            ["a `::retract` at the top level of `<quest id=\"q\">` never runs — a quest runs only \
              its `<on>` handlers and `<objective>` bodies: move it into the `<on event=…>` or \
              `<objective>` whose moment it belongs to (dsl 0.2.0 §6.7)"]
        );
    }
}
