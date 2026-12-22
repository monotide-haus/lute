//! `::set` op/type matrix + write policy (dsl §7.3.4, §9.5, dsl 0.2.0 §5.4).
//!
//! Validates a single `::set{Path AssignOp CelExpr}` directive against the
//! inline `state:` schema. The write-policy half is a reusable [`WriteOwner`]
//! classification ([`classify_write`], 0.3.0-forward: a relation owner slots in
//! as one more variant), distinguishing these static errors:
//!
//! - **`E-APP-READONLY`** (§9.5) — the target's tier is `app.*`. `app.*` is
//!   read-only to content; the engine/settings layer owns those writes, so any
//!   `::set{app.*}` is a static error regardless of op or type. This short-
//!   circuits: an `app.*` target is never additionally reported undeclared or
//!   op/type-mismatched (its declaration and value shape are engine business).
//! - **`E-QUEST-RESERVED-WRITE`** (dsl 0.2.0 §5.4) — the target is a RESERVED
//!   quest path (`quest.<id>.state` / `quest.<id>.objectives.<oid>.done`,
//!   §5.2): engine-populated, author-unwritable. Short-circuits identically to
//!   `app.*`.
//! - **`E-QUEST-RESERVED-WRITE`** also covers every `entry.*` target (dsl
//!   0.19.0 §5): `entry.<id>.read` is engine-written and the `entry` root has
//!   no author-writable path at all.
//! - **`E-ENGINE-OWNED-WRITE`** (dsl 0.22.0 §1.2) — the target (or the
//!   declared ancestor it descends from) is declared `owner: engine`: the
//!   engine writes it, content only reads it. Short-circuits like `app.*`.
//! - **`E-UNDECLARED`** (§9.4/§9.5) — a non-`app`/reserved-quest state-tier
//!   target whose path is absent from the inline `state:` schema. `::set` MUST
//!   target a declared path (§7.3.4: "The `Path` MUST be a declared state
//!   path").
//! - **`E-SET-OP-TYPE`** (§7.3.4) — the `AssignOp` is incompatible with the
//!   declared type of the target. `=` is a pure write, valid for any type;
//!   the compound/arithmetic ops `+=`/`-=`/`*=` read-modify-write a numeric
//!   accumulator and are valid only when the target's declared type is
//!   `number`. A compound op on a `bool`/`str`/`enum`/… target is an error.
//!
//! This module does NOT perform definite-assignment (dsl §9.4, [`crate::defassign`],
//! `E-MAYBE-UNSET`) nor RHS value-type compatibility (T4.3/T4.6 territory); it is
//! the op/type/write-policy matrix only.

use lute_core_span::{Diagnostic, Layer, Severity, Span};
use lute_manifest::types::Type;
use lute_syntax::ast::Set;

use crate::cel_paths::is_entry_path;
use crate::meta::{namespace_of, Namespace};
use crate::Ctx;
use lute_manifest::semantics::cel_paths::is_reserved_quest_path;

/// A content `::set` of a path declared `owner: engine` (dsl 0.22.0 §1.2).
pub const E_ENGINE_OWNED_WRITE: &str = "E-ENGINE-OWNED-WRITE";

/// The OWNER of a `::set` target path (dsl §9.5, dsl 0.2.0 §5.4): which
/// write-policy tier governs it. 0.3.0-forward: this is the reusable
/// write-policy seam — a future relation write-owner adds a variant here
/// rather than growing ad hoc booleans in [`check_set`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WriteOwner {
    /// An ordinary declared content path — the existing declared/op-type
    /// matrix applies.
    Content,
    /// `app.*` (dsl §9.5): read-only to content, the engine/settings layer
    /// owns these writes.
    AppReadonly,
    /// `data.*`: the data model of a screen, which the host writes.
    ScreenData,
    /// A reserved `quest.<id>.state` / `quest.<id>.objectives.<oid>.done` path
    /// (dsl 0.2.0 §5.2, §5.4): engine-populated, author-unwritable.
    QuestReserved,
    /// Any `entry.*` path (dsl 0.19.0 §5): `entry.<id>.read` is
    /// engine-written, and the read-only `entry` root has nothing else to
    /// write. Reported with the quest-reserved code — "writing an `entry.*`
    /// path is rejected, as writing a `quest.*` path is".
    EntryReserved,
    /// Any `prev.*` path (dsl 0.23.0 §6): the read-only mirror of the
    /// previous run's `run.*` values, snapshotted by the engine at run end.
    PrevReserved,
    /// Any `clock.*` path (dsl 0.24.0 §1): derived from the clock's `day`
    /// and `slot`, read-only.
    ClockReserved,
    /// `scene.choices.*` / `scene.visited.*` (dsl 0.28.0 §1, T1-12): what a
    /// branch or hub chose and what a run visited, recorded by the engine.
    SceneRecord,
    /// Any `occasion.*` path (dsl 0.28.0 §1, T1-12): the raise a beat
    /// answers — its target and payload come from the raise.
    OccasionReserved,
    /// A declared path marked `owner: engine` (dsl 0.22.0 §1.2): the engine
    /// writes it at runtime (and `engine:` play steps / trace mocks in the
    /// toolchain); content may only read it.
    Engine,
}

/// Classify a `::set` target path's write owner (dsl §9.5, dsl 0.2.0 §5.4,
/// dsl 0.22.0 §1.2). Path shape decides the reserved tiers; the schema
/// decides `owner: engine` (the exact decl, or the nearest declared ancestor
/// a field path descends from).
pub(crate) fn classify_write(path: &str, schema: &crate::StateView) -> WriteOwner {
    if namespace_of(path) == Some(Namespace::App) {
        WriteOwner::AppReadonly
    } else if namespace_of(path) == Some(Namespace::Data) {
        WriteOwner::ScreenData
    } else if is_reserved_quest_path(path) {
        WriteOwner::QuestReserved
    } else if is_entry_path(path) {
        WriteOwner::EntryReserved
    } else if lute_manifest::semantics::cel_paths::is_prev_path(path) {
        WriteOwner::PrevReserved
    } else if lute_manifest::clock::is_clock_path(path) {
        WriteOwner::ClockReserved
    } else if path.starts_with("scene.choices.") || path.starts_with("scene.visited.") {
        WriteOwner::SceneRecord
    } else if path == "occasion" || path.starts_with("occasion.") {
        WriteOwner::OccasionReserved
    } else if engine_owned(path, schema) {
        WriteOwner::Engine
    } else {
        WriteOwner::Content
    }
}

/// `path` is declared `owner: engine`, directly or through the declared
/// ancestor it is a field of.
fn engine_owned(path: &str, schema: &crate::StateView) -> bool {
    let owned = |d: &crate::meta::StateDecl| d.owner == Some(lute_manifest::types::Owner::Engine);
    if let Some(decl) = schema.get(path) {
        return owned(decl);
    }
    schema.nearest_ancestor(path).is_some_and(|(_, d)| owned(d))
}

/// Why the engine owns `path` — a scene record, an `occasion.*` path or an
/// `owner: engine` path (`owner`) — as `(code, why)`: one message shape for
/// all three, so [`write_fault`] formats them with one literal.
fn reserved_write_why(
    owner: &WriteOwner,
    path: &str,
    schema: &crate::StateView,
) -> (&'static str, &'static str) {
    let scene_record = matches!(owner, WriteOwner::SceneRecord);
    let occasion = matches!(owner, WriteOwner::OccasionReserved);
    if scene_record && path.starts_with("scene.choices.") {
        (
            "E-QUEST-RESERVED-WRITE",
            "`scene.choices.<id>` records which choice a branch or hub took; the engine \
             writes it when a choice is taken — keep your own record in a `run.` path",
        )
    } else if scene_record {
        (
            "E-QUEST-RESERVED-WRITE",
            "`scene.visited.<hub>.<choice>` records whether that hub choice was taken in this \
             presentation; the engine writes it when the choice is picked — keep your own record \
             in a `run.` path",
        )
    } else if occasion && path.starts_with("occasion.payload") {
        (
            "E-QUEST-RESERVED-WRITE",
            "the payload comes from the raise — in `lute play`, the `occasion:` step's \
             `payload:`; in a trace or test, the mock",
        )
    } else if occasion {
        (
            "E-QUEST-RESERVED-WRITE",
            "`occasion.*` describes the raise a beat answers and is read-only — its target \
             comes from the raise (`target:` on the `occasion:` step)",
        )
    } else if schema
        .clock()
        .is_some_and(|c| c.day == path || c.slot.as_deref() == Some(path))
    {
        // dsl 0.28.0 (T3-52): the clock's own paths move only with the
        // clock — an `engine:` write would move it without raising.
        (
            E_ENGINE_OWNED_WRITE,
            "it is the declared clock's position, which only the engine moves — in `lute \
             play`, move the clock with an `advance:` step",
        )
    } else {
        (
            E_ENGINE_OWNED_WRITE,
            "it is declared `owner: engine` — the engine writes it and content may only \
             read it; in `lute play` write it with an `engine:` step, in a trace/test with \
             a mock",
        )
    }
}

/// Why `writer` (`` `::set` ``, or a plugin directive's declared effect,
/// dsl 0.28.0 T1-18) cannot write `path`, as `(code, message)`: the
/// write-policy verdict ([`classify_write`]) — `app.*` and `data.*` are
/// read-only to content, a reserved quest/entry/prev/clock/record/occasion
/// path is the engine's, an `owner: engine` path is written only by the
/// engine — and then declaredness (§7.3.4/§9.4): the target must resolve to a
/// declared state path; §9.1 admits no bare, un-namespaced state names, so
/// BOTH a declared-tier path absent from the schema AND a non-tier target
/// (`foo.bar`) are undeclared. `None` for a declared content path.
pub(crate) fn write_fault(
    path: &str,
    schema: &crate::StateView,
    writer: &str,
) -> Option<(&'static str, String)> {
    match classify_write(path, schema) {
        WriteOwner::AppReadonly => {
            return Some((
                "E-APP-READONLY",
                format!(
                    "{writer} cannot write `{path}`: the `app.*` namespace is read-only to \
                     content (dsl §9.5); the engine/settings layer owns these writes"
                ),
            ))
        }
        WriteOwner::ScreenData => {
            return Some((
                "E-APP-READONLY",
                format!(
                    "{writer} cannot write `{path}`: `data.*` is the data of a screen, which the \
                     host gives and content only reads — keep story state in a `run.`, `user.` or \
                     `scene.` path"
                ),
            ))
        }
        WriteOwner::QuestReserved => {
            return Some((
                "E-QUEST-RESERVED-WRITE",
                format!(
                    "{writer} cannot write `{path}`: it is a reserved quest path, \
                     engine-populated and author-unwritable (dsl 0.2.0 §5.2, §5.4)"
                ),
            ))
        }
        WriteOwner::EntryReserved => {
            return Some((
                "E-QUEST-RESERVED-WRITE",
                format!(
                    "{writer} cannot write `{path}`: `entry.*` paths are reserved — \
                     `entry.<id>.read` is engine-written when an entry is first presented \
                     (dsl 0.19.0 §5)"
                ),
            ))
        }
        WriteOwner::PrevReserved => {
            let message = if path.starts_with("prev.season.") {
                format!(
                    "{writer} cannot write `{path}`: `prev.season.<name>.*` is the read-only \
                     mirror of the values the season's previous window ended with, copied by \
                     the engine when the season opens (dsl 0.27.0 §5)"
                )
            } else {
                format!(
                    "{writer} cannot write `{path}`: `prev.run.*` is the read-only mirror of \
                     the value `run.*` had when the previous run ended, snapshotted by the \
                     engine (dsl 0.23.0 §6)"
                )
            };
            return Some(("E-QUEST-RESERVED-WRITE", message));
        }
        WriteOwner::ClockReserved => {
            return Some((
                "E-QUEST-RESERVED-WRITE",
                format!(
                    "{writer} cannot write `{path}`: `clock.*` is derived from the declared \
                     clock's `day` and `slot` paths and is read-only; the engine moves the \
                     clock (in `lute play`, move it with an `advance:` step)"
                ),
            ))
        }
        owner @ (WriteOwner::SceneRecord | WriteOwner::OccasionReserved | WriteOwner::Engine) => {
            let (code, why) = reserved_write_why(&owner, path, schema);
            return Some((code, format!("{writer} cannot write `{path}`: {why}")));
        }
        WriteOwner::Content => {}
    }
    if resolve_type(path, schema).is_some() {
        return None;
    }
    let message = if namespace_of(path).is_some() {
        let mut m =
            format!("{writer} target `{path}` is not declared in the `state:` schema (dsl §7.3.4)");
        // dsl 0.5.0 §2.2 "did you mean": suggest the nearest declared path
        // within a small edit distance, advisory text only. dsl 0.28.0
        // (T1-18): a season path that leaves out its season names the
        // declared one holding that path.
        if let Some(sugg) = crate::cel_paths::nearest_declared_path(path, schema, 2) {
            m.push_str(&format!(" — did you mean `{sugg}`?"));
        } else if let Some(sugg) = season_path_for(path, schema) {
            m.push_str(&format!(
                " — a season path names its season, `season.<name>.<path>`: did you mean \
                 `{sugg}`?"
            ));
        }
        m
    } else {
        format!(
            "{writer} target `{path}` is not a state path: it must begin with a \
             `scene.`/`run.`/`user.`/`app.` namespace (dsl §7.3.4/§9.1)"
        )
    };
    Some(("E-UNDECLARED", message))
}

/// The declared `season.<name>.<rest>` path a `season.<rest>` (the season
/// left out) means, when exactly one season declares `<rest>`.
fn season_path_for(path: &str, schema: &crate::StateView) -> Option<String> {
    let rest = path.strip_prefix("season.")?;
    let mut hits = schema.with_prefix("season.").map(|(k, _)| k).filter(|k| {
        k.strip_prefix("season.")
            .and_then(|s| s.split_once('.'))
            .is_some_and(|(_, r)| r == rest)
    });
    let first = hits.next()?;
    hits.next().is_none().then(|| first.into_owned())
}

/// Check a `::set` directive's target write-policy and op/type compatibility
/// (dsl §7.3.4, §9.5). Reads nothing from `Ctx` today; it is threaded for
/// parity with the other `check_*` entrypoints and for future modes. A target
/// spelled with a name that is not an identifier after a `.` is the parser's
/// `E-PATH-IDENT`; the path it names is judged here as any other.
pub fn check_set(set: &Set, schema: &crate::StateView, _ctx: &Ctx<'_>) -> Vec<Diagnostic> {
    let mut diags = Vec::new();

    // Write policy (dsl §9.5, dsl 0.2.0 §5.4) and declaredness (§7.3.4/§9.4):
    // a policy fault short-circuits — it is never additionally reported
    // undeclared or op/type-mismatched (its declaration and value shape are
    // engine business).
    if let Some((code, message)) = write_fault(&set.path, schema, "`::set`") {
        diags.push(diag(code, message, set.path_span));
        return diags;
    }
    let Some(ty) = resolve_type(&set.path, schema) else {
        return diags;
    };

    // §7.3.4 op/type matrix. `=` is a pure write (any type); the compound ops
    // read-modify-write a numeric accumulator and require an `int` or `double`
    // target.
    if is_compound_op(&set.op) && !matches!(ty, Type::Int | Type::Double) {
        diags.push(diag(
            "E-SET-OP-TYPE",
            format!(
                "compound assignment `{}` requires an `int` or `double` target, but `{}` is \
                 declared `{}` (dsl §7.3.4)",
                set.op,
                set.path,
                type_name(ty)
            ),
            set.span,
        ));
    }

    diags
}

/// `+=` / `-=` / `*=` are compound (read-modify-write) ops; `=` is a pure write.
fn is_compound_op(op: &str) -> bool {
    matches!(op, "+=" | "-=" | "*=")
}

/// Resolve the declared [`Type`] of a state path against the schema: an exact
/// `state:` key, or a descendant field reached by walking `Record`/`Map` types
/// from the nearest declared ancestor. Returns `None` when no declared ancestor
/// covers the path (→ `E-UNDECLARED`).
pub(crate) fn resolve_type<'s>(path: &str, schema: &'s crate::StateView) -> Option<&'s Type> {
    if let Some(decl) = schema.get(path) {
        return Some(&decl.ty);
    }
    // Nearest declared ancestor (longest matching key prefix), then descend the
    // remaining dotted segments through Record fields / Map values.
    let (key, decl) = schema.nearest_ancestor(path)?;
    let rest = &path[key.len() + 1..];
    descend(&decl.ty, rest)
}

/// Walk `ty` through the remaining `.`-separated `segments`, following `Record`
/// field types and `Map` value types. `None` if a segment has no field / the
/// type is not descendable.
fn descend<'s>(ty: &'s Type, segments: &str) -> Option<&'s Type> {
    let mut cur = ty;
    for seg in segments.split('.') {
        cur = match cur {
            Type::Record(fields) => &fields.iter().find(|f| f.name == seg)?.ty,
            Type::Map { value, .. } => value,
            _ => return None,
        };
    }
    Some(cur)
}

/// Human-readable type name for diagnostics.
fn type_name(ty: &Type) -> &'static str {
    match ty {
        Type::Bool => "bool",
        Type::Int => "int",
        Type::Double => "double",
        Type::Str => "str",
        Type::Text => "text",
        Type::Enum(_) => "enum",
        Type::List(_) => "list",
        Type::Record(_) => "record",
        Type::Map { .. } => "map",
        Type::EnumFromOption(_) => "enumFromOption",
        Type::ProviderRef(_) => "providerRef",
        Type::Domain(_) => "domain",
        Type::Entity(_) => "entity",
        Type::SlotId { .. } => "slotId",
        Type::AssetKind(_) => "assetKind",
        Type::NarrativeTime => "narrativeTime",
        Type::Action => "action",
        Type::Component => "component",
        Type::Scalar => "scalar",
    }
}

/// Build a `Layer::Staging` error diagnostic (`::set` is a staging directive,
/// dsl §7.3.4).
fn diag(code: &str, message: String, span: Span) -> Diagnostic {
    Diagnostic {
        code: code.to_string(),
        severity: Severity::Error,
        message,
        evidence: None,
        span,
        layer: Layer::Staging,
        fixits: Vec::new(),
        provenance: None,
        covered: Vec::new(),
        related: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ctx::Env;
    use crate::meta::{StateDecl, StateSchema};
    use crate::StateView;
    use lute_syntax::ast::{CelKind, CelSlot};
    use std::sync::LazyLock;

    fn test_span() -> Span {
        Span {
            byte_start: 0,
            byte_end: 0,
            line: 1,
            column: 1,
            utf16_range: (0, 0),
        }
    }

    fn set(path: &str, op: &str, rhs: &str) -> Set {
        Set {
            path: path.to_string(),
            path_span: test_span(),
            op: op.to_string(),
            expr: CelSlot::raw(CelKind::SetExpr, rhs.to_string(), test_span()),
            span: test_span(),
            when: None,
        }
    }

    fn decl(ty: Type, namespace: Namespace) -> StateDecl {
        StateDecl {
            ty,
            default: None,
            namespace,
            owner: None,
        }
    }

    fn schema_of(path: &str, ty: Type, namespace: Namespace) -> StateView {
        let mut s = StateSchema::default();
        s.decls.insert(path.to_string(), decl(ty, namespace));
        s.into()
    }

    fn schema_app_lang() -> StateView {
        schema_of("app.lang", Type::Str, Namespace::App)
    }

    fn schema_bool_flag() -> StateView {
        schema_of("scene.flags.saw", Type::Bool, Namespace::Scene)
    }

    fn schema_number() -> StateView {
        schema_of("scene.affect.marina", Type::Int, Namespace::Scene)
    }

    fn ctx() -> Ctx<'static> {
        static ENV: LazyLock<Env> = LazyLock::new(Env::default);
        Ctx {
            env: &ENV,
            in_match: false,
            match_subject: None,
        }
    }

    #[test]
    fn app_write_errors() {
        let errs = check_set(&set("app.lang", "=", "'en'"), &schema_app_lang(), &ctx());
        assert!(errs.iter().any(|e| e.code == "E-APP-READONLY"));
    }

    #[test]
    fn screen_data_is_read_only_to_content_declared_or_not() {
        let declared = schema_of("data.count", Type::Int, Namespace::Data);
        for schema in [declared, StateView::default()] {
            let errs = check_set(&set("data.count", "=", "1"), &schema, &ctx());
            let codes: Vec<&str> = errs.iter().map(|e| e.code.as_str()).collect();
            assert_eq!(codes, ["E-APP-READONLY"], "{errs:?}");
            assert!(errs[0].message.contains("`data.*`"), "{}", errs[0].message);
        }
    }

    #[test]
    fn bool_compound_assign_errors() {
        let errs = check_set(
            &set("scene.flags.saw", "+=", "1"),
            &schema_bool_flag(),
            &ctx(),
        );
        assert!(errs.iter().any(|e| e.code == "E-SET-OP-TYPE"));
    }

    #[test]
    fn number_increment_ok() {
        let errs = check_set(
            &set("scene.affect.marina", "+=", "1"),
            &schema_number(),
            &ctx(),
        );
        assert!(errs.is_empty(), "{errs:?}");
    }

    // ---- Coverage beyond the brief's three (matrix corners) -----------------

    #[test]
    fn undeclared_state_target_errors() {
        // A state-tier path absent from the schema → E-UNDECLARED.
        let errs = check_set(
            &set("run.hp", "=", "1"),
            &crate::StateView::default(),
            &ctx(),
        );
        assert!(errs.iter().any(|e| e.code == "E-UNDECLARED"), "{errs:?}");
    }

    #[test]
    fn bool_plain_assign_ok() {
        // `=` is a pure write, valid for a bool target.
        let errs = check_set(
            &set("scene.flags.saw", "=", "true"),
            &schema_bool_flag(),
            &ctx(),
        );
        assert!(errs.is_empty(), "{errs:?}");
    }

    #[test]
    fn number_plain_assign_ok() {
        let errs = check_set(
            &set("scene.affect.marina", "=", "5"),
            &schema_number(),
            &ctx(),
        );
        assert!(errs.is_empty(), "{errs:?}");
    }

    #[test]
    fn number_multiply_assign_ok() {
        let errs = check_set(
            &set("scene.affect.marina", "*=", "2"),
            &schema_number(),
            &ctx(),
        );
        assert!(errs.is_empty(), "{errs:?}");
    }

    #[test]
    fn str_compound_assign_errors() {
        // `+=` on a str target is an op/type mismatch (numbers only).
        let errs = check_set(&set("app.lang", "+=", "'x'"), &schema_app_lang(), &ctx());
        // app.* short-circuits to read-only before the op/type matrix runs.
        assert!(errs.iter().any(|e| e.code == "E-APP-READONLY"), "{errs:?}");
        assert!(!errs.iter().any(|e| e.code == "E-SET-OP-TYPE"), "{errs:?}");
    }

    #[test]
    fn descended_record_field_type_gates_op() {
        // `run.player` declared as a record; `run.player.name` is a str field →
        // a compound op on it is E-SET-OP-TYPE.
        let mut schema = StateSchema::default();
        schema.decls.insert(
            "run.player".to_string(),
            decl(
                Type::Record(vec![lute_manifest::types::Field {
                    name: "name".to_string(),
                    ty: Type::Str,
                    default: None,
                    required: false,
                    shape: None,
                }]),
                Namespace::Run,
            ),
        );
        let errs = check_set(&set("run.player.name", "+=", "'x'"), &schema.into(), &ctx());
        assert!(errs.iter().any(|e| e.code == "E-SET-OP-TYPE"), "{errs:?}");
    }

    #[test]
    fn non_state_target_errors() {
        // C3 (dsl §7.3.4/§9.1): a `::set` target with no known tier (`foo.bar`) is
        // not a declared state path — §9.1 admits no bare, un-namespaced names — so
        // it MUST be reported, not silently accepted.
        let errs = check_set(
            &set("foo.bar", "+=", "1"),
            &crate::StateView::default(),
            &ctx(),
        );
        assert!(
            errs.iter().any(|e| e.code == "E-UNDECLARED"),
            "non-tier ::set target must be diagnosed, got {errs:?}"
        );
    }

    #[test]
    fn undeclared_target_near_a_declared_path_suggests_it() {
        // dsl 0.5.0 §2.2 "did you mean": `scene.trsut` is one transposition
        // away from the declared `scene.trust`.
        let schema = schema_of("scene.trust", Type::Bool, Namespace::Scene);
        let errs = check_set(&set("scene.trsut", "=", "true"), &schema, &ctx());
        let e = errs
            .iter()
            .find(|e| e.code == "E-UNDECLARED")
            .unwrap_or_else(|| panic!("{errs:?}"));
        assert!(
            e.message.contains("did you mean `scene.trust`"),
            "{}",
            e.message
        );
    }
}
