//! Total Datalog text grammar shared by every fact/rule consumer (dsl 0.3.0
//! §5, §7.1, Appendix C).
//!
//! [`lute_manifest::fact::parse_fact`] parses a ground/wildcard fact pattern
//! (`rel(a, b)` / `rel(a, _)`); [`parse_rule`] parses one Horn clause (`Head :- Body`). Both
//! are TOTAL — malformed input never panics, it produces a typed
//! [`DatalogError`]. All spans are byte offsets RELATIVE to the parsed input
//! string; callers add their own base offset.
//!
//! ```text
//! FactPattern ::= Ident "(" FactArg ("," FactArg)* ")"
//! FactArg     ::= Ident | Quoted | "true" | "false" | "_" | "@" Ident | "occasion.target"
//!                 (* "@" Ident: a component param; "occasion.target": the member a kind
//!                    or `for=` beat runs for *)
//! Rule        ::= Atom ":-" Literal ("," Literal)*
//! Literal     ::= "not" WS Atom | "cel(" CelString ")" | Term ("="|"!=") Term | Atom
//!               | "count(" Atom ")" CountOp Nat
//!               | "countDistinct(" Atom ("," Var)+ ")" CountOp Nat
//! CountOp     ::= ">=" | ">" | "<=" | "<" | "==" | "=" | "!="
//! Atom        ::= Ident "(" Term ("," Term)* ")"
//! Term        ::= Ident | Quoted | "true" | "false" | "_"
//!                 (* "_" in a rule BODY atom is a fresh anonymous variable (dsl 0.24 T3-9);
//!                    it is Malformed in a rule head and in a comparison *)
//! Ident       ::= [A-Za-z][A-Za-z0-9_]*
//! Quoted      ::= "\"" Name "\"" | "'" Name "'"   (* any name, `lab-b2`; the same name as
//!                                                     its bare spelling; always a constant *)
//! CelString   ::= "\"" ([^"\\] | \\.)* "\""
//! ```

use lute_manifest::fact::{
    CountOp, Cur, DatalogError, check_function_or_op, eat_str, is_anonymous_var, parse_arg_list,
    quoted_term,
};

/// One Horn clause: `Head :- Body` (spec §7.1).
#[derive(Clone, Debug, PartialEq)]
pub struct Rule {
    pub head: RuleAtom,
    pub body: Vec<BodyLiteral>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct RuleAtom {
    pub relation: String,
    pub relation_span: (usize, usize),
    pub terms: Vec<RuleTerm>,
    pub span: (usize, usize),
}

/// Var = leading ASCII uppercase ident; `true`/`false` = Bool; other idents = Const (§7.1).
/// A `_` in a rule body atom becomes a fresh anonymous `Var` named `_0`, `_1`, …
/// in rule order ([`is_anonymous_var`]) — each `_` distinct, never nameable by
/// the author (an authored ident starts with a letter).
#[derive(Clone, Debug, PartialEq)]
pub enum RuleTerm {
    Var(String),
    Const(String),
    Bool(bool),
}

#[derive(Clone, Debug, PartialEq)]
pub enum BodyLiteral {
    Pos(RuleAtom),
    Neg(RuleAtom),
    /// `cel("…")` — the raw CEL string, unescaped (§7.3). Span covers the whole literal.
    Guard {
        cel: String,
        span: (usize, usize),
    },
    /// `Term = Term` (negated: false) / `Term != Term` (negated: true) (§7.1).
    Cmp {
        lhs: RuleTerm,
        rhs: RuleTerm,
        negated: bool,
        span: (usize, usize),
    },
    /// dsl 0.26.0 §6: `count(Atom) Op N` — the number of facts matching
    /// `atom` — or `countDistinct(Atom, V…) Op N` — the number of distinct
    /// values of the variables `distinct` among them — compared to `n`.
    /// A variable of `atom` bound elsewhere in the body is read (the count
    /// is per binding); any other ranges over the facts, like `_`. Binds
    /// nothing; `atom`'s relation must not depend on the head (stratified).
    Count {
        atom: RuleAtom,
        /// `countDistinct`'s counted variables; empty for `count`.
        distinct: Vec<String>,
        op: CountOp,
        n: u64,
        span: (usize, usize),
    },
}

impl BodyLiteral {
    /// The atom a `Pos`/`Neg`/`Count` literal reads, with its polarity
    /// class; `None` for a guard or a comparison.
    pub fn atom(&self) -> Option<&RuleAtom> {
        match self {
            BodyLiteral::Pos(a) | BodyLiteral::Neg(a) | BodyLiteral::Count { atom: a, .. } => {
                Some(a)
            }
            BodyLiteral::Guard { .. } | BodyLiteral::Cmp { .. } => None,
        }
    }
}

/// Parses one Horn-clause rule: `Head :- Body`. Total — never panics.
pub fn parse_rule(input: &str) -> Result<Rule, DatalogError> {
    let mut c = Cur {
        b: input.as_bytes(),
        i: 0,
        anon: 0,
    };
    c.ws();
    let head_start = c.i;
    let head = parse_rule_atom(&mut c)?;
    if head
        .terms
        .iter()
        .any(|t| matches!(t, RuleTerm::Var(v) if is_anonymous_var(v)))
    {
        return Err(DatalogError::Malformed {
            at: head_start,
            msg: "`_` cannot appear in a rule head: every head argument must be a bound \
                  variable or a constant (dsl 0.24 T3-9)"
                .to_string(),
        });
    }
    c.ws();
    if !eat_str(&mut c, ":-") {
        return Err(DatalogError::Malformed {
            at: c.i,
            msg: "expected `:-` after rule head".to_string(),
        });
    }
    let mut body = Vec::new();
    loop {
        c.ws();
        body.push(parse_body_literal(&mut c)?);
        c.ws();
        if c.eat(b',') {
            continue;
        }
        break;
    }
    c.ws();
    if c.i != c.b.len() {
        return Err(DatalogError::Malformed {
            at: c.i,
            msg: "unexpected trailing input after rule body".to_string(),
        });
    }
    Ok(Rule { head, body })
}

fn classify_rule_term(name: String) -> RuleTerm {
    match name.as_str() {
        "true" => RuleTerm::Bool(true),
        "false" => RuleTerm::Bool(false),
        _ if name.as_bytes()[0].is_ascii_uppercase() => RuleTerm::Var(name),
        _ => RuleTerm::Const(name),
    }
}

fn parse_rule_term(c: &mut Cur) -> Result<RuleTerm, DatalogError> {
    if c.peek() == Some(b'_') {
        let at = c.i;
        c.i += 1;
        if c.peek()
            .is_some_and(|b| b.is_ascii_alphanumeric() || b == b'_')
        {
            return Err(DatalogError::Malformed {
                at,
                msg: "a rule term is an identifier, `true`, `false`, or a lone `_`".to_string(),
            });
        }
        let name = format!("_{}", c.anon);
        c.anon += 1;
        return Ok(RuleTerm::Var(name));
    }
    if let Some(name) = quoted_term(c)? {
        return Ok(RuleTerm::Const(name));
    }
    let at = c.i;
    let (name, _) = c.ident().ok_or_else(|| DatalogError::Malformed {
        at,
        msg: "expected a term (identifier, a quoted name, `true`, or `false`)".to_string(),
    })?;
    if let Some(err) = check_function_or_op(c, at, &name) {
        return Err(err);
    }
    Ok(classify_rule_term(name))
}

fn parse_rule_atom(c: &mut Cur) -> Result<RuleAtom, DatalogError> {
    let atom_start = c.i;
    let (relation, relation_span) = c.ident().ok_or_else(|| DatalogError::Malformed {
        at: c.i,
        msg: "expected relation name".to_string(),
    })?;
    let terms = parse_arg_list(c, parse_rule_term)?;
    Ok(RuleAtom {
        relation,
        relation_span,
        terms,
        span: (atom_start, c.i),
    })
}

/// `"cel(" ...` already consumed through the opening `(`; parses the quoted
/// CEL string (with `\`-escapes unescaped) and the closing `)`.
fn parse_cel_guard(c: &mut Cur, lit_start: usize) -> Result<BodyLiteral, DatalogError> {
    c.ws();
    if !c.eat(b'"') {
        return Err(DatalogError::Malformed {
            at: c.i,
            msg: "expected a quoted CEL string after `cel(`".to_string(),
        });
    }
    let mut buf: Vec<u8> = Vec::new();
    loop {
        match c.peek() {
            None => {
                return Err(DatalogError::Malformed {
                    at: c.i,
                    msg: "unterminated CEL string in `cel(...)` guard".to_string(),
                });
            }
            Some(b'"') => {
                c.i += 1;
                break;
            }
            Some(b'\\') => {
                c.i += 1;
                match c.peek() {
                    Some(esc) => {
                        buf.push(esc);
                        c.i += 1;
                    }
                    None => {
                        return Err(DatalogError::Malformed {
                            at: c.i,
                            msg: "unterminated escape in CEL string".to_string(),
                        });
                    }
                }
            }
            Some(byte) => {
                buf.push(byte);
                c.i += 1;
            }
        }
    }
    c.ws();
    if !c.eat(b')') {
        return Err(DatalogError::Malformed {
            at: c.i,
            msg: "expected `)` to close `cel(...)`".to_string(),
        });
    }
    Ok(BodyLiteral::Guard {
        cel: String::from_utf8_lossy(&buf).into_owned(),
        span: (lit_start, c.i),
    })
}

/// `Literal ::= "not" WS Atom | "cel(" CelString ")" | Term ("="|"!=") Term
/// | Atom | "count(" … | "countDistinct(" …`.
fn parse_body_literal(c: &mut Cur) -> Result<BodyLiteral, DatalogError> {
    c.ws();
    let lit_start = c.i;
    let at = c.i;
    if let Some(name) = quoted_term(c)? {
        return parse_cmp(c, RuleTerm::Const(name), lit_start);
    }
    let (name, _) = c.ident().ok_or_else(|| DatalogError::Malformed {
        at,
        msg: "expected a body literal (atom, `not` atom, `cel(...)`, or a comparison)".to_string(),
    })?;

    if name == "not" {
        c.ws();
        return parse_rule_atom(c)
            .map(BodyLiteral::Neg)
            .map_err(|e| match e {
                DatalogError::FunctionTerm { .. } => e,
                DatalogError::Malformed { .. } => DatalogError::Malformed {
                    at: lit_start,
                    msg: "`not` must be followed by an atom".to_string(),
                },
            });
    }

    if name == "cel" {
        let save = c.i;
        c.ws();
        if c.eat(b'(') {
            return parse_cel_guard(c, lit_start);
        }
        c.i = save;
    }

    if name == "count" || name == "countDistinct" {
        let save = c.i;
        c.ws();
        if c.eat(b'(') {
            return parse_count(c, name == "countDistinct", lit_start);
        }
        c.i = save;
    }

    c.ws();
    if c.peek() == Some(b'(') {
        let terms = parse_arg_list(c, parse_rule_term)?;
        let relation_span = (at, at + name.len());
        return Ok(BodyLiteral::Pos(RuleAtom {
            relation: name,
            relation_span,
            terms,
            span: (lit_start, c.i),
        }));
    }

    if let Some(err) = check_function_or_op(c, at, &name) {
        return Err(err);
    }
    parse_cmp(c, classify_rule_term(name), lit_start)
}

/// The rest of a comparison literal after its left term: `=`/`!=` and the
/// right term.
fn parse_cmp(c: &mut Cur, lhs: RuleTerm, lit_start: usize) -> Result<BodyLiteral, DatalogError> {
    c.ws();
    let negated = if eat_str(c, "!=") {
        true
    } else if c.eat(b'=') {
        false
    } else {
        return Err(DatalogError::Malformed {
            at: c.i,
            msg: "expected `(` (atom) or `=`/`!=` (comparison)".to_string(),
        });
    };
    c.ws();
    let rhs_at = c.i;
    let rhs = parse_rule_term(c)?;
    if matches!(&rhs, RuleTerm::Var(v) if is_anonymous_var(v)) {
        return Err(DatalogError::Malformed {
            at: rhs_at,
            msg: "`_` is only an atom argument; a comparison needs a variable or a constant \
                  (dsl 0.24 T3-9)"
                .to_string(),
        });
    }
    Ok(BodyLiteral::Cmp {
        lhs,
        rhs,
        negated,
        span: (lit_start, c.i),
    })
}

/// `count(` / `countDistinct(` already consumed through the `(`: the atom,
/// `countDistinct`'s counted variables, `)`, the comparison and a natural
/// number (dsl 0.26.0 §6).
fn parse_count(c: &mut Cur, distinct: bool, lit_start: usize) -> Result<BodyLiteral, DatalogError> {
    c.ws();
    let atom = parse_rule_atom(c)?;
    let mut vars = Vec::new();
    c.ws();
    while distinct && c.eat(b',') {
        c.ws();
        let at = c.i;
        match c.ident() {
            Some((v, _)) if v.as_bytes()[0].is_ascii_uppercase() => vars.push(v),
            _ => {
                return Err(DatalogError::Malformed {
                    at,
                    msg: "`countDistinct(<atom>, V…)` counts the distinct values of the atom's \
                          variables `V` — expected a capitalised variable"
                        .to_string(),
                });
            }
        }
        c.ws();
    }
    if distinct && vars.is_empty() {
        return Err(DatalogError::Malformed {
            at: c.i,
            msg: "`countDistinct(<atom>, V…)` needs the variable(s) whose distinct values it \
                  counts"
                .to_string(),
        });
    }
    if !c.eat(b')') {
        return Err(DatalogError::Malformed {
            at: c.i,
            msg: format!(
                "expected `)` to close `{}(…)`",
                if distinct { "countDistinct" } else { "count" }
            ),
        });
    }
    c.ws();
    let op_at = c.i;
    let op = [">=", "<=", "==", "!=", ">", "<", "="]
        .into_iter()
        .find(|op| eat_str(c, op))
        .and_then(CountOp::parse)
        .ok_or_else(|| DatalogError::Malformed {
            at: op_at,
            msg: "a count compares with `>=`, `>`, `<=`, `<`, `==` or `!=` to a whole number \
                  (dsl 0.26.0 §6)"
                .to_string(),
        })?;
    c.ws();
    let n_at = c.i;
    while c.peek().is_some_and(|b| b.is_ascii_digit()) {
        c.i += 1;
    }
    let n = std::str::from_utf8(&c.b[n_at..c.i])
        .ok()
        .and_then(|s| s.parse::<u64>().ok())
        .ok_or_else(|| DatalogError::Malformed {
            at: n_at,
            msg: "a count compares to a whole number (dsl 0.26.0 §6)".to_string(),
        })?;
    Ok(BodyLiteral::Count {
        atom,
        distinct: vars,
        op,
        n,
        span: (lit_start, c.i),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use lute_manifest::fact::{FactTerm, parse_fact};

    #[test]
    fn parses_recursive_rule() {
        let r = parse_rule("canReach(C, L2) :- canReach(C, L1), connected(L1, L2)").unwrap();
        assert_eq!(r.head.relation, "canReach");
        assert_eq!(
            r.head.terms,
            vec![RuleTerm::Var("C".into()), RuleTerm::Var("L2".into())]
        );
        assert_eq!(r.body.len(), 2);
        assert!(matches!(&r.body[0], BodyLiteral::Pos(a) if a.relation == "canReach"));
    }

    #[test]
    fn parses_negation_inequality_and_const_head() {
        let r = parse_rule(
            "ally(A, B) :- faction(A), faction(B), not hostile(A, B), not hostile(B, A), A != B",
        )
        .unwrap();
        assert!(matches!(&r.body[2], BodyLiteral::Neg(a) if a.relation == "hostile"));
        assert!(matches!(
            &r.body[4],
            BodyLiteral::Cmp { lhs: RuleTerm::Var(a), rhs: RuleTerm::Var(b), negated: true, .. }
                if a == "A" && b == "B"
        ));
        let c = parse_rule("alerted(absolute, F) :- hostile(F, absolute)").unwrap();
        assert_eq!(c.head.terms[0], RuleTerm::Const("absolute".into()));
    }

    #[test]
    fn parses_cel_guard() {
        let r = parse_rule("act1Site(L) :- location(L), site(L), cel(\"run.act == 1\")").unwrap();
        assert!(matches!(&r.body[2], BodyLiteral::Guard { cel, .. } if cel == "run.act == 1"));
    }

    /// A quoted name is the name its bare spelling is, in a fact pattern, a
    /// rule head or body, and a comparison — and always a constant.
    #[test]
    fn quoted_names_are_the_bare_names() {
        let f = parse_fact("at(\"lab-b2\", 'maud')").unwrap();
        assert_eq!(
            f.args.iter().map(|a| a.term.clone()).collect::<Vec<_>>(),
            vec![
                FactTerm::Ident("lab-b2".into()),
                FactTerm::Ident("maud".into())
            ]
        );
        let r = parse_rule("near(X, \"lab-b2\") :- at(X, 'lab-b2'), \"Maud\" != X").unwrap();
        assert_eq!(r.head.terms[1], RuleTerm::Const("lab-b2".into()));
        assert!(
            matches!(&r.body[0], BodyLiteral::Pos(a) if a.terms[1] == RuleTerm::Const("lab-b2".into()))
        );
        assert!(matches!(
            &r.body[1],
            BodyLiteral::Cmp { lhs: RuleTerm::Const(c), negated: true, .. } if c == "Maud"
        ));
    }

    #[test]
    fn a_bare_hyphenated_name_asks_for_quotes() {
        for (text, fact) in [("at(lab-b2)", true), ("near(X) :- at(X, lab-b2)", false)] {
            let err = if fact {
                parse_fact(text).unwrap_err()
            } else {
                parse_rule(text).unwrap_err()
            };
            match err {
                DatalogError::Malformed { msg, .. } => {
                    assert!(msg.contains("write it quoted: \"lab-b2\""), "{text}: {msg}");
                }
                other => panic!("{text}: {other:?}"),
            }
        }
        assert!(matches!(
            parse_fact("at(\"lab-b2)"),
            Err(DatalogError::Malformed { .. })
        ));
    }

    #[test]
    fn rule_function_term_is_an_error() {
        assert!(matches!(
            parse_rule("d(X) :- b(f(X))"),
            Err(DatalogError::FunctionTerm { .. })
        ));
        assert!(matches!(
            parse_rule("d(X) :- b(X + 1)"),
            Err(DatalogError::FunctionTerm { .. })
        ));
    }

    /// dsl 0.24 T3-9: every body `_` is its own fresh variable; `_` stays
    /// illegal where it could never be bound (head, comparison).
    #[test]
    fn body_wildcards_are_distinct_anonymous_variables() {
        let r = parse_rule("testified(W) :- sawAt(W, _, _), not hid(W, _)").unwrap();
        let BodyLiteral::Pos(a) = &r.body[0] else {
            panic!("{r:?}")
        };
        assert_eq!(
            a.terms,
            vec![
                RuleTerm::Var("W".into()),
                RuleTerm::Var("_0".into()),
                RuleTerm::Var("_1".into())
            ]
        );
        let BodyLiteral::Neg(n) = &r.body[1] else {
            panic!("{r:?}")
        };
        assert_eq!(n.terms[1], RuleTerm::Var("_2".into()));
        assert!(is_anonymous_var("_2") && !is_anonymous_var("W"));
        for bad in ["d(_) :- b(X)", "d(X) :- b(X), X = _", "d(X) :- b(X, _y)"] {
            assert!(
                matches!(parse_rule(bad), Err(DatalogError::Malformed { .. })),
                "{bad}"
            );
        }
    }

    #[test]
    fn equality_binds_shape_parses() {
        let r = parse_rule("d(X, Y) :- b(X), Y = X").unwrap();
        assert!(matches!(
            &r.body[1],
            BodyLiteral::Cmp { negated: false, .. }
        ));
    }

    /// dsl 0.26.0 §6: `count(Atom) Op N` and `countDistinct(Atom, V…) Op N`.
    #[test]
    fn parses_count_and_count_distinct_literals() {
        let r = parse_rule("open(earth) :- count(hasBadge(_)) >= 5").unwrap();
        let BodyLiteral::Count {
            atom,
            distinct,
            op,
            n,
            ..
        } = &r.body[0]
        else {
            panic!("{r:?}")
        };
        assert_eq!(atom.relation, "hasBadge");
        assert!(distinct.is_empty());
        assert_eq!((*op, *n), (CountOp::Ge, 5));
        assert!(op.holds(5, 5) && !op.holds(4, 5));

        let r = parse_rule("t(P) :- listed(P), countDistinct(toured(P, T, W), T, W) != 0").unwrap();
        assert!(matches!(
            &r.body[1],
            BodyLiteral::Count { distinct, op: CountOp::Ne, n: 0, .. }
                if distinct == &["T".to_string(), "W".to_string()]
        ));
        // `=` is `==`.
        let r = parse_rule("z(a) :- count(b(_)) = 0").unwrap();
        assert!(matches!(
            &r.body[0],
            BodyLiteral::Count {
                op: CountOp::Eq,
                ..
            }
        ));

        for bad in [
            "d(a) :- count(b(_))",
            "d(a) :- count(b(_)) >= x",
            "d(a) :- count(b(_)) >= -1",
            "d(a) :- count(b(_)) >= 1.5",
            "d(a) :- countDistinct(b(X)) >= 1",
            "d(a) :- countDistinct(b(X), x) >= 1",
            "d(a) :- count(b(_) >= 1",
        ] {
            assert!(
                matches!(parse_rule(bad), Err(DatalogError::Malformed { .. })),
                "{bad}"
            );
        }
    }
}
