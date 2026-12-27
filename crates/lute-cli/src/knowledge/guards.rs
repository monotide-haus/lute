//! The fact-guarded conditions of every document and the atoms each queries.

use std::collections::BTreeSet;
use std::path::Path;

use cel_parser::ast::operators as op;
use lute_check::ProjectBeatKind;
use lute_syntax::ast::{Arm, CelSlot, Choice, Document, Node, Objective, Reward};
use rayon::prelude::*;

use super::pattern::{Pattern, Read};
use super::rel_path;
use crate::DocGroup;

/// One fact-guarded element: what it is, where, its conditions and the
/// atoms they query.
pub(crate) struct Guarded {
    /// ``scene `k` `` / ``entry `id` `` / ``beat `k` `` / ``quest `q` `` /
    /// ``objective `q.o` `` / ``choice `b.c` `` / ``line `@s` `` / …
    pub(crate) name: String,
    /// The source line of a guard inside a body (lines, choices, arms, …).
    pub(crate) line: Option<u32>,
    /// The `--node` handles that select it: its container (a scene key, a
    /// bundle beat key, an entry id, `quest:<id>`), an objective's
    /// `<quest>.<objective>`, a choice's `<container>#<branch>.<choice>`.
    pub(crate) handles: Vec<String>,
    pub(crate) document: String,
    /// `(slot, as authored, after @def expansion)`: `when`, `start`, …
    pub(crate) slots: Vec<(&'static str, String, String)>,
    pub(crate) reads: BTreeSet<Read>,
}

impl Guarded {
    pub(crate) fn label(&self) -> String {
        match self.line {
            Some(n) => format!("{} (line {n})", self.name),
            None => self.name.clone(),
        }
    }
}

/// The atoms a condition queries: the pattern of every `holds(R(…))`,
/// `count(R(…))`, `validAt(R(…), t)`; a `holds` under an odd number of `!`
/// (through `&&`/`||` only) is read negated.
pub(crate) fn queried(raw: &str) -> BTreeSet<Read> {
    use cel_parser::ast::Expr;
    use cel_parser::reference::Val;
    fn walk(expr: &Expr, negated: bool, out: &mut BTreeSet<Read>) {
        match expr {
            Expr::Call(c) => {
                let name = c.func_name.as_str();
                if c.target.is_none() && name == op::LOGICAL_NOT && c.args.len() == 1 {
                    return walk(&c.args[0].expr, !negated, out);
                }
                let keeps =
                    c.target.is_none() && (name == op::LOGICAL_AND || name == op::LOGICAL_OR);
                if c.target.is_none()
                    && matches!(name, "holds" | "count" | "countDistinct" | "validAt")
                {
                    // `countDistinct(P, V…)`: the column variables `V` are
                    // not constants of `P`.
                    let columns: Vec<&str> = if name == "countDistinct" {
                        c.args
                            .iter()
                            .skip(1)
                            .filter_map(|a| match &a.expr {
                                Expr::Ident(s) => Some(s.as_str()),
                                _ => None,
                            })
                            .collect()
                    } else {
                        Vec::new()
                    };
                    if let (Some(Expr::Literal(Val::String(rel))), Some(Expr::List(list))) = (
                        c.args.first().map(|a| &a.expr),
                        c.args.get(1).map(|a| &a.expr),
                    ) {
                        let args = list
                            .elements
                            .iter()
                            .map(|a| match &a.expr {
                                // dsl 0.32.0: `"_"` matches anything and is never a name.
                                Expr::Literal(Val::String(s)) if s != "_" => Some(s.clone()),
                                Expr::Literal(Val::Boolean(b)) => Some(b.to_string()),
                                Expr::Ident(s) if s != "_" => Some(s.clone()),
                                _ => None,
                            })
                            .collect();
                        out.insert(Read {
                            pattern: Pattern {
                                rel: rel.clone(),
                                args,
                            },
                            negated: negated && name == "holds",
                        });
                    } else if let Some(Expr::Call(pattern)) = c.args.first().map(|a| &a.expr) {
                        let args = pattern
                            .args
                            .iter()
                            .map(|a| match &a.expr {
                                Expr::Ident(s) if s != "_" && !columns.contains(&s.as_str()) => {
                                    Some(s.clone())
                                }
                                Expr::Literal(Val::String(s)) if s != "_" => Some(s.clone()),
                                Expr::Literal(Val::Boolean(b)) => Some(b.to_string()),
                                _ => None,
                            })
                            .collect();
                        out.insert(Read {
                            pattern: Pattern {
                                rel: pattern.func_name.clone(),
                                args,
                            },
                            negated: negated && name == "holds",
                        });
                    }
                }
                if let Some(t) = &c.target {
                    walk(&t.expr, false, out);
                }
                for a in &c.args {
                    walk(&a.expr, keeps && negated, out);
                }
            }
            Expr::List(l) => {
                for e in &l.elements {
                    walk(&e.expr, false, out);
                }
            }
            Expr::Select(s) => walk(&s.operand.expr, false, out),
            _ => {}
        }
    }
    let mut out = BTreeSet::new();
    let mut arena = lute_cel::CelArena::default();
    if let Some(root) = lute_cel::parse_slot_marked_refs(&mut arena, raw).and_then(|h| arena.get(h))
    {
        walk(&root.expr, false, &mut out);
    }
    out
}

/// A condition after `@def` expansion in its own document.
fn expanded(slot: &CelSlot, folded: &lute_check::FoldedEnv) -> String {
    let defs = lute_check::DefTable {
        bodies: &folded.def_bodies,
        params: &folded.env.def_params,
    };
    let mut stack = Vec::new();
    lute_check::expand_cel(&slot.raw, &defs, None, &mut stack).unwrap_or_else(|_| slot.raw.clone())
}

/// One document's guard walk: every slot that can hold a condition, in
/// source order, each tagged with the handles of what encloses it.
struct Walk<'a> {
    document: String,
    folded: &'a lute_check::FoldedEnv,
    /// The quest whose body is being walked (objectives name it).
    quest: Option<String>,
    out: Vec<Guarded>,
}

impl Walk<'_> {
    fn push(
        &mut self,
        name: String,
        line: Option<u32>,
        handles: Vec<String>,
        slots: Vec<(&'static str, &CelSlot)>,
    ) {
        let slots: Vec<(&'static str, String, String)> = slots
            .into_iter()
            .filter(|(_, s)| !s.raw.trim().is_empty())
            .map(|(k, s)| (k, s.raw.trim().to_string(), expanded(s, self.folded)))
            .collect();
        self.push_expanded(name, line, handles, slots);
    }

    fn push_expanded(
        &mut self,
        name: String,
        line: Option<u32>,
        handles: Vec<String>,
        slots: Vec<(&'static str, String, String)>,
    ) {
        let reads: BTreeSet<Read> = slots.iter().flat_map(|(_, _, c)| queried(c)).collect();
        if !reads.is_empty() {
            self.out.push(Guarded {
                name,
                line,
                handles,
                document: self.document.clone(),
                slots,
                reads,
            });
        }
    }

    fn body(&mut self, nodes: &[Node], handles: &[String]) {
        for node in nodes {
            match node {
                Node::Line(l) => {
                    if let Some(w) = &l.when {
                        let name = format!("line `@{}`", l.speaker);
                        self.push(name, Some(w.span.line), handles.to_vec(), vec![("when", w)]);
                    }
                }
                Node::Directive(d) => {
                    if let Some(w) = &d.when {
                        let name = format!("`::{}`", d.tag);
                        self.push(name, Some(w.span.line), handles.to_vec(), vec![("when", w)]);
                    }
                }
                Node::Branch(b) => self.choices(&b.choices, Some(&b.id), handles),
                Node::Hub(h) => {
                    self.choices(&h.choices, None, handles);
                    if let Some(r) = &h.on_return {
                        self.body(&r.body, handles);
                    }
                }
                Node::Match(m) => {
                    for arm in &m.arms {
                        match arm {
                            Arm::When { test, body, .. } => {
                                let line = Some(test.span.line);
                                self.push(
                                    "`<when>` arm".to_string(),
                                    line,
                                    handles.to_vec(),
                                    vec![("test", test)],
                                );
                                self.body(body, handles);
                            }
                            Arm::Otherwise { body, .. } => self.body(body, handles),
                        }
                    }
                }
                Node::On(o) => {
                    if let Some(w) = &o.when {
                        let name = format!("`<on {}>` handler", o.event);
                        self.push(name, Some(w.span.line), handles.to_vec(), vec![("when", w)]);
                    }
                    self.body(&o.body, handles);
                }
                Node::Objective(o) => self.objective(o, handles),
                Node::Set(s) => {
                    if let Some(w) = &s.when {
                        let name = format!("`::set` of `{}`", s.path);
                        self.push(name, Some(w.span.line), handles.to_vec(), vec![("when", w)]);
                    }
                }
                Node::Timeline(_) | Node::Assert(_) | Node::Retract(_) => {}
            }
        }
    }

    fn choices(&mut self, choices: &[Choice], branch: Option<&str>, handles: &[String]) {
        for c in choices {
            let local = match branch {
                Some(b) => format!("{b}.{}", c.id),
                None => c.id.clone(),
            };
            let mut inner = handles.to_vec();
            if let Some(container) = handles.first() {
                inner.push(format!("{container}#{local}"));
            }
            if let Some(w) = &c.when {
                self.push(
                    format!("choice `{local}`"),
                    Some(c.span.line),
                    inner.clone(),
                    vec![("when", w)],
                );
            }
            self.body(&c.body, &inner);
        }
    }

    fn rewards(&mut self, rewards: &[Reward], handles: &[String]) {
        for r in rewards {
            if let Some(w) = &r.when {
                let name = format!("reward `{}`", r.kind);
                self.push(name, Some(r.span.line), handles.to_vec(), vec![("when", w)]);
            }
        }
    }

    fn objective(&mut self, o: &Objective, handles: &[String]) {
        let quest = self.quest.clone().unwrap_or_default();
        let id = format!("{quest}.{}", o.id);
        let mut inner = vec![id.clone()];
        inner.extend(handles.iter().cloned());
        let mut slots = vec![("done", &o.done)];
        slots.extend(o.visible_when.iter().map(|s| ("visibleWhen", s)));
        slots.extend(o.by.iter().map(|s| ("by", s)));
        slots.extend(o.until.iter().map(|s| ("until", s)));
        self.push(format!("objective `{id}`"), None, inner.clone(), slots);
        self.rewards(&o.rewards, &inner);
        self.body(&o.body, &inner);
    }
}

/// A scene document's frontmatter `when:` as authored.
fn frontmatter_when(doc: &Document) -> Option<String> {
    let meta = yaml_serde::from_str::<yaml_serde::Mapping>(&doc.meta.raw_yaml).ok()?;
    meta.get(yaml_serde::Value::String("when".into()))?
        .as_str()
        .map(|s| s.trim().to_string())
}

/// Every fact-guarded element of one root, grouped by document (file
/// order), each document in source order: the scene beat's `when:`, the
/// scene body, entries and bundle beats (each guard, then its body), then
/// quests (`start`/`fail`, rewards, objectives, handlers).
pub(crate) fn guarded(
    root: &Path,
    group: &DocGroup,
    docs: &[lute_check::ProjectDoc<'_>],
) -> Vec<Guarded> {
    let foldeds: Vec<&lute_check::FoldedEnv> = group.iter().map(|(_, _, f)| f).collect();
    let beats = lute_check::project_beats(docs, &foldeds);
    // Each document's scene beats, in `beats` order — the `filter` a scan per
    // document used to rebuild.
    let mut scene_beats: std::collections::HashMap<&Path, Vec<&lute_check::ProjectBeat>> =
        std::collections::HashMap::new();
    for b in beats.iter().filter(|b| b.kind == ProjectBeatKind::Scene) {
        scene_beats.entry(b.path).or_default().push(b);
    }
    // Every document walks independently: in parallel, concatenated in walk order.
    let per_doc: Vec<Vec<Guarded>> = group
        .par_iter()
        .map(|(path, doc, folded)| {
            let mut w = Walk {
                document: rel_path(root, path),
                folded,
                quest: None,
                out: Vec::new(),
            };
            for b in scene_beats.get(path.as_path()).into_iter().flatten() {
                if let Some(when) = &b.when {
                    let authored = frontmatter_when(doc).unwrap_or_else(|| when.clone());
                    w.push_expanded(
                        b.name(),
                        None,
                        vec![b.id.clone()],
                        vec![("when", authored, when.clone())],
                    );
                }
            }
            let scene: Vec<String> = lute_check::connectivity::scene_key(&folded.typed)
                .into_iter()
                .collect();
            for shot in &doc.sections {
                w.body(&shot.body, &scene);
            }
            // Entries and bundle beats interleave in source order.
            enum Top<'d> {
                Entry(&'d lute_syntax::ast::Entry),
                Beat(&'d lute_syntax::ast::BundleBeat),
            }
            let mut tops: Vec<(usize, Top<'_>)> = doc
                .entries
                .iter()
                .map(|e| (e.span.byte_start, Top::Entry(e)))
                .chain(doc.beats.iter().map(|b| (b.span.byte_start, Top::Beat(b))))
                .collect();
            tops.sort_by_key(|(at, _)| *at);
            let bundle = lute_check::connectivity::bundle_id(&folded.typed);
            for (_, top) in tops {
                match top {
                    Top::Entry(e) => {
                        let handles = vec![e.id.clone()];
                        if let Some(when) = &e.when {
                            w.push(
                                format!("entry `{}`", e.id),
                                None,
                                handles.clone(),
                                vec![("when", when)],
                            );
                        }
                        w.body(&e.body, &handles);
                    }
                    Top::Beat(b) => {
                        let key = match &bundle {
                            Some(d) => lute_check::bundle_beat_key(d, &b.id),
                            None => b.id.clone(),
                        };
                        let handles = vec![key.clone()];
                        if let Some(when) = &b.when {
                            w.push(
                                format!("beat `{key}`"),
                                None,
                                handles.clone(),
                                vec![("when", when)],
                            );
                        }
                        w.body(&b.body, &handles);
                    }
                }
            }
            for q in &doc.quests {
                let handles = vec![format!("quest:{}", q.id)];
                let slots: Vec<(&'static str, &CelSlot)> = q
                    .start
                    .iter()
                    .map(|s| ("start", s))
                    .chain(q.fail.iter().map(|s| ("fail", s)))
                    .collect();
                w.push(format!("quest `{}`", q.id), None, handles.clone(), slots);
                w.rewards(&q.rewards, &handles);
                w.quest = Some(q.id.clone());
                w.body(&q.body, &handles);
                w.quest = None;
            }
            w.out
        })
        .collect();
    per_doc.into_iter().flatten().collect()
}
