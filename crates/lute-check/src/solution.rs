//! Per-path solution sets (dsl 0.10.0 §5.2, dsl 0.23.0 §9): the values of
//! ONE path — a state path, the `<match>` subject `$`, a component param, or
//! a relational call such as `holds(P)` — that make one comparison TRUE.
//!
//! Two consumers ask two questions of them:
//!
//! - [`disjoint`]: can two comparisons over one path never both hold
//!   (`E-OBJECTIVE-CONTRADICTION`, dsl 0.10.0 §5.2)?
//! - [`covers`]: is every value the path can take — `unset` included when
//!   the path may be unset — inside the union of several sets? `decide()`
//!   asks it of a disjunction's operands (true in every state: the
//!   disjunction decides **true**) and of a conjunction's NEGATED operands
//!   (false in every state: the conjunction decides **false**) — dsl 0.23.0
//!   §9. CEL's `!` maps true↔false and leaves an error an error, so "some
//!   operand is FALSE for every value" is exactly "the negations' TRUE sets
//!   cover the domain"; an operand that ERRS on a value (`x > 5` on an unset
//!   `x`) is never counted as false, which keeps a decided `false` the
//!   expression's actual value rather than merely "never true".
//!
//! Numbers range over the REALS, not the integers: a literal is an `f64` and
//! the language has no integer scalar, so `x > 1 && x < 2` is satisfiable.

use std::collections::BTreeSet;

use cel_parser::ast::operators as op;
use cel_parser::reference::Val;
use lute_manifest::types::Type;

use crate::decide::Decided;
use crate::match_check::{Domain, DomainInfo, DomainValue};

/// The values of one path that make one comparison true.
#[derive(Clone, Debug)]
pub(crate) enum SolutionSet {
    /// The numbers of a real interval. `lo`/`hi` may be infinite (then
    /// exclusive); `*_inc` is endpoint inclusion.
    Interval {
        lo: f64,
        lo_inc: bool,
        hi: f64,
        hi_inc: bool,
    },
    /// Exactly these strings / booleans (`== 'a'`, a bare `bool`, `in [..]`
    /// over a finite domain).
    Values(BTreeSet<DomainValue>),
    /// Every value but one (`!= c`) — values of any other kind included.
    Except(Decided),
    /// The numbers of a union of real intervals — a nested `||` / `&&` of
    /// comparisons on one number path (`run.n > 3 || run.n < 3`), built by
    /// [`number_spans`], [`meet_spans`], and concatenation.
    Union(Vec<Span>),
}

/// A real interval `(lo, lo_inc, hi, hi_inc)` with [`SolutionSet::Interval`]'s
/// field meanings.
pub(crate) type Span = (f64, bool, f64, bool);

/// The whole real line.
pub(crate) const REALS: Span = (f64::NEG_INFINITY, false, f64::INFINITY, false);

/// The numbers `set` holds (`None` is every value) as a union of spans. A
/// `Values` set holds strings / booleans only, so no number.
pub(crate) fn number_spans(set: Option<&SolutionSet>) -> Vec<Span> {
    match set {
        None | Some(SolutionSet::Except(Decided::Str(_) | Decided::Bool(_))) => vec![REALS],
        Some(SolutionSet::Except(Decided::Num(c))) => {
            vec![
                (f64::NEG_INFINITY, false, *c, false),
                (*c, false, f64::INFINITY, false),
            ]
        }
        Some(SolutionSet::Interval {
            lo,
            lo_inc,
            hi,
            hi_inc,
        }) => vec![(*lo, *lo_inc, *hi, *hi_inc)],
        Some(SolutionSet::Values(_)) => Vec::new(),
        Some(SolutionSet::Union(spans)) => spans.clone(),
    }
}

/// The intersection of two span unions, empty spans dropped.
pub(crate) fn meet_spans(a: &[Span], b: &[Span]) -> Vec<Span> {
    let mut out = Vec::new();
    for &(l1, li1, h1, hi1) in a {
        for &(l2, li2, h2, hi2) in b {
            let (lo, lo_inc) = match l1.total_cmp(&l2) {
                std::cmp::Ordering::Greater => (l1, li1),
                std::cmp::Ordering::Less => (l2, li2),
                std::cmp::Ordering::Equal => (l1, li1 && li2),
            };
            let (hi, hi_inc) = match h1.total_cmp(&h2) {
                std::cmp::Ordering::Less => (h1, hi1),
                std::cmp::Ordering::Greater => (h2, hi2),
                std::cmp::Ordering::Equal => (h1, hi1 && hi2),
            };
            if lo < hi || (lo == hi && lo_inc && hi_inc) {
                out.push((lo, lo_inc, hi, hi_inc));
            }
        }
    }
    out
}

fn span_contains(&(lo, lo_inc, hi, hi_inc): &Span, n: f64) -> bool {
    (n > lo || (n == lo && lo_inc)) && (n < hi || (n == hi && hi_inc))
}

/// A comparison's solution set plus whether the path's `unset` value makes
/// it true (`!= c` and `== null` do; `== c`, an ordering, and a bare bool
/// read do not). `set: None` is every value (`isSet(p)`, `p != null`).
#[derive(Clone, Debug)]
pub(crate) struct Truth {
    pub(crate) set: Option<SolutionSet>,
    pub(crate) unset: bool,
}

/// What one path ranges over.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct PathDomain {
    pub(crate) kind: Kind,
    pub(crate) maybe_unset: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Kind {
    /// A finite member set (`bool`, `enum`, a choice record, `holds(P)`).
    Finite(Vec<DomainValue>),
    /// Every value is a number (`number`, `count(P)`).
    Number,
    /// Every value is one of the whole numbers `lo..=hi` — a path whose
    /// range the schema knows ([`crate::meta::StateSchema::int_ranges`]:
    /// `clock.weekday`, and a finite clock's `clock.index` and day path,
    /// dsl 0.24.0 §1 / 0.27.0 §4).
    Ints(i64, i64),
    /// Anything — an undeclared path, a `string`, an opaque type. A value of
    /// any kind may turn up, so only equality reasoning applies.
    Open,
}

impl PathDomain {
    /// The domain `decide()`'s R2 infers for a subject. An unresolved
    /// subject (no schema knowledge) may always be unset.
    pub(crate) fn of(info: &DomainInfo) -> Self {
        PathDomain {
            kind: match &info.domain {
                Domain::Finite(values) => Kind::Finite(values.clone()),
                Domain::Number => Kind::Number,
                Domain::IntNumber => Kind::Number,
                Domain::IntRange { lo, hi } => Kind::Ints(*lo, *hi),
                Domain::Infinite => Kind::Open,
            },
            maybe_unset: info.maybe_unset || !info.resolved,
        }
    }

    /// A never-unset `bool` (a relational query such as `holds(P)`).
    pub(crate) fn boolean() -> Self {
        PathDomain {
            kind: Kind::Finite(vec![DomainValue::Bool(true), DomainValue::Bool(false)]),
            maybe_unset: false,
        }
    }

    /// Whether `value` is one the path can hold.
    fn admits(&self, value: &Decided) -> bool {
        match &self.kind {
            Kind::Finite(members) => domain_value(value).is_some_and(|v| members.contains(&v)),
            Kind::Number => matches!(value, Decided::Num(_)),
            Kind::Ints(lo, hi) => matches!(value, Decided::Num(n)
                if n.fract() == 0.0 && (*lo as f64) <= *n && *n <= (*hi as f64)),
            Kind::Open => true,
        }
    }
}

/// A decided scalar as a finite-domain member (`None` for a number).
pub(crate) fn domain_value(d: &Decided) -> Option<DomainValue> {
    match d {
        Decided::Str(s) => Some(DomainValue::Str(s.clone())),
        Decided::Bool(b) => Some(DomainValue::Bool(*b)),
        Decided::Num(_) => None,
    }
}

pub(crate) fn contains(set: &SolutionSet, value: &Decided) -> bool {
    match set {
        SolutionSet::Interval {
            lo,
            lo_inc,
            hi,
            hi_inc,
        } => matches!(value, Decided::Num(n) if span_contains(&(*lo, *lo_inc, *hi, *hi_inc), *n)),
        SolutionSet::Values(values) => domain_value(value).is_some_and(|v| values.contains(&v)),
        SolutionSet::Except(hole) => hole != value,
        SolutionSet::Union(spans) => {
            matches!(value, Decided::Num(n) if spans.iter().any(|s| span_contains(s, *n)))
        }
    }
}

/// Whether `set` holds the finite-domain member `m`.
pub(crate) fn holds_member(set: &SolutionSet, m: &DomainValue) -> bool {
    let v = match m {
        DomainValue::Str(s) => Decided::Str(s.clone()),
        DomainValue::Bool(b) => Decided::Bool(*b),
    };
    contains(set, &v)
}

/// The union of `truths` holds every value `dom` can take (see the module
/// doc). Sound, never complete: an unrecognised shape covers nothing.
pub(crate) fn covers(dom: &PathDomain, truths: &[Truth]) -> bool {
    if dom.maybe_unset && !truths.iter().any(|t| t.unset) {
        return false;
    }
    let mut sets = Vec::with_capacity(truths.len());
    for t in truths {
        match &t.set {
            None => return true,
            Some(s) => sets.push(s),
        }
    }
    // `Except(c)` misses exactly `c`: covered iff `c` is not a value of the
    // path at all, or another set holds it.
    if let Some((i, hole)) = sets.iter().enumerate().find_map(|(i, s)| match s {
        SolutionSet::Except(c) => Some((i, c)),
        _ => None,
    }) {
        return !dom.admits(hole)
            || sets
                .iter()
                .enumerate()
                .any(|(j, s)| j != i && contains(s, hole));
    }
    match &dom.kind {
        Kind::Finite(members) => members
            .iter()
            .all(|m| sets.iter().any(|s| holds_member(s, m))),
        // Every `Except` returned above; a `Values` set holds no number.
        Kind::Number => intervals_cover_reals(sets.iter().flat_map(|s| number_spans(Some(s)))),
        Kind::Ints(lo, hi) => {
            let spans: Vec<Span> = sets.iter().flat_map(|s| number_spans(Some(s))).collect();
            spans_cover_ints(&spans, *lo, *hi)
        }
        Kind::Open => false,
    }
}

/// Whether the intervals' union is the whole real line: sweep them in
/// ascending start order (an inclusive start first on a tie), extending the
/// covered prefix `(-∞, reach)` / `(-∞, reach]` until a gap or `+∞`.
fn intervals_cover_reals(intervals: impl Iterator<Item = Span>) -> bool {
    let mut ivs: Vec<_> = intervals.collect();
    ivs.sort_by(|a, b| a.0.total_cmp(&b.0).then(b.1.cmp(&a.1)));
    let mut reach = f64::NEG_INFINITY;
    let mut reach_inc = false;
    for (lo, lo_inc, hi, hi_inc) in ivs {
        let starts_inside = if reach == f64::NEG_INFINITY {
            lo == f64::NEG_INFINITY
        } else {
            lo < reach || (lo == reach && (lo_inc || reach_inc))
        };
        if !starts_inside {
            return false;
        }
        if hi > reach || (hi == reach && hi_inc) {
            reach = hi;
            reach_inc = hi_inc;
        }
    }
    reach == f64::INFINITY
}

/// Whether every whole number in `lo..=hi` lies in one of `spans`: from the
/// lowest uncovered number, jump past the furthest span holding it.
fn spans_cover_ints(spans: &[Span], lo: i64, hi: i64) -> bool {
    // The last whole number a span holds (`i64::MAX` for an open top).
    let top = |&(_, _, h, h_inc): &Span| -> i64 {
        if h == f64::INFINITY {
            i64::MAX
        } else {
            let f = h.floor();
            let f = if f == h && !h_inc { f - 1.0 } else { f };
            lute_core_span::num::f64_to_i64_saturating(f)
        }
    };
    let mut k = lo;
    while k <= hi {
        let Some(reach) = spans
            .iter()
            .filter(|s| span_contains(s, k as f64))
            .map(top)
            .max()
        else {
            return false;
        };
        if reach >= hi {
            return true;
        }
        k = reach + 1;
    }
    true
}

/// Do the two solution sets fail to intersect? `Except` pairs always share
/// a value; mixed kinds never do; a `Union` misses when each span does.
pub(crate) fn disjoint(a: &SolutionSet, b: &SolutionSet) -> bool {
    use SolutionSet::{Except, Interval, Union, Values};
    match (a, b) {
        (Union(spans), other) | (other, Union(spans)) => {
            spans.iter().all(|&(lo, lo_inc, hi, hi_inc)| {
                disjoint(
                    &Interval {
                        lo,
                        lo_inc,
                        hi,
                        hi_inc,
                    },
                    other,
                )
            })
        }
        (
            Interval {
                lo: l1,
                lo_inc: li1,
                hi: h1,
                hi_inc: hi1,
            },
            Interval {
                lo: l2,
                lo_inc: li2,
                hi: h2,
                hi_inc: hi2,
            },
        ) => {
            // The intervals miss iff one ends before the other begins, or
            // they touch at a point one of them excludes.
            (h1 < l2 || (h1 == l2 && !(*hi1 && *li2))) || (h2 < l1 || (h2 == l1 && !(*hi2 && *li1)))
        }
        (Except(c), other) | (other, Except(c)) => match other {
            Except(_) => false,
            Values(vs) => vs.iter().all(|v| domain_value(c).as_ref() == Some(v)),
            Interval { lo, hi, .. } => {
                matches!(c, Decided::Num(n) if lo == n && hi == n) && contains(other, c)
            }
            Union(_) => false, // matched by the first arm
        },
        (Values(x), Values(y)) => x.is_disjoint(y),
        (Values(_), Interval { .. }) | (Interval { .. }, Values(_)) => true,
    }
}

/// Is every value of `a` a value of `b`? Sound, never complete: a number
/// span must lie inside ONE span of `b`.
pub(crate) fn subset(a: &SolutionSet, b: &SolutionSet) -> bool {
    use SolutionSet::{Except, Interval, Union, Values};
    let within = |&(lo, lo_inc, hi, hi_inc): &Span, &(l2, li2, h2, hi2): &Span| {
        (lo > l2 || (lo == l2 && (li2 || !lo_inc))) && (hi < h2 || (hi == h2 && (hi2 || !hi_inc)))
    };
    match (a, b) {
        (Values(x), Values(y)) => x.is_subset(y),
        (Values(x), Except(c)) => domain_value(c).is_none_or(|c| !x.contains(&c)),
        (Values(x), Interval { .. } | Union(_)) => x.is_empty(),
        (Except(c), Except(d)) => c == d,
        (Except(_), _) => false,
        (Interval { .. } | Union(_), Values(_)) => number_spans(Some(a)).is_empty(),
        (Interval { .. } | Union(_), Except(c)) => !contains(a, c),
        (Interval { .. } | Union(_), Interval { .. } | Union(_)) => {
            let outer = number_spans(Some(b));
            number_spans(Some(a))
                .iter()
                .all(|s| outer.iter().any(|o| within(s, o)))
        }
    }
}

/// The satisfying set of `path <opname> lit` over `path`'s declared type, or
/// `None` when the path is undeclared or the pair is out of domain. A
/// `{ domain: K }` path reads as an enum of K's members (dsl 0.27.0 §2).
pub(crate) fn path_solution_set(
    path: &str,
    schema: &crate::StateView,
    opname: &str,
    lit: &Val,
) -> Option<SolutionSet> {
    if let Some((_, members)) = schema.domain_members(path) {
        return enum_set(members, opname, lit);
    }
    solution_set(crate::set_op::resolve_type(path, schema)?, opname, lit)
}

/// The satisfying set of `path <opname> lit` over the declared type, or
/// `None` when the pair is out of domain (an ordering on an unordered type,
/// a literal of the wrong type, a non-scalar declaration).
fn solution_set(declared: &Type, opname: &str, lit: &Val) -> Option<SolutionSet> {
    match declared {
        Type::Int => {
            let Val::Int(v) = lit else { return None };
            number_set(opname, *v as f64)
        }
        Type::Double => {
            let Val::Double(v) = lit else { return None };
            number_set(opname, *v)
        }
        // Finite domains. An ordering has no meaning over an unordered
        // member set, so `<`/`<=`/`>`/`>=` are OUT OF DOMAIN rather than
        // guessed at — the conservative reading.
        Type::Bool => {
            let Val::Boolean(b) = lit else { return None };
            let all = [DomainValue::Bool(true), DomainValue::Bool(false)];
            finite_set(&all, &DomainValue::Bool(*b), opname)
        }
        Type::Enum(members) => enum_set(members, opname, lit),
        // §5.2: equality/inequality only for `string`.
        Type::Str => {
            let Val::String(s) = lit else { return None };
            match opname {
                op::EQUALS => Some(SolutionSet::Values(
                    std::iter::once(DomainValue::Str(s.clone())).collect(),
                )),
                op::NOT_EQUALS => Some(SolutionSet::Except(Decided::Str(s.clone()))),
                _ => None,
            }
        }
        _ => None,
    }
}

/// `x <opname> lit` over an enum's `members`; `None` for a non-string or a
/// foreign member (a foreign member is its own diagnostic's problem).
fn enum_set(members: &[String], opname: &str, lit: &Val) -> Option<SolutionSet> {
    let Val::String(s) = lit else { return None };
    if !members.iter().any(|m| m == s.as_str()) {
        return None;
    }
    let all: Vec<DomainValue> = members.iter().cloned().map(DomainValue::Str).collect();
    finite_set(&all, &DomainValue::Str(s.clone()), opname)
}

/// `x <opname> v` over the numbers; `None` for a non-comparison.
pub(crate) fn number_set(opname: &str, v: f64) -> Option<SolutionSet> {
    let interval = |lo, lo_inc, hi, hi_inc| SolutionSet::Interval {
        lo,
        lo_inc,
        hi,
        hi_inc,
    };
    Some(match opname {
        op::EQUALS => interval(v, true, v, true),
        op::NOT_EQUALS => SolutionSet::Except(Decided::Num(v)),
        op::LESS => interval(f64::NEG_INFINITY, false, v, false),
        op::LESS_EQUALS => interval(f64::NEG_INFINITY, false, v, true),
        op::GREATER => interval(v, false, f64::INFINITY, false),
        op::GREATER_EQUALS => interval(v, true, f64::INFINITY, false),
        _ => return None,
    })
}

/// `==` / `!=` of `value` over the finite member set `all`.
pub(crate) fn finite_set(
    all: &[DomainValue],
    value: &DomainValue,
    opname: &str,
) -> Option<SolutionSet> {
    let set: BTreeSet<DomainValue> = match opname {
        op::EQUALS => std::iter::once(value.clone()).collect(),
        op::NOT_EQUALS => all.iter().filter(|m| *m != value).cloned().collect(),
        _ => return None,
    };
    Some(SolutionSet::Values(set))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn num(opname: &str, v: f64) -> Truth {
        Truth {
            set: number_set(opname, v),
            unset: opname == op::NOT_EQUALS,
        }
    }

    fn numbers(maybe_unset: bool) -> PathDomain {
        PathDomain {
            kind: Kind::Number,
            maybe_unset,
        }
    }

    #[test]
    fn complementary_half_lines_cover_the_reals_only_when_they_meet() {
        let d = numbers(false);
        assert!(covers(
            &d,
            &[num(op::LESS, 5.0), num(op::GREATER_EQUALS, 5.0)]
        ));
        assert!(covers(
            &d,
            &[num(op::LESS_EQUALS, 5.0), num(op::GREATER, 5.0)]
        ));
        // `x < 5 || x > 5` misses 5 itself; the point closes it.
        assert!(!covers(&d, &[num(op::LESS, 5.0), num(op::GREATER, 5.0)]));
        assert!(covers(
            &d,
            &[
                num(op::LESS, 5.0),
                num(op::GREATER, 5.0),
                num(op::EQUALS, 5.0)
            ]
        ));
        // A gap in the middle.
        assert!(!covers(&d, &[num(op::LESS, 3.0), num(op::GREATER, 5.0)]));
        assert!(!covers(&d, &[num(op::GREATER, 5.0)]));
    }

    #[test]
    fn a_maybe_unset_path_needs_a_set_true_on_unset() {
        let halves = [num(op::LESS, 5.0), num(op::GREATER_EQUALS, 5.0)];
        assert!(!covers(&numbers(true), &halves));
        assert!(covers(
            &numbers(true),
            &[num(op::NOT_EQUALS, 5.0), num(op::EQUALS, 5.0)]
        ));
    }

    /// dsl 0.27.0 §4: over a known whole-number range, sets cover what the
    /// reals would leave open — and a set outside the range covers nothing.
    #[test]
    fn a_whole_number_range_is_covered_by_its_integers() {
        let night = PathDomain {
            kind: Kind::Ints(1, 1),
            maybe_unset: false,
        };
        // `run.night == 2`'s negation holds every value the path can take.
        assert!(covers(&night, &[num(op::NOT_EQUALS, 2.0)]));
        assert!(!covers(&night, &[num(op::NOT_EQUALS, 1.0)]));
        assert!(covers(&night, &[num(op::LESS, 2.0)]));
        let index = PathDomain {
            kind: Kind::Ints(0, 6),
            maybe_unset: false,
        };
        // `clock.index >= 9` is false throughout: `< 9` covers 0..6.
        assert!(covers(&index, &[num(op::LESS, 9.0)]));
        assert!(!covers(&index, &[num(op::LESS, 6.0)]));
        // `x > 2 && x < 3` holds no whole number: its negations cover.
        assert!(covers(
            &index,
            &[num(op::LESS_EQUALS, 2.0), num(op::GREATER_EQUALS, 3.0)]
        ));
        assert!(!covers(
            &index,
            &[num(op::LESS_EQUALS, 2.0), num(op::GREATER_EQUALS, 4.0)]
        ));
        // Maybe unset: an ordering is never true on unset.
        let unset = PathDomain {
            maybe_unset: true,
            ..index
        };
        assert!(!covers(&unset, &[num(op::LESS, 9.0)]));
    }

    #[test]
    fn an_except_hole_needs_another_set_holding_it() {
        let open = PathDomain {
            kind: Kind::Open,
            maybe_unset: false,
        };
        let s = |x: &str| Decided::Str(x.to_string());
        let except = |c| Truth {
            set: Some(SolutionSet::Except(c)),
            unset: true,
        };
        assert!(covers(&open, &[except(s("a")), except(s("b"))]));
        assert!(!covers(&open, &[except(s("a")), except(s("a"))]));
        assert!(covers(
            &open,
            &[
                except(s("a")),
                Truth {
                    set: Some(SolutionSet::Values(
                        std::iter::once(DomainValue::Str("a".into())).collect()
                    )),
                    unset: false,
                }
            ]
        ));
        // An open domain is never covered by positive sets alone.
        assert!(!covers(
            &open,
            &[num(op::LESS, 5.0), num(op::GREATER_EQUALS, 5.0)]
        ));
    }
}
