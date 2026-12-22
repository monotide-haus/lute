//! Shared CEL-slot traversal — the single source of truth for "every [`CelSlot`]
//! in a [`Document`], in deterministic pre-order".
//!
//! [`for_each_cel_slot`] / [`for_each_cel_slot_mut`] visit every slot exactly
//! once, in the order downstream passes rely on: `lute-cel::fill` assigns each
//! visited slot a monotonic [`lute_core_span::StableId`] (1, 2, 3, … in this
//! order), and the LSP feature layer collects the same set. Because both consume
//! this one walk, adding a slot-bearing AST node is a single-site change here
//! instead of a hunt through every recursive matcher.
//!
//! ## Canonical pre-order (per shot body, per node in source order)
//! - [`Node::Line`] → `when` (if any), then each `AttrValue::Ref` slot in
//!   `attrs` order. [`Node::Directive`] → `when` (if any — `::jump`, dsl
//!   0.12.0; any directive, dsl 0.26.0 §4), then each `AttrValue::Ref` slot
//!   in `attrs` order.
//! - [`Node::Set`] → `expr`; then `when` (if any, dsl 0.24.0 §1).
//! - [`Node::Branch`] → `attrs` refs; then per `choice`: `choice.when` (if any),
//!   `choice.attrs` refs, then recurse `choice.body`.
//! - [`Node::Match`] → `subject`; then per arm: `When{test, body}` → `test` then
//!   recurse `body`; `Otherwise{body}` → recurse `body`.
//! - [`Node::Timeline`] → `duration` (if any); then per track, per clip:
//!   `ClipNode::Directive` → attr refs; `ClipNode::Set` → `expr`.
//! - [`Node::Objective`] → `done`; `when` (if any); `by` (if any, dsl
//!   0.23.0 §2); `until` (if any, dsl 0.24.0 §2.1); `attrs` refs; then `body`.
//! - [`Node::On`] → `when` (if any); `attrs` refs; then `body`.
//! - [`Node::Assert`] / [`Node::Retract`] → `when` (if any, dsl 0.26.0 §4);
//!   the args are compile-time-ground (0.3.0 T2).
//! - [`Node::Element`] → `when` (if any); `attrs` refs; then `body`.
//!
//! ## Document-level order (dsl 0.2.0, 0.19.0, 0.23.0)
//! Every `shot.body` (as above), THEN the `doc.screen` nodes, THEN every
//! `quest` in `doc.quests`, THEN every `entry` in `doc.entries`, THEN every
//! bundle `beat` in `doc.beats`.
//! Per [`Quest`]: `start` (if any), `fail` (if any), `attrs` refs, then
//! `body`. Per [`Entry`] and [`BundleBeat`]: `when` (if any), `attrs` refs,
//! then `body`.
//! Only `AttrValue::Ref(slot)` attrs are slots; bare/other attr values are not.
//! This order MUST stay byte-identical to what `lute-cel::fill` historically
//! walked — the StableId sequence (and thus determinism, goldens, examples) rides
//! on it.

use crate::ast::{
    Arm, Attr, AttrValue, Branch, BundleBeat, CelSlot, ClipNode, Directive, Document, Entry, Hub,
    Line, Match, Node, Objective, On, Quest, Reward, Timeline,
};

/// Visit every [`CelSlot`] in `doc` in the canonical pre-order, borrowing each.
///
/// The slot references share `doc`'s lifetime, so a caller may collect them into a
/// `Vec<&CelSlot>`.
pub fn for_each_cel_slot<'a>(doc: &'a Document, f: &mut impl FnMut(&'a CelSlot)) {
    for shot in &doc.sections {
        body(&shot.body, f);
    }
    body(&doc.screen, f);
    for q in &doc.quests {
        quest(q, f);
    }
    for e in &doc.entries {
        entry(e, f);
    }
    for b in &doc.beats {
        bundle_beat(b, f);
    }
}

fn attrs<'a>(attrs: &'a [Attr], f: &mut impl FnMut(&'a CelSlot)) {
    for attr in attrs {
        if let AttrValue::Ref(slot) = &attr.value {
            f(slot);
        }
    }
}

fn body<'a>(nodes: &'a [Node], f: &mut impl FnMut(&'a CelSlot)) {
    for n in nodes {
        node(n, f);
    }
}

fn node<'a>(n: &'a Node, f: &mut impl FnMut(&'a CelSlot)) {
    match n {
        Node::Line(l) => line(l, f),
        Node::Directive(d) => directive(d, f),
        Node::Set(s) => {
            f(&s.expr);
            if let Some(w) = &s.when {
                f(w);
            }
        }
        Node::Branch(b) => branch(b, f),
        Node::Match(m) => match_node(m, f),
        Node::Timeline(t) => timeline(t, f),
        Node::Hub(h) => hub(h, f),
        Node::Objective(o) => objective(o, f),
        Node::On(o) => on(o, f),
        Node::Assert(a) => {
            if let Some(w) = &a.when {
                f(w);
            }
        }
        Node::Retract(r) => {
            if let Some(w) = &r.when {
                f(w);
            }
        }
        Node::Element(e) => {
            if let Some(w) = &e.when {
                f(w);
            }
            attrs(&e.attrs, f);
            body(&e.body, f);
        }
    }
}

fn line<'a>(l: &'a Line, f: &mut impl FnMut(&'a CelSlot)) {
    if let Some(w) = &l.when {
        f(w);
    }
    attrs(&l.attrs, f);
}

fn directive<'a>(d: &'a Directive, f: &mut impl FnMut(&'a CelSlot)) {
    if let Some(w) = &d.when {
        f(w);
    }
    attrs(&d.attrs, f);
}

fn branch<'a>(b: &'a Branch, f: &mut impl FnMut(&'a CelSlot)) {
    attrs(&b.attrs, f);
    for choice in &b.choices {
        if let Some(when) = &choice.when {
            f(when);
        }
        attrs(&choice.attrs, f);
        body(&choice.body, f);
    }
}

fn hub<'a>(h: &'a Hub, f: &mut impl FnMut(&'a CelSlot)) {
    attrs(&h.attrs, f);
    for choice in &h.choices {
        if let Some(when) = &choice.when {
            f(when);
        }
        attrs(&choice.attrs, f);
        body(&choice.body, f);
    }
    if let Some(r) = &h.on_return {
        attrs(&r.attrs, f);
        body(&r.body, f);
    }
}

fn quest<'a>(q: &'a Quest, f: &mut impl FnMut(&'a CelSlot)) {
    if let Some(s) = &q.start {
        f(s);
    }
    if let Some(fl) = &q.fail {
        f(fl);
    }
    if let Some(r) = &q.rearm {
        f(r);
    }
    attrs(&q.attrs, f);
    body(&q.body, f);
    // dsl 0.16.0 §2: quest-level reward `when` slots come AFTER the body,
    // in declaration order. `reward` is an owner field, not a `Node`, so it
    // rides here rather than through `body`.
    for r in &q.rewards {
        reward(r, f);
    }
}

fn entry<'a>(e: &'a Entry, f: &mut impl FnMut(&'a CelSlot)) {
    if let Some(w) = &e.when {
        f(w);
    }
    if let Some(s) = &e.spent_by {
        f(s);
    }
    attrs(&e.attrs, f);
    body(&e.body, f);
}

fn bundle_beat<'a>(b: &'a BundleBeat, f: &mut impl FnMut(&'a CelSlot)) {
    if let Some(w) = &b.when {
        f(w);
    }
    if let Some(s) = &b.spent_by {
        f(s);
    }
    attrs(&b.attrs, f);
    body(&b.body, f);
}

fn objective<'a>(o: &'a Objective, f: &mut impl FnMut(&'a CelSlot)) {
    f(&o.done);
    if let Some(w) = &o.visible_when {
        f(w);
    }
    if let Some(b) = &o.by {
        f(b);
    }
    if let Some(u) = &o.until {
        f(u);
    }
    attrs(&o.attrs, f);
    body(&o.body, f);
    // dsl 0.16.0 §2: objective-level reward `when` slots come AFTER
    // `when`/`done` and the body, in declaration order.
    for r in &o.rewards {
        reward(r, f);
    }
}

fn reward<'a>(r: &'a Reward, f: &mut impl FnMut(&'a CelSlot)) {
    if let Some(w) = &r.when {
        f(w);
    }
    attrs(&r.attrs, f);
}

fn on<'a>(o: &'a On, f: &mut impl FnMut(&'a CelSlot)) {
    if let Some(w) = &o.when {
        f(w);
    }
    attrs(&o.attrs, f);
    body(&o.body, f);
}

fn match_node<'a>(m: &'a Match, f: &mut impl FnMut(&'a CelSlot)) {
    f(&m.subject);
    for arm in &m.arms {
        match arm {
            Arm::When { test, body: b, .. } => {
                f(test);
                body(b, f);
            }
            Arm::Otherwise { body: b, .. } => body(b, f),
        }
    }
}

fn timeline<'a>(t: &'a Timeline, f: &mut impl FnMut(&'a CelSlot)) {
    if let Some(dur) = &t.duration {
        f(dur);
    }
    for track in &t.tracks {
        for clip in &track.clips {
            match &clip.node {
                ClipNode::Directive(d) => attrs(&d.attrs, f),
                ClipNode::Set(s) => f(&s.expr),
            }
        }
    }
}

/// Visit every [`CelSlot`] in `doc` mutably, in the same canonical pre-order.
///
/// The closure sees one slot at a time (never an escaping borrow), so it can
/// rewrite each in place — this is how `lute-cel::fill` stamps `StableId`s and
/// records parse results.
pub fn for_each_cel_slot_mut(doc: &mut Document, f: &mut impl FnMut(&mut CelSlot)) {
    for shot in &mut doc.sections {
        body_mut(&mut shot.body, f);
    }
    body_mut(&mut doc.screen, f);
    for q in &mut doc.quests {
        quest_mut(q, f);
    }
    for e in &mut doc.entries {
        entry_mut(e, f);
    }
    for b in &mut doc.beats {
        bundle_beat_mut(b, f);
    }
}

fn attrs_mut(attrs: &mut [Attr], f: &mut impl FnMut(&mut CelSlot)) {
    for attr in attrs {
        if let AttrValue::Ref(slot) = &mut attr.value {
            f(slot);
        }
    }
}

fn body_mut(nodes: &mut [Node], f: &mut impl FnMut(&mut CelSlot)) {
    for n in nodes {
        node_mut(n, f);
    }
}

fn node_mut(n: &mut Node, f: &mut impl FnMut(&mut CelSlot)) {
    match n {
        Node::Line(l) => line_mut(l, f),
        Node::Directive(d) => directive_mut(d, f),
        Node::Set(s) => {
            f(&mut s.expr);
            if let Some(w) = &mut s.when {
                f(w);
            }
        }
        Node::Branch(b) => branch_mut(b, f),
        Node::Match(m) => match_node_mut(m, f),
        Node::Timeline(t) => timeline_mut(t, f),
        Node::Hub(h) => hub_mut(h, f),
        Node::Objective(o) => objective_mut(o, f),
        Node::On(o) => on_mut(o, f),
        Node::Assert(a) => {
            if let Some(w) = &mut a.when {
                f(w);
            }
        }
        Node::Retract(r) => {
            if let Some(w) = &mut r.when {
                f(w);
            }
        }
        Node::Element(e) => {
            if let Some(w) = &mut e.when {
                f(w);
            }
            attrs_mut(&mut e.attrs, f);
            body_mut(&mut e.body, f);
        }
    }
}

fn line_mut(l: &mut Line, f: &mut impl FnMut(&mut CelSlot)) {
    if let Some(w) = &mut l.when {
        f(w);
    }
    attrs_mut(&mut l.attrs, f);
}

fn directive_mut(d: &mut Directive, f: &mut impl FnMut(&mut CelSlot)) {
    if let Some(w) = &mut d.when {
        f(w);
    }
    attrs_mut(&mut d.attrs, f);
}

fn branch_mut(b: &mut Branch, f: &mut impl FnMut(&mut CelSlot)) {
    attrs_mut(&mut b.attrs, f);
    for choice in &mut b.choices {
        if let Some(when) = &mut choice.when {
            f(when);
        }
        attrs_mut(&mut choice.attrs, f);
        body_mut(&mut choice.body, f);
    }
}

fn hub_mut(h: &mut Hub, f: &mut impl FnMut(&mut CelSlot)) {
    attrs_mut(&mut h.attrs, f);
    for choice in &mut h.choices {
        if let Some(when) = &mut choice.when {
            f(when);
        }
        attrs_mut(&mut choice.attrs, f);
        body_mut(&mut choice.body, f);
    }
    if let Some(r) = &mut h.on_return {
        attrs_mut(&mut r.attrs, f);
        body_mut(&mut r.body, f);
    }
}

fn quest_mut(q: &mut Quest, f: &mut impl FnMut(&mut CelSlot)) {
    if let Some(s) = &mut q.start {
        f(s);
    }
    if let Some(fl) = &mut q.fail {
        f(fl);
    }
    if let Some(r) = &mut q.rearm {
        f(r);
    }
    attrs_mut(&mut q.attrs, f);
    body_mut(&mut q.body, f);
    for r in &mut q.rewards {
        reward_mut(r, f);
    }
}

fn entry_mut(e: &mut Entry, f: &mut impl FnMut(&mut CelSlot)) {
    if let Some(w) = &mut e.when {
        f(w);
    }
    if let Some(s) = &mut e.spent_by {
        f(s);
    }
    attrs_mut(&mut e.attrs, f);
    body_mut(&mut e.body, f);
}

fn bundle_beat_mut(b: &mut BundleBeat, f: &mut impl FnMut(&mut CelSlot)) {
    if let Some(w) = &mut b.when {
        f(w);
    }
    if let Some(s) = &mut b.spent_by {
        f(s);
    }
    attrs_mut(&mut b.attrs, f);
    body_mut(&mut b.body, f);
}

fn objective_mut(o: &mut Objective, f: &mut impl FnMut(&mut CelSlot)) {
    f(&mut o.done);
    if let Some(w) = &mut o.visible_when {
        f(w);
    }
    if let Some(b) = &mut o.by {
        f(b);
    }
    if let Some(u) = &mut o.until {
        f(u);
    }
    attrs_mut(&mut o.attrs, f);
    body_mut(&mut o.body, f);
    for r in &mut o.rewards {
        reward_mut(r, f);
    }
}

fn reward_mut(r: &mut Reward, f: &mut impl FnMut(&mut CelSlot)) {
    if let Some(w) = &mut r.when {
        f(w);
    }
    attrs_mut(&mut r.attrs, f);
}

fn on_mut(o: &mut On, f: &mut impl FnMut(&mut CelSlot)) {
    if let Some(w) = &mut o.when {
        f(w);
    }
    attrs_mut(&mut o.attrs, f);
    body_mut(&mut o.body, f);
}

fn match_node_mut(m: &mut Match, f: &mut impl FnMut(&mut CelSlot)) {
    f(&mut m.subject);
    for arm in &mut m.arms {
        match arm {
            Arm::When { test, body: b, .. } => {
                f(test);
                body_mut(b, f);
            }
            Arm::Otherwise { body: b, .. } => body_mut(b, f),
        }
    }
}

fn timeline_mut(t: &mut Timeline, f: &mut impl FnMut(&mut CelSlot)) {
    if let Some(dur) = &mut t.duration {
        f(dur);
    }
    for track in &mut t.tracks {
        for clip in &mut track.clips {
            match &mut clip.node {
                ClipNode::Directive(d) => attrs_mut(&mut d.attrs, f),
                ClipNode::Set(s) => f(&mut s.expr),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{for_each_cel_slot, for_each_cel_slot_mut};
    use crate::ast::{
        Arm, Attr, AttrValue, Branch, CelKind, CelSlot, Choice, Clip, ClipNode, Directive,
        Document, Line, Match, Meta, Node, Section, Set, Timeline, Track, TrackKey,
    };
    use lute_core_span::{Span, StableId};

    fn span() -> Span {
        Span {
            byte_start: 0,
            byte_end: 0,
            line: 1,
            column: 1,
            utf16_range: (0, 0),
        }
    }

    /// A `@ref` slot carrying `raw` as its marker.
    fn slot(raw: &str) -> CelSlot {
        CelSlot::raw(CelKind::AttrValue, raw.to_string(), span())
    }

    /// An attribute whose value is a `@ref` slot marked `raw`.
    fn ref_attr(key: &str, raw: &str) -> Attr {
        Attr {
            key: key.to_string(),
            value: AttrValue::Ref(slot(raw)),
            value_span: span(),
            span: span(),
        }
    }

    /// A non-slot attribute (bare string) — must be skipped by the walk.
    fn str_attr(key: &str, val: &str) -> Attr {
        Attr {
            key: key.to_string(),
            value: AttrValue::Str(val.to_string()),
            value_span: span(),
            span: span(),
        }
    }

    fn set_node(path: &str, raw: &str) -> Node {
        Node::Set(Set {
            path: path.to_string(),
            path_span: span(),
            op: "=".to_string(),
            expr: slot(raw),
            span: span(),
            when: None,
        })
    }

    /// Build a single-shot document exercising every slot-bearing location, with
    /// each slot's `raw` set to "s0".."s17" in the exact expected pre-order.
    fn rich_doc() -> Document {
        let body = vec![
            // Line: a non-slot attr, then two @ref attrs -> s0, s1.
            Node::Line(Line {
                speaker: "narrator".to_string(),
                attrs: vec![
                    str_attr("style", "bold"),
                    ref_attr("mood", "s0"),
                    ref_attr("focus", "s1"),
                ],
                when: None,
                text: "hi".to_string(),
                text_span: span(),
                interps: Vec::new(),
                inline: Vec::new(),
                span: span(),
            }),
            // Directive: one @ref attr -> s2, plus a non-slot attr.
            Node::Directive(Directive {
                tag: "camera".to_string(),
                attrs: vec![ref_attr("cue", "s2"), str_attr("x", "y")],
                when: None,
                span: span(),
            }),
            // Top-level Set -> s3.
            set_node("scene.a", "s3"),
            // Branch: attrs ref s4; choice A (when s5, attr s6, body Set s7);
            //         choice B (no when, attr s8, body Line ref s9).
            Node::Branch(Branch {
                id: "b".to_string(),
                id_span: span(),
                attrs: vec![ref_attr("flag", "s4")],
                choices: vec![
                    Choice {
                        id: "cA".to_string(),
                        id_span: span(),
                        text: "A".to_string(),
                        text_span: span(),
                        when: Some(slot("s5")),
                        attrs: vec![ref_attr("pick", "s6")],
                        body: vec![set_node("scene.b", "s7")],
                        span: span(),
                    },
                    Choice {
                        id: "cB".to_string(),
                        id_span: span(),
                        text: "B".to_string(),
                        text_span: span(),
                        when: None,
                        attrs: vec![ref_attr("pick", "s8")],
                        body: vec![Node::Line(Line {
                            speaker: "narrator".to_string(),
                            attrs: vec![ref_attr("mood", "s9")],
                            when: None,
                            text: String::new(),
                            text_span: span(),
                            interps: Vec::new(),
                            inline: Vec::new(),
                            span: span(),
                        })],
                        span: span(),
                    },
                ],
                span: span(),
            }),
            // Match: subject s10; When (test s11, body Set s12); Otherwise (body Directive ref s13).
            Node::Match(Match {
                subject: slot("s10"),
                attrs: Vec::new(),
                arms: vec![
                    Arm::When {
                        attrs: Vec::new(),
                        is: None,
                        test: slot("s11"),
                        body: vec![set_node("scene.c", "s12")],
                        span: span(),
                    },
                    Arm::Otherwise {
                        attrs: Vec::new(),
                        body: vec![Node::Directive(Directive {
                            tag: "fx".to_string(),
                            attrs: vec![ref_attr("k", "s13")],
                            when: None,
                            span: span(),
                        })],
                        span: span(),
                    },
                ],
                span: span(),
            }),
            // Timeline: duration s14; clip Directive attrs s15,s16; clip Set s17.
            Node::Timeline(Timeline {
                duration: Some(slot("s14")),
                tracks: vec![Track {
                    key: TrackKey::Channel("fg".to_string()),
                    clips: vec![
                        Clip {
                            node: ClipNode::Directive(Directive {
                                tag: "cg".to_string(),
                                attrs: vec![ref_attr("a", "s15"), ref_attr("b", "s16")],
                                when: None,
                                span: span(),
                            }),
                            at: None,
                            span: span(),
                        },
                        Clip {
                            node: ClipNode::Set(Set {
                                path: "scene.e".to_string(),
                                path_span: span(),
                                op: "=".to_string(),
                                expr: slot("s17"),
                                span: span(),
                                when: None,
                            }),
                            at: None,
                            span: span(),
                        },
                    ],
                    span: span(),
                }],
                span: span(),
            }),
        ];
        Document {
            meta: Meta {
                raw_yaml: String::new(),
                span: span(),
            },
            sections: vec![Section {
                heading: "Section 1.".to_string(),
                id: None,
                body,
                span: span(),
            }],
            quests: Vec::new(),
            entries: Vec::new(),
            beats: Vec::new(),
            screen: Vec::new(),
            span: span(),
        }
    }

    /// The pre-order the walk MUST yield: s0..s17.
    fn expected() -> Vec<String> {
        (0..18).map(|i| format!("s{i}")).collect()
    }

    #[test]
    fn for_each_cel_slot_visits_canonical_preorder() {
        let doc = rich_doc();
        let mut seen = Vec::new();
        for_each_cel_slot(&doc, &mut |s| seen.push(s.raw.clone()));
        assert_eq!(seen, expected());
    }

    #[test]
    fn for_each_cel_slot_mut_visits_same_order_and_can_mutate() {
        let mut doc = rich_doc();
        let mut order = Vec::new();
        let mut n = 0u64;
        for_each_cel_slot_mut(&mut doc, &mut |s| {
            n += 1;
            s.id = StableId(n);
            order.push(s.raw.clone());
        });
        assert_eq!(order, expected(), "mut walk visits the same pre-order");
        assert_eq!(n, 18, "every slot is visited exactly once");

        // Re-walk immutably: ids were assigned 1..=18 in the pre-order.
        let mut ids = Vec::new();
        for_each_cel_slot(&doc, &mut |s| ids.push(s.id.0));
        assert_eq!(ids, (1..=18).collect::<Vec<u64>>());
    }

    #[test]
    fn both_walks_visit_the_slots_of_a_screen() {
        let (mut doc, diags) = crate::parse(
            "---\nkind: screen\n---\n<column when=\"data.a\">\n::text{text=\"x\" when=\"data.b\"}\n\
             <match subject=\"data.c\">\n<when is=\"1\">\n::text{text=@d}\n</when>\n</match>\n\
             </column>\n",
        );
        assert!(diags.is_empty(), "{diags:?}");
        let mut read = Vec::new();
        for_each_cel_slot(&doc, &mut |s| read.push(s.raw.clone()));
        // The empty slot is the arm's guard, which `is=` leaves unwritten.
        assert_eq!(read, ["data.a", "data.b", "data.c", "", "@d"]);
        let mut written = Vec::new();
        for_each_cel_slot_mut(&mut doc, &mut |s| written.push(s.raw.clone()));
        assert_eq!(written, read);
    }

    #[test]
    fn quest_slots_visited_in_canonical_order() {
        // dsl 0.16.0 §2: an objective-level `<reward when=…/>` slot is
        // visited AFTER the objective's own `done`/`when`/body, and every
        // quest-level `<reward when=…/>` slot AFTER `<on>` bodies — all in
        // declaration order.
        let (doc, _) = crate::parse(
            "<quest id=\"q\" start=\"run.s\" fail=\"run.f\">\n\
             <objective id=\"o\" done=\"run.d\" visibleWhen=\"run.w\">\n\
             <reward kind=\"gold\" when=\"run.rk\"/>\n\
             </objective>\n\
             <on event=\"questComplete\" when=\"run.g\">\n@x: hi\n</on>\n\
             <reward kind=\"loot\" when=\"run.rq\"/>\n\
             </quest>\n",
        );
        let mut raws: Vec<String> = Vec::new();
        super::for_each_cel_slot(&doc, &mut |s| raws.push(s.raw.clone()));
        assert_eq!(
            raws,
            vec!["run.s", "run.f", "run.d", "run.w", "run.rk", "run.g", "run.rq"]
        );
    }

    #[test]
    fn entry_slots_visited_after_quests_in_document_order() {
        // dsl 0.19.0: entries come after every quest, each entry's `when`
        // before its body, entries in document order — even when an entry
        // precedes a quest in the source.
        let (doc, _) = crate::parse(
            "<entry id=\"e1\" when=\"run.e1\">\n\
             <match subject=\"run.m\">\n<when is=\"true\">\n@x: a\n</when>\n</match>\n\
             </entry>\n\
             <quest id=\"q\" start=\"run.s\">\n</quest>\n\
             <entry id=\"e2\">\n::set{run.k = run.v}\n</entry>\n",
        );
        let mut raws: Vec<String> = Vec::new();
        super::for_each_cel_slot(&doc, &mut |s| raws.push(s.raw.clone()));
        // The `is=` arm's `test` is the synthesized empty slot.
        assert_eq!(raws, vec!["run.s", "run.e1", "run.m", "", "run.v"]);
    }
}
