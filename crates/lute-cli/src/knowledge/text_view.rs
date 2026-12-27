//! The text view: each guard's reads traced to their producers as a tree.

use std::collections::{BTreeMap, BTreeSet};
use std::process::ExitCode;

use lute_check::RelVocab;
use lute_syntax::datalog::{BodyLiteral, RuleTerm};

use super::defeat::{Defeat, defeat_ways, defeated_when, matching, negated, never_produced};
use super::derivation::{Subst, count_text, rule_at};
use super::pattern::{Pattern, Read, concludes, rule_args};
use super::producers::producer_line;
use super::{RootKnowledge, collect, select};
use crate::ByRoot;
use crate::envelope::{self, CliError};

/// Defeating facts printed per negated premise; the rest are counted.
const DEFEAT_SHOWN: usize = 3;

/// An entity-kind atom (`suitor(sol)`) as a premise: membership, never a
/// fact — whether the member belongs, or the kind's members when the
/// argument is unbound. `negated`: read under `not`.
fn kind_membership(p: &Pattern, vocab: &RelVocab, negated: bool) -> String {
    use lute_manifest::relations::KindShape;
    let members = match vocab.kinds.get(&p.rel).map(|d| &d.shape) {
        Some(KindShape::Members(ms)) => Some(ms.as_slice()),
        _ => None,
    };
    let kind = format!("entity kind `{}`", p.rel);
    match (p.args.as_slice(), members) {
        ([Some(id)], Some(ms)) => {
            let member = ms.contains(id);
            let verdict = match (member, negated) {
                (true, false) => "",
                (true, true) => " — never holds",
                (false, false) => " — never holds",
                (false, true) => " — always holds",
            };
            let is = if member {
                "is a member"
            } else {
                "is not a member"
            };
            format!("{kind}; {id} {is}{verdict}")
        }
        ([Some(id)], None) => format!("{kind} (open — holds when the engine registers {id})"),
        (_, Some(ms)) => format!("{kind} (members: {})", ms.join(", ")),
        (_, None) => format!("{kind} (open — the engine registers its members)"),
    }
}

/// What a rule's `cel()` premise reads: the state paths it names.
fn guard_reads(cel: &str) -> String {
    use cel_parser::ast::Expr;
    /// A pure `Ident`/`Select` chain as a dotted path.
    fn path(expr: &Expr) -> Option<String> {
        match expr {
            Expr::Ident(s) => Some(s.clone()),
            Expr::Select(s) => Some(format!("{}.{}", path(&s.operand.expr)?, s.field)),
            _ => None,
        }
    }
    fn walk(expr: &Expr, out: &mut BTreeSet<String>) {
        if let Some(p) = path(expr) {
            let root = p.split('.').next().unwrap_or_default();
            if p.contains('.')
                && matches!(
                    root,
                    "scene" | "run" | "user" | "app" | "quest" | "entry" | "prev" | "clock"
                )
            {
                out.insert(p);
            }
            return;
        }
        match expr {
            Expr::Call(c) => {
                if let Some(t) = &c.target {
                    walk(&t.expr, out);
                }
                for a in &c.args {
                    walk(&a.expr, out);
                }
            }
            Expr::List(l) => {
                for e in &l.elements {
                    walk(&e.expr, out);
                }
            }
            Expr::Select(s) => walk(&s.operand.expr, out),
            _ => {}
        }
    }
    let mut paths = BTreeSet::new();
    let mut arena = lute_cel::CelArena::default();
    if let Some(root) = lute_cel::parse_slot_marked_refs(&mut arena, cel).and_then(|h| arena.get(h))
    {
        walk(&root.expr, &mut paths);
    }
    if paths.is_empty() {
        "state condition, decided at run time".to_string()
    } else {
        format!(
            "state condition on {}, decided at run time",
            paths.into_iter().collect::<Vec<_>>().join(", ")
        )
    }
}

/// Where a derived atom's rules were printed: the element and its document.
#[derive(Clone, PartialEq)]
struct Here {
    label: String,
    document: String,
}

/// Prints the knowledge trees of one root. A derived atom's rules are
/// printed the first time it is reached; every later mention references
/// that place instead of re-expanding (T3-1).
struct Tracer<'a> {
    k: &'a RootKnowledge,
    /// Derived atoms already expanded -> the element that expanded them.
    expanded: BTreeMap<Pattern, Here>,
}

impl Tracer<'_> {
    /// Print `p` (read positively, or negated with its defeaters) and, when
    /// derived and not yet expanded, each rule that can conclude it with
    /// its premises — the head's variables bound by `p` — traced
    /// recursively. `here` names the element being traced.
    fn trace(
        &mut self,
        out: &mut String,
        p: &Pattern,
        neg: Option<Defeat>,
        depth: usize,
        here: &Here,
    ) {
        let k = self.k;
        let pad = "  ".repeat(depth + 3);
        let rules: Vec<_> = k
            .vocab
            .rules
            .iter()
            .filter(|r| concludes(p, &r.rule.head))
            .collect();
        let seen = if rules.is_empty() {
            None
        } else {
            self.expanded.get(p).cloned()
        };
        let reference = match &seen {
            Some(w) if w == here => " — traced above".to_string(),
            Some(w) if w.document == here.document => format!(" — traced above under {}", w.label),
            Some(w) => format!(" — traced above under {} in {}", w.label, w.document),
            None => String::new(),
        };
        match &neg {
            None if k.vocab.kinds.contains_key(&p.rel)
                && !k.vocab.relations.contains_key(&p.rel) =>
            {
                outln!(
                    out,
                    "{pad}{} — {}",
                    p.text(),
                    kind_membership(p, &k.vocab, false)
                );
                return;
            }
            None => outln!(
                out,
                "{pad}{} — {}{reference}",
                p.text(),
                producer_line(p, &k.vocab, &k.asserted)
            ),
            Some(Ok(facts)) if facts.is_empty() => {
                outln!(
                    out,
                    "{pad}not {} — always holds ({}) — cannot be defeated",
                    p.text(),
                    never_produced(p, k)
                );
                return;
            }
            Some(Ok(facts)) => {
                outln!(
                    out,
                    "{pad}not {} — holds unless defeated{reference}",
                    p.text()
                );
                for g in facts.iter().take(DEFEAT_SHOWN) {
                    outln!(out, "{pad}  {}", defeated_when(g, k));
                }
                if facts.len() > DEFEAT_SHOWN {
                    outln!(
                        out,
                        "{pad}  … and {} more defeating facts",
                        facts.len() - DEFEAT_SHOWN
                    );
                }
            }
            Some(Err(why)) => {
                outln!(
                    out,
                    "{pad}not {} — holds unless defeated{reference}",
                    p.text()
                );
                let ways = defeat_ways(p, k);
                let when = if ways.is_empty() {
                    format!("defeated when {} holds", p.text())
                } else {
                    ways.join("; or ")
                };
                outln!(out, "{pad}  {when} — {why}");
            }
        }
        if seen.is_some() || rules.is_empty() {
            return;
        }
        self.expanded.insert(p.clone(), here.clone());
        for r in rules {
            match rule_at(&r.raw, k) {
                Some(at) => outln!(out, "{pad}  rule: {} ({at})", r.raw.trim()),
                None => outln!(out, "{pad}  rule: {}", r.raw.trim()),
            }
            let mut bound: BTreeMap<&str, String> = BTreeMap::new();
            for (term, arg) in r.rule.head.terms.iter().zip(&p.args) {
                if let (RuleTerm::Var(v), Some(c)) = (term, arg) {
                    bound.insert(v.as_str(), c.clone());
                }
            }
            let subst: Subst = bound
                .iter()
                .map(|(v, c)| (v.to_string(), c.clone()))
                .collect();
            for lit in &r.rule.body {
                match lit {
                    BodyLiteral::Pos(a) => {
                        let premise = Pattern {
                            rel: a.relation.clone(),
                            args: rule_args(&a.terms, &bound),
                        };
                        self.trace(out, &premise, None, depth + 2, here);
                    }
                    BodyLiteral::Neg(a) if k.vocab.kinds.contains_key(&a.relation) => {
                        let premise = Pattern {
                            rel: a.relation.clone(),
                            args: rule_args(&a.terms, &bound),
                        };
                        outln!(
                            out,
                            "{pad}    not {} — {}",
                            premise.text(),
                            kind_membership(&premise, &k.vocab, true)
                        );
                    }
                    BodyLiteral::Neg(a) => {
                        let (premise, defeat) = negated(&r.rule, a, &subst, k);
                        self.trace(out, &premise, Some(defeat), depth + 2, here);
                    }
                    BodyLiteral::Guard { cel, .. } => {
                        let at: BTreeMap<&str, &str> =
                            bound.iter().map(|(v, c)| (*v, c.as_str())).collect();
                        let cel = lute_check::rule_index::ground_guard(cel, &at);
                        outln!(out, "{pad}    cel({cel:?}) — {}", guard_reads(&cel));
                    }
                    BodyLiteral::Cmp { .. } => {}
                    // dsl 0.26.0 §6: a count reads its relation as a whole —
                    // the facts it counts, traced like a premise beneath it.
                    BodyLiteral::Count { atom, .. } => {
                        outln!(out, "{pad}    {} — counts:", count_text(lit, &bound));
                        let counted = Pattern {
                            rel: atom.relation.clone(),
                            args: rule_args(&atom.terms, &bound),
                        };
                        self.trace(out, &counted, None, depth + 3, here);
                    }
                }
            }
        }
    }

    /// A guard's own read: a `!holds(X)` is defeated by any fact matching X.
    fn read(&mut self, out: &mut String, r: &Read, here: &Here) {
        let neg = r.negated.then(|| {
            matching(
                &self.k.may,
                &r.pattern.rel,
                std::slice::from_ref(&r.pattern),
            )
        });
        self.trace(out, &r.pattern, neg, 0, here);
    }
}

/// The text view (`lute scenario knowledge`).
pub(crate) fn run_text(
    out: &mut String,
    by_root: &ByRoot,
    node: Option<&str>,
) -> Result<(), ExitCode> {
    let roots = collect(by_root);
    let picked = match select(&roots, node) {
        Ok(p) => p,
        Err(e) => {
            let message = format!("lute scenario knowledge: {e}");
            return Err(envelope::fail(
                CliError::usage(message).with_argument("--node"),
            ));
        }
    };
    if by_root.is_empty() {
        outln!(out, "lute: no .lute files found");
        return Ok(());
    }
    for (k, elements) in picked {
        outln!(out, "project root: {}", k.root.display());
        outln!(
            out,
            "  knowledge (every fact-guarded condition, by document -> relations read -> producers):"
        );
        if elements.is_empty() {
            outln!(out, "    (no condition queries a relation)");
            continue;
        }
        let mut tracer = Tracer {
            k,
            expanded: BTreeMap::new(),
        };
        let mut document: Option<&str> = None;
        for g in elements {
            outln!(out);
            if document != Some(g.document.as_str()) {
                outln!(out, "  {}", g.document);
                document = Some(&g.document);
            }
            outln!(out, "    {}", g.label());
            for (slot, authored, _) in &g.slots {
                outln!(
                    out,
                    "      {slot}: {}",
                    authored.split_whitespace().collect::<Vec<_>>().join(" ")
                );
            }
            let here = Here {
                label: g.label(),
                document: g.document.clone(),
            };
            for r in &g.reads {
                tracer.read(out, r, &here);
            }
        }
    }
    Ok(())
}
