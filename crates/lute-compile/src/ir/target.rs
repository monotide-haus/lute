//! Compiler-side resolution of a beat's authored `target` and `for`.

use lute_ir::{ForKind, TargetKind};

/// Compiler-side resolution of a [`TargetKind`]: it needs the checker.
pub trait TargetKindExt {
    /// Resolve a beat's authored `target` on occasion `on`: `Some` only for
    /// a well-formed `kind:<kind>` target the checker accepted
    /// ([`lute_check::beats::kind_target_members`]).
    fn resolve(
        on: &str,
        target: Option<&str>,
        occasions: &std::collections::BTreeMap<String, lute_manifest::schema::OccasionDecl>,
        kinds: &std::collections::BTreeMap<String, lute_manifest::relations::EntityKindDecl>,
    ) -> Option<TargetKind>;
}

impl TargetKindExt for TargetKind {
    fn resolve(
        on: &str,
        target: Option<&str>,
        occasions: &std::collections::BTreeMap<String, lute_manifest::schema::OccasionDecl>,
        kinds: &std::collections::BTreeMap<String, lute_manifest::relations::EntityKindDecl>,
    ) -> Option<TargetKind> {
        let kind = lute_check::kind_target(target?)?;
        let (prefix, members) =
            lute_check::beats::kind_target_members(occasions.get(on)?, kind, kinds).ok()?;
        Some(TargetKind {
            kind: kind.to_string(),
            prefix,
            members,
        })
    }
}

/// Compiler-side resolution of a [`ForKind`]: it needs the checker.
pub trait ForKindExt {
    /// Resolve a beat's authored `for` on occasion `on`: `Some` only for a
    /// value the checker accepted ([`lute_check::occasion_bind::for_kind_members`]).
    fn resolve(
        on: &str,
        for_kind: Option<&str>,
        has_target: bool,
        occasions: &std::collections::BTreeMap<String, lute_manifest::schema::OccasionDecl>,
        kinds: &std::collections::BTreeMap<String, lute_manifest::relations::EntityKindDecl>,
    ) -> Option<ForKind>;
}

impl ForKindExt for ForKind {
    fn resolve(
        on: &str,
        for_kind: Option<&str>,
        has_target: bool,
        occasions: &std::collections::BTreeMap<String, lute_manifest::schema::OccasionDecl>,
        kinds: &std::collections::BTreeMap<String, lute_manifest::relations::EntityKindDecl>,
    ) -> Option<ForKind> {
        let (kind, members) = lute_check::occasion_bind::for_kind_members(
            on, for_kind?, has_target, occasions, kinds,
        )
        .ok()?;
        Some(ForKind { kind, members })
    }
}
