use std::collections::BTreeMap;

use sha2::{Digest, Sha256};

/// Return a SHA-256 digest as lowercase hexadecimal.
pub fn sha256_hex(bytes: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(bytes);
    hex_lower(&h.finalize())
}

fn hex_lower(digest: &[u8]) -> String {
    use std::fmt::Write;
    digest
        .iter()
        .fold(String::with_capacity(digest.len() * 2), |mut out, byte| {
            let _ = write!(out, "{byte:02x}");
            out
        })
}

use crate::permissions::Permissions;
use crate::schema::{
    AssetKindDecl, BridgeCapability, CastMember, DefDecl, DirectiveDecl, EventDecl, FunctionDecl,
    HostTokenDecl, OccasionDecl, ProviderDecl, RewardKindDecl, StateShape, StateTemplate,
};
use crate::types::Literal;

/// The built-in quest lifecycle events (dsl 0.2.0 §6.6): quest-scoped, fired
/// by the engine, usable as `<on event=…>`. NOT capability-provided (§4.5) —
/// the single source of truth shared by `assemble`'s reserved-name check and
/// the checker's `E-UNKNOWN-EVENT`.
pub const BUILTIN_LIFECYCLE_EVENTS: &[&str] = &["questActive", "questComplete", "questFailed"];

#[derive(Clone, Debug, Default)]
pub struct CapabilitySnapshot {
    pub version: String,                           // capabilitySnapshot
    pub plugins: BTreeMap<String, ResolvedPlugin>, // id -> {version, options}
    pub enums: BTreeMap<String, Vec<String>>,
    /// Enum-style named vocabularies folded from each active plugin's `enums`
    /// export (plugin foundation A2), referenced by `Type::Domain(name)`
    /// (foundation A1) and resolved at check-stage. Keyed the same as
    /// `enums`; kept as a distinct map (rather than reusing `enums` directly)
    /// so a later task can grow registry-backed domains without perturbing
    /// the existing `enums`/`EnumFromOption` surface. A cross-plugin name
    /// collision is dropped (first owner wins) and reported as
    /// `E-DOMAIN-DUP` by `assemble` — see `assemble.rs`'s `merge_map`.
    pub domains: BTreeMap<String, Domain>,
    pub directives: BTreeMap<String, DirectiveDecl>, // by ::name
    /// Screen documents: the components, by tag name. A namespace apart from
    /// [`Self::directives`], so a component may share a directive's name.
    /// `permissions.directives` does not filter them; `permissions.kinds`
    /// does, by `screen`. GUARDED in [`capability_version`].
    pub elements: BTreeMap<String, DirectiveDecl>,
    /// The `catalogId` the active plugins declare, which a screen document's
    /// surface names. GUARDED in [`capability_version`].
    pub catalog_id: Option<String>,
    /// Catalog functions (`functions:` export), by name. GUARDED in
    /// [`capability_version`].
    pub functions: BTreeMap<String, FunctionDecl>,
    /// Owning plugin for each resolved directive. Core directives are owned by
    /// `lute.core`; plugin directives retain their package id in compiled IR.
    pub directive_owners: BTreeMap<String, String>,
    pub providers: BTreeMap<String, ProviderDecl>,
    pub state_shapes: BTreeMap<String, StateShape>,
    pub state_templates: BTreeMap<String, StateTemplate>,
    pub asset_kinds: BTreeMap<String, AssetKindDecl>,
    pub bridge_capabilities: BTreeMap<(String, String), BridgeCapability>,
    pub defs: BTreeMap<String, DefDecl>,
    pub frontmatter: BTreeMap<String, crate::types::Type>,
    /// Installed-but-inactive tag → owning plugin id (plugin §11.2 fix-it). Not
    /// part of the resolved capability surface, so NOT folded into the version.
    pub inactive: BTreeMap<String, String>,
    pub events: BTreeMap<String, EventDecl>,
    /// Plugin-declared stamp attributes (plugin §14.1 `stampAttrs:`, 0.50.0
    /// §3), folded from every active plugin's `stampattrs` export and
    /// indexed by surface. A cross-cutting entry (no `on:`) is admissible on
    /// every directive with a stamp carrier and on every content line; a
    /// scoped entry only on the surfaces its `on:` names. Each surface's own
    /// attributes win; a stamp lowers into the IR record's nested `stamps`
    /// object (`Stamp.stamps`, 0.49.0 §3.1), never its own fields. A name
    /// colliding with a reserved stamp key is rejected at assembly
    /// (`E-PLUGIN-RESERVED-STAMP-ATTR`), so a plugin stamp never reads as
    /// the core stamp.
    pub stamp_attrs: crate::stamps::StampAttrs,
    /// Plugin-declared reward kinds (dsl 0.16.0 §4 `rewardKinds:`) folded
    /// from every active plugin's `rewardKinds` export. Consumed by the
    /// checker's `E-REWARD-KIND` closure; the empty map means "shape-only"
    /// (no vocabulary declared). GUARDED in [`capability_version`] like
    /// `events`/`stampAttrs`/`domains` so a snapshot with no declared
    /// vocabulary hashes byte-identically to a pre-`rewardKinds` snapshot.
    /// Task 4 introduces the loader and the full [`RewardKindDecl`]
    /// contract; Task 2 lands the empty-by-default field so downstream
    /// checker work can read it.
    pub reward_kinds: BTreeMap<String, RewardKindDecl>,
    /// Plugin-declared occasions (dsl 0.21.0 §2 `occasions:`) folded from
    /// every active plugin's `occasions` export. Consumed by the checker's
    /// `E-OCCASION-UNKNOWN` closure and beat analysis; the empty map means
    /// "shape-only" (any identifier is an occasion). GUARDED in
    /// [`capability_version`] exactly like `rewardKinds`.
    pub occasions: BTreeMap<String, OccasionDecl>,
    /// The plugin that declares each of [`Self::occasions`] — what a message
    /// about an occasion's contract names (0.51.0 `W-OCCASION-NEVER-RAISED`).
    /// Not part of the resolved capability surface, so NOT folded into the
    /// version (the `inactive` precedent).
    pub occasion_owners: BTreeMap<String, String>,
    /// Plugin-declared cast (dsl 0.23.0 §7 `cast:`), keyed by speaker id.
    /// Empty = speakers stay shape-only; populated, a speaker outside it is
    /// `E-CAST-UNKNOWN`. GUARDED in [`capability_version`] like `occasions`.
    pub cast: BTreeMap<String, CastMember>,
    /// Host interpolation tokens (0.50.0 §4.1): `lute.core`'s `userName` and
    /// every active plugin's `hostTokens` export, by name. A bare
    /// `{{name}}` interpolation is checked against it. Only the tokens a
    /// plugin other than `lute.core` declares fold into
    /// [`capability_version`], so a project without plugin tokens keeps its
    /// stamp.
    pub host_tokens: BTreeMap<String, HostTokenDecl>,
    pub permissions: Permissions,
    /// Project policy consumed by the checker, not part of the capability
    /// surface. It is deliberately excluded from [`capability_version`] and
    /// from serialized authoring-surface output.
    pub identity_require_stable: bool,
    /// 0.41.0 §3.2: declarations of the active plugins that are declared but
    /// invalid (a `type: number`, or a reference to such a declaration),
    /// keyed by `(kind, name)` — `("directive", "check")`. Kept out of the
    /// resolved surface above and out of [`capability_version`]: the checker
    /// reads them only so a use is attributed to the invalid declaration
    /// instead of reported unknown.
    pub invalid: BTreeMap<(String, String), InvalidDecl>,
    /// Active plugins that failed to load, by id, with their first error —
    /// the cause a document's unknown directive tags are attributed to.
    pub failed: BTreeMap<String, InvalidDecl>,
}

/// A declaration the toolchain keeps by name although it does not parse
/// (0.41.0 §3.2): what its dependants name as the reason they are not
/// checked.
#[derive(Clone, Debug, PartialEq)]
pub struct InvalidDecl {
    /// The invalid declaration a dependant names — itself, or the one it
    /// references (`dice.check` for a directive calling an invalid bridge).
    pub cause: String,
    /// The code reported at the cause.
    pub code: String,
    /// `file:line` of the cause, the file relative to the plugins
    /// directory (`game.occasions/bridge/dice.yaml:8`).
    pub site: Option<String>,
    /// The literal values the declaration itself gives (its `default:`),
    /// which the `E-TYPE-NUMBER` `int` suggestion starts from.
    pub seen: Vec<f64>,
}

impl InvalidDecl {
    /// `` (<code> at <site>) `` — the parenthesis of a
    /// `W-DEPENDS-ON-INVALID` naming this cause.
    pub fn origin(&self) -> String {
        match &self.site {
            Some(site) => format!("{} at {site}", self.code),
            None => self.code.clone(),
        }
    }
}

/// An enum-style named vocabulary: an ordered member list, same shape as an
/// `enums` entry. See `CapabilitySnapshot::domains`.
///
/// `open` distinguishes the two data-catalog foundation A3 declaration shapes
/// (0.3.0 draft §3.1 `entities:`): `false` (the default — every plugin/core
/// `enums` fold and a project `enums:`/`entities: { members: […] }` entry) is
/// a CLOSED, statically-enumerable domain — `members` is authoritative and
/// membership is checked against it. `true` (a project `entities: { open:
/// engine }` entry, `lute-manifest::entities::parse_entities`) is an
/// OPEN/registry-style domain: ids are minted by the engine at runtime, not
/// enumerable at compile time, so `members` stays empty and a later checker
/// task (A4) must treat membership as always-accept (or provider-backed)
/// rather than closed-list membership.
#[derive(Clone, Default)]
pub struct Domain {
    pub members: Vec<String>,
    pub open: bool,
    /// dsl 0.9.0 D-D: the member the compiler substitutes when the slot is
    /// absent. Declared, never hardcoded — this replaced `lute-check`'s
    /// `DEFAULT_ANCHOR`. Required for the `anchor` slot
    /// ([`crate::validate::SLOT_REQUIRES_DEFAULT`]), rejected elsewhere.
    pub default: Option<String>,
    /// dsl 0.9.0 D-D: the members that end a character's presence on stage.
    /// Declared, never inferred — this replaced the `fadeOut*`/`exit*`/`hide`
    /// prefix heuristic that `lute-check::inject` and `lute-compile::lower`
    /// each carried their own copy of. Required for the `action` slot
    /// ([`crate::validate::SLOT_REQUIRES_EXITS`]), rejected elsewhere.
    pub exits: Vec<String>,
    /// dsl 0.40.0 §2.2: the `musicPlayback` members that stop current music.
    /// Declared, never inferred; optional for that slot and rejected elsewhere.
    pub stops: Vec<String>,
    /// dsl 0.24.0 §1: display label per member (`labels: { sun: Sunday }`),
    /// which a `{{…}}` interpolation of a value of this domain renders instead
    /// of the member id. Partial: a member without a label renders its id.
    /// Every key is a member (`E-ENUM-LABEL-NOT-MEMBER`, [`crate::validate`]).
    pub labels: BTreeMap<String, String>,
}

/// Hand-written so a domain without `labels` or `stops` prints exactly as it
/// did before those fields existed: `capabilitySnapshot` folds this `Debug`,
/// and a vocabulary that declares neither keeps its stamp. Declared labels and
/// stops DO fold in because they affect emitted output.
impl std::fmt::Debug for Domain {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut s = f.debug_struct("Domain");
        s.field("members", &self.members)
            .field("open", &self.open)
            .field("default", &self.default)
            .field("exits", &self.exits);
        if !self.stops.is_empty() {
            s.field("stops", &self.stops);
        }
        if !self.labels.is_empty() {
            s.field("labels", &self.labels);
        }
        s.finish()
    }
}

#[derive(Clone, Debug)]
pub struct ResolvedPlugin {
    pub version: String,
    pub options: BTreeMap<String, Literal>,
    /// The plugin manifest's declared `options[].default` values, by option
    /// name (0.41.1 §3.4): what an option the profile leaves unset is worth
    /// to a check that needs its value (`enumFromOption`). Declaration data,
    /// not resolved activation, so it is NOT folded into the capability
    /// version — the snapshot hash reads `options` only.
    pub option_defaults: BTreeMap<String, Literal>,
}

impl CapabilitySnapshot {
    pub fn builder() -> SnapshotBuilder {
        SnapshotBuilder::default()
    }

    pub fn directive(&self, name: &str) -> Option<&DirectiveDecl> {
        self.directives.get(name)
    }

    /// The component a screen document's tag `name` names.
    pub fn element(&self, name: &str) -> Option<&DirectiveDecl> {
        self.elements.get(name)
    }

    pub fn event(&self, name: &str) -> Option<&EventDecl> {
        self.events.get(name)
    }

    pub fn directive_owner(&self, name: &str) -> Option<&str> {
        self.directive_owners.get(name).map(String::as_str)
    }

    /// Conjoin a trusted host/project ceiling and restamp the capability
    /// surface. An unrestricted ceiling preserves the existing version bytes.
    pub fn restrict_permissions(&mut self, permissions: &Permissions) {
        self.permissions.restrict(permissions);
        self.version = capability_version(self);
    }
}

#[derive(Debug, Default)]
pub struct SnapshotBuilder {
    plugins: BTreeMap<String, ResolvedPlugin>,
}

impl SnapshotBuilder {
    pub fn plugin(mut self, id: &str, version: &str, opts: &[(&str, Literal)]) -> Self {
        self.plugins.insert(
            id.into(),
            ResolvedPlugin {
                version: version.into(),
                options: opts
                    .iter()
                    .map(|(k, v)| (k.to_string(), v.clone()))
                    .collect(),
                option_defaults: BTreeMap::new(),
            },
        );
        self
    }

    pub fn build(self) -> CapabilitySnapshot {
        let mut snap = CapabilitySnapshot {
            plugins: self.plugins,
            ..Default::default()
        };
        snap.version = capability_version(&snap);
        snap
    }
}

/// plugin §13: deterministic content hash over the whole resolved capability
/// surface — plugin ids+versions+option objects, directives, enums, domains,
/// providers, state shapes, bridge capabilities, defs, and frontmatter. Every generated
/// artifact is stamped with this so a consumer can refuse a mismatched snapshot;
/// any drift in a populated field yields a different version. `snap.version`
/// itself is excluded (it is the output). Each field is written under a distinct
/// section marker so a value in one field can never alias a value in another, and
/// BTreeMap iteration is sorted -> order-independent by construction. NOTE: schema
/// values are folded via their `Debug` representation, which is stable *within* a
/// build but not guaranteed byte-identical across compiler versions; treat the
/// version as a per-build content stamp, not a cross-toolchain-portable identifier.
pub fn capability_version(snap: &CapabilitySnapshot) -> String {
    let mut h = Sha256::new();
    h.update(b"plugins\n");
    for (id, p) in &snap.plugins {
        h.update(id.as_bytes());
        h.update(b"@");
        h.update(p.version.as_bytes());
        for (k, v) in &p.options {
            h.update(b"|");
            h.update(k.as_bytes());
            h.update(b"=");
            h.update(format!("{v:?}").as_bytes());
        }
        h.update(b";");
    }
    h.update(b"\ndirectives\n");
    for (name, d) in &snap.directives {
        h.update(name.as_bytes());
        h.update(b"=");
        h.update(format!("{d:?}").as_bytes());
        h.update(b";");
    }
    h.update(b"\nenums\n");
    for (name, variants) in &snap.enums {
        h.update(name.as_bytes());
        h.update(b"=");
        h.update(format!("{variants:?}").as_bytes());
        h.update(b";");
    }
    h.update(b"\nproviders\n");
    for (name, p) in &snap.providers {
        h.update(name.as_bytes());
        h.update(b"=");
        h.update(format!("{p:?}").as_bytes());
        h.update(b";");
    }
    h.update(b"\nstateShapes\n");
    for (name, s) in &snap.state_shapes {
        h.update(name.as_bytes());
        h.update(b"=");
        h.update(format!("{s:?}").as_bytes());
        h.update(b";");
    }
    h.update(b"\nstateTemplates\n");
    for (name, t) in &snap.state_templates {
        h.update(name.as_bytes());
        h.update(b"=");
        h.update(format!("{t:?}").as_bytes());
        h.update(b";");
    }
    h.update(b"\nassetKinds\n");
    for (name, k) in &snap.asset_kinds {
        h.update(name.as_bytes());
        h.update(b"=");
        h.update(format!("{k:?}").as_bytes());
        h.update(b";");
    }
    h.update(b"\nbridgeCapabilities\n");
    for ((service, operation), c) in &snap.bridge_capabilities {
        h.update(service.as_bytes());
        h.update(b".");
        h.update(operation.as_bytes());
        h.update(b"=");
        h.update(format!("{c:?}").as_bytes());
        h.update(b";");
    }
    h.update(b"\ndefs\n");
    for (name, d) in &snap.defs {
        h.update(name.as_bytes());
        h.update(b"=");
        h.update(format!("{d:?}").as_bytes());
        h.update(b";");
    }
    h.update(b"\nfrontmatter\n");
    for (key, ty) in &snap.frontmatter {
        h.update(key.as_bytes());
        h.update(b"=");
        h.update(format!("{ty:?}").as_bytes());
        h.update(b";");
    }
    // GUARDED: only fold `events` when populated, so an event-LESS snapshot
    // hashes byte-identically to a pre-events snapshot (no lute-compile golden
    // churn for packages that don't use the dsl 0.2.0 §4.5 events export).
    if !snap.events.is_empty() {
        h.update(b"\nevents\n");
        for (name, e) in &snap.events {
            h.update(name.as_bytes());
            h.update(b"=");
            h.update(format!("{e:?}").as_bytes());
            h.update(b";");
        }
    }
    // GUARDED for the same reason as `events` above: a snapshot with no
    // plugin-declared stamp vocabulary hashes byte-identically to a
    // pre-`stampAttrs` snapshot. A CHANGED stamp vocabulary IS a changed
    // capability surface (plugin §14.1), so once populated it folds in
    // unconditionally; an entry's `on:` folds in only when written
    // (0.50.0 §3.3), so a manifest without `on:` hashes as in 0.49.
    if !snap.stamp_attrs.is_empty() {
        h.update(b"\nstampAttrs\n");
        snap.stamp_attrs.fold_into(&mut h);
    }
    // GUARDED for the same reason as `events`/`stampAttrs`/`domains` above:
    // a snapshot with no declared reward vocabulary hashes byte-identically
    // to a pre-`rewardKinds` snapshot (dsl 0.16.0 §4). Once populated it
    // folds in unconditionally, via `RewardKindDecl`'s whole `Debug` — a
    // changed vocabulary IS a changed capability surface.
    if !snap.reward_kinds.is_empty() {
        h.update(b"\nrewardKinds\n");
        for (name, k) in &snap.reward_kinds {
            h.update(name.as_bytes());
            h.update(b"=");
            h.update(format!("{k:?}").as_bytes());
            h.update(b";");
        }
    }
    // GUARDED, the `rewardKinds` precedent (dsl 0.21.0 §2): a snapshot with
    // no declared occasions keeps its pre-0.21 stamp; a populated vocabulary
    // changes what the checker accepts, so it folds in via the whole `Debug`.
    if !snap.occasions.is_empty() {
        h.update(b"\noccasions\n");
        for (name, o) in &snap.occasions {
            h.update(name.as_bytes());
            h.update(b"=");
            h.update(format!("{o:?}").as_bytes());
            h.update(b";");
        }
    }
    // GUARDED, the `occasions` precedent (dsl 0.23.0 §7): no declared cast
    // keeps the pre-0.23 stamp; a declared cast changes what the checker
    // accepts as a speaker.
    if !snap.cast.is_empty() {
        h.update(b"\ncast\n");
        for (id, c) in &snap.cast {
            h.update(id.as_bytes());
            h.update(b"=");
            h.update(format!("{c:?}").as_bytes());
            h.update(b";");
        }
    }
    // GUARDED, and over the non-core tokens only (0.50.0 §4.1): every
    // snapshot holds `lute.core`'s `userName`, so the section appears only
    // when a plugin declares a token, and a project without one keeps the
    // pre-0.50 stamp.
    let plugin_tokens: Vec<(&String, &HostTokenDecl)> = snap
        .host_tokens
        .iter()
        .filter(|(_, t)| !t.is_core())
        .collect();
    if !plugin_tokens.is_empty() {
        h.update(b"\nhostTokens\n");
        for (name, t) in plugin_tokens {
            h.update(name.as_bytes());
            h.update(b"=");
            h.update(format!("{t:?}").as_bytes());
            h.update(b";");
        }
    }
    // GUARDED for the same reason as `events` above: a vocabulary-LESS snapshot
    // (including `lute.core`, whose `enums.yaml` is empty as of dsl 0.9.0 D-A)
    // hashes byte-identically to a pre-`domains` snapshot. Once populated it
    // folds in unconditionally, and via `Domain`'s whole `Debug` — NOT just
    // `members`: dsl 0.9.0 D-D made `default:` and `exits:` drive EMITTED
    // output (the injected anchor, `sprite.exit`), so two surfaces agreeing on
    // members but differing there compile differently and must not share a
    // stamp. `members` is folded twice for a plugin/core `enums` fold (once
    // here, once under `enums`), which is harmless: the stamp only ever needs
    // to over-distinguish, never under-.
    if !snap.domains.is_empty() {
        h.update(b"\ndomains\n");
        for (name, d) in &snap.domains {
            h.update(name.as_bytes());
            h.update(b"=");
            h.update(format!("{d:?}").as_bytes());
            h.update(b";");
        }
    }
    // GUARDED: a snapshot with no screen vocabulary keeps its stamp.
    if !snap.elements.is_empty() {
        h.update(b"\nelements\n");
        for (name, d) in &snap.elements {
            h.update(name.as_bytes());
            h.update(b"=");
            h.update(format!("{d:?}").as_bytes());
            h.update(b";");
        }
    }
    if let Some(id) = &snap.catalog_id {
        h.update(b"\ncatalogId\n");
        h.update(id.as_bytes());
    }
    if !snap.functions.is_empty() {
        h.update(b"\nfunctions\n");
        for (name, f) in &snap.functions {
            h.update(name.as_bytes());
            h.update(b"=");
            h.update(format!("{f:?}").as_bytes());
            h.update(b";");
        }
    }
    // GUARDED: policy-free snapshots keep the exact pre-permissions stamp.
    // Retained layers are normalized before hashing so list order, duplicate
    // entries, wildcard-plus-redundant names, and explicit `true` do not
    // produce different stamps for equivalent permission surfaces.
    if !snap.permissions.is_unrestricted() {
        h.update(b"\npermissions\n");
        h.update(format!("{:?}", snap.permissions.normalized().layers).as_bytes());
    }
    hex_lower(&h.finalize())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::schema::{Lowering, OccasionSelect, OccasionTarget};

    #[test]
    fn version_is_deterministic_and_order_independent() {
        let a = CapabilitySnapshot::builder()
            .plugin("lute.core", "0.0.1", &[])
            .plugin("arcia.minigame", "0.1.0", &[])
            .build();
        let b = CapabilitySnapshot::builder()
            .plugin("arcia.minigame", "0.1.0", &[]) // reversed insert order
            .plugin("lute.core", "0.0.1", &[])
            .build();
        assert_eq!(a.version, b.version);
    }

    #[test]
    fn version_changes_when_plugin_version_changes() {
        let a = CapabilitySnapshot::builder()
            .plugin("lute.core", "0.0.1", &[])
            .build();
        let b = CapabilitySnapshot::builder()
            .plugin("lute.core", "0.0.2", &[])
            .build();
        assert_ne!(a.version, b.version);
    }

    #[test]
    fn version_changes_when_option_value_changes() {
        let a = CapabilitySnapshot::builder()
            .plugin("p", "1", &[("k", Literal::Str("a".into()))])
            .build();
        let b = CapabilitySnapshot::builder()
            .plugin("p", "1", &[("k", Literal::Str("b".into()))])
            .build();
        assert_ne!(a.version, b.version);
    }

    #[test]
    fn version_changes_when_a_non_plugin_field_changes() {
        // Identical plugins; differ in exactly one enum entry. Under the old
        // plugins-only hash both would collide (a §13 drift bug); the extended
        // digest must distinguish them.
        let base = CapabilitySnapshot::builder()
            .plugin("lute.core", "0.0.1", &[])
            .build();
        let mut a = base.clone();
        a.enums
            .insert("mood".into(), vec!["peaceful".into(), "tense".into()]);
        a.version = capability_version(&a);
        let mut b = base.clone();
        b.enums
            .insert("mood".into(), vec!["peaceful".into(), "upbeat".into()]);
        b.version = capability_version(&b);
        assert_eq!(a.plugins.len(), b.plugins.len());
        assert_ne!(a.version, b.version);
    }

    #[test]
    fn version_changes_when_a_directive_changes() {
        // A single differing directive must change the version (§13 drift).
        let mk = |dir_name: &str| {
            let mut snap = CapabilitySnapshot::builder()
                .plugin("lute.core", "0.0.1", &[])
                .build();
            snap.directives.insert(
                dir_name.into(),
                DirectiveDecl {
                    name: dir_name.into(),
                    layer: None,
                    attrs: vec![],
                    semantics: vec![],
                    state: None,
                    effects: None,
                    bridge: None,
                    lower: Lowering::Builtin {
                        kind: "builtin".into(),
                        name: "noop".into(),
                    },
                    description: None,
                    example: None,
                    component: None,
                },
            );
            snap.version = capability_version(&snap);
            snap
        };
        let a = mk("alpha");
        let b = mk("beta");
        assert_ne!(a.version, b.version);
    }

    #[test]
    fn directive_lookup_finds_registered() {
        let snap = CapabilitySnapshot::builder()
            .plugin("lute.core", "0.0.1", &[])
            .build();
        // (directives are wired via load in Task 1.6; here just assert empty lookup is None)
        assert!(snap.directive("nope").is_none());
    }

    #[test]
    fn state_templates_change_the_version() {
        let mut a = CapabilitySnapshot::default();
        a.version = capability_version(&a);
        let mut b = CapabilitySnapshot::default();
        b.state_templates.insert(
            "slot".into(),
            crate::schema::StateTemplate {
                name: "slot".into(),
                scope: "scene".into(),
                path: vec![],
                shape: "s".into(),
            },
        );
        b.version = capability_version(&b);
        assert_ne!(
            a.version, b.version,
            "state_templates must affect capabilitySnapshot"
        );
    }

    #[test]
    fn asset_kinds_change_the_version() {
        let mut a = CapabilitySnapshot::default();
        a.version = capability_version(&a);
        let mut b = CapabilitySnapshot::default();
        b.asset_kinds.insert(
            "CH".into(),
            crate::schema::AssetKindDecl {
                kind: "CH".into(),
                sep: ".".into(),
                resolve: crate::schema::AssetResolve::Compose,
                segments: vec![],
                provider: None,
                match_: vec![],
                aliases: std::collections::BTreeMap::new(),
                fallback: vec![],
                persistence: None,
            },
        );
        b.version = capability_version(&b);
        assert_ne!(
            a.version, b.version,
            "asset_kinds must affect capabilitySnapshot"
        );
    }

    #[test]
    fn inactive_does_not_change_the_version() {
        let mut a = CapabilitySnapshot::default();
        let va = capability_version(&a);
        a.inactive
            .insert("minigame".into(), "arcia.minigame".into());
        assert_eq!(
            va,
            capability_version(&a),
            "inactive index is metadata, not hashed"
        );
    }

    #[test]
    fn events_absent_keeps_capability_version_stable() {
        // An event-LESS snapshot must hash identically to a fresh default — the
        // guarded events section must NOT perturb existing (event-less) snapshots.
        let base = capability_version(&CapabilitySnapshot::default());
        assert_eq!(capability_version(&CapabilitySnapshot::default()), base);
    }

    #[test]
    fn declaring_an_event_changes_capability_version() {
        let a = CapabilitySnapshot::default();
        let mut b = CapabilitySnapshot::default();
        b.events.insert(
            "combatEnd".into(),
            EventDecl {
                name: "combatEnd".into(),
            },
        );
        assert_ne!(capability_version(&a), capability_version(&b));
    }

    #[test]
    fn event_accessor_finds_declared_event() {
        let mut s = CapabilitySnapshot::default();
        s.events.insert(
            "combatEnd".into(),
            EventDecl {
                name: "combatEnd".into(),
            },
        );
        assert!(s.event("combatEnd").is_some());
        assert!(s.event("nope").is_none());
    }

    /// dsl 0.9.0 D-D: `Domain::default`/`Domain::exits` DRIVE emitted output
    /// (the injected anchor, `sprite.exit`), so they are capability surface.
    fn dom(members: &[&str], default: Option<&str>, exits: &[&str]) -> Domain {
        Domain {
            members: members
                .iter()
                .map(std::string::ToString::to_string)
                .collect(),
            open: false,
            default: default.map(str::to_string),
            exits: exits.iter().map(std::string::ToString::to_string).collect(),
            stops: Vec::new(),
            labels: BTreeMap::new(),
        }
    }

    #[test]
    fn domain_default_changes_capability_version() {
        // Identical members, identical everything else: only the member the
        // compiler substitutes for an absent `anchor` differs. That substitution
        // lands in the IR, so the stamp MUST distinguish these surfaces.
        let mk = |anchor_default: &str| {
            let mut snap = CapabilitySnapshot::default();
            snap.domains.insert(
                "anchor".into(),
                dom(&["center", "left"], Some(anchor_default), &[]),
            );
            capability_version(&snap)
        };
        assert_ne!(
            mk("center"),
            mk("left"),
            "anchor.default drives the injected anchor; it must affect the stamp"
        );
    }

    #[test]
    fn domain_exits_change_capability_version() {
        // Identical members; only WHICH of them ends a character's stage
        // presence differs. That decides whether `sprite.exit` is emitted.
        let mk = |exits: &[&str]| {
            let mut snap = CapabilitySnapshot::default();
            snap.domains.insert(
                "action".into(),
                dom(&["enter", "leave", "wave"], None, exits),
            );
            capability_version(&snap)
        };
        assert_ne!(
            mk(&["leave"]),
            mk(&["wave"]),
            "action.exits drives sprite.exit; it must affect the stamp"
        );
    }
    #[test]
    fn domain_stops_change_capability_version_when_declared() {
        let mut plain = dom(&["start", "stop"], None, &[]);
        let base = capability_version(&CapabilitySnapshot {
            domains: BTreeMap::from([("musicPlayback".into(), plain.clone())]),
            ..CapabilitySnapshot::default()
        });
        plain.stops = vec!["stop".into()];
        let marked = capability_version(&CapabilitySnapshot {
            domains: BTreeMap::from([("musicPlayback".into(), plain)]),
            ..CapabilitySnapshot::default()
        });
        assert_ne!(base, marked);
    }

    #[test]
    fn domain_labels_fold_into_the_stamp_only_when_declared() {
        // A label-less, stop-less domain keeps the exact pre-existing `Debug`;
        // declared labels or stops reach emitted output and restamp.
        let d = dom(&["mon", "sun"], None, &[]);
        assert_eq!(
            format!("{d:?}"),
            "Domain { members: [\"mon\", \"sun\"], open: false, default: None, exits: [] }"
        );
        let mk = |labels: &[(&str, &str)]| {
            let mut d = dom(&["mon", "sun"], None, &[]);
            d.labels = labels
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect();
            let mut snap = CapabilitySnapshot::default();
            snap.domains.insert("weekday".into(), d);
            capability_version(&snap)
        };
        assert_ne!(mk(&[]), mk(&[("sun", "Sunday")]));
        assert_ne!(mk(&[("sun", "Sunday")]), mk(&[("sun", "Sun")]));
    }

    #[test]
    fn domain_hash_is_deterministic_and_order_independent() {
        let build = |reversed: bool| {
            let mut snap = CapabilitySnapshot::default();
            let entries: Vec<(&str, Domain)> = vec![
                ("action", dom(&["enter", "leave"], None, &["leave"])),
                ("anchor", dom(&["center", "left"], Some("center"), &[])),
            ];
            let entries: Vec<_> = if reversed {
                entries.into_iter().rev().collect()
            } else {
                entries
            };
            for (name, d) in entries {
                snap.domains.insert(name.into(), d);
            }
            capability_version(&snap)
        };
        let a = build(false);
        assert_eq!(
            a,
            build(false),
            "hashing the same snapshot twice must agree"
        );
        assert_eq!(a, build(true), "insertion order must not perturb the stamp");
    }

    #[test]
    fn domainless_snapshot_keeps_its_pre_domains_stamp() {
        // DECISION: the `domains` section is GUARDED like `events`/`stampAttrs`,
        // so a snapshot carrying NO vocabulary — including `lute.core`, whose
        // `enums.yaml` is empty as of dsl 0.9.0 D-A — hashes byte-identically to
        // the pre-0.9.0 digest. This literal pins that: it is the SHA-256 of the
        // unguarded section markers alone.
        assert_eq!(
            capability_version(&CapabilitySnapshot::default()),
            "e4d422238da1596ef546a76c06acac962e8763b0240c0ab0dd0276d25d74db76",
            "an empty `domains` map must not perturb the capability stamp"
        );
    }

    #[test]
    fn reward_kinds_absent_keeps_capability_version_stable() {
        // dsl 0.16.0 §4: a snapshot with no `rewardKinds` MUST hash to the
        // pre-`rewardKinds` stamp so merely landing the field does not
        // perturb the pinned capabilitySnapshot (Task 2 bootstrap).
        assert_eq!(
            capability_version(&CapabilitySnapshot::default()),
            "e4d422238da1596ef546a76c06acac962e8763b0240c0ab0dd0276d25d74db76",
            "an empty `reward_kinds` map must not perturb the capability stamp"
        );
    }

    #[test]
    fn declaring_a_reward_kind_changes_capability_version() {
        let a = CapabilitySnapshot::default();
        let mut b = CapabilitySnapshot::default();
        b.reward_kinds.insert(
            "SHARD".into(),
            RewardKindDecl {
                name: "SHARD".into(),
                ..Default::default()
            },
        );
        assert_ne!(capability_version(&a), capability_version(&b));
    }

    #[test]
    fn occasions_absent_keeps_capability_version_stable() {
        // dsl 0.21.0 §2: the `occasions` section is guarded — a snapshot
        // with no declared occasions hashes to the pre-0.21 stamp.
        assert_eq!(
            capability_version(&CapabilitySnapshot::default()),
            "e4d422238da1596ef546a76c06acac962e8763b0240c0ab0dd0276d25d74db76",
            "an empty `occasions` map must not perturb the capability stamp"
        );
    }

    #[test]
    fn occasion_vocabulary_changes_capability_version() {
        let decl = |target: bool| OccasionDecl {
            name: "talk".into(),
            target: target.into(),
            ..Default::default()
        };
        let mut a = CapabilitySnapshot::default();
        a.occasions.insert("talk".into(), decl(false));
        let mut b = CapabilitySnapshot::default();
        b.occasions.insert("talk".into(), decl(true));
        let empty = capability_version(&CapabilitySnapshot::default());
        assert_ne!(
            capability_version(&a),
            empty,
            "declaring an occasion restamps"
        );
        assert_ne!(
            capability_version(&a),
            capability_version(&b),
            "the occasion contract (`target`) is part of the stamp"
        );
    }

    #[test]
    fn shape_only_occasion_targets_keep_their_0_21_stamp() {
        // dsl 0.22.0 §8: `target:` became `true | { prefix, entity }`. A
        // project that only ever wrote `target: true` / `false` must keep the
        // stamp every artifact it already compiled carries (pinned from the
        // 0.21 `target: bool` field).
        let stamp = |target: OccasionTarget| {
            let mut s = CapabilitySnapshot::default();
            s.occasions.insert(
                "talk".into(),
                OccasionDecl {
                    name: "talk".into(),
                    target,
                    ..Default::default()
                },
            );
            capability_version(&s)
        };
        assert_eq!(
            stamp(true.into()),
            "635d84d2ae27a72f820f5c268618b6060aab7cf2d1c1ffe11941505586fed6fd"
        );
        assert_eq!(
            stamp(false.into()),
            "f8319417baa3545c8d48f883dbb97174ac1fd2cdb3e93073bd82117cff8b0a72"
        );
        // A domain is a different contract: it restamps.
        let domain = |entity: &str| OccasionTarget::Domain {
            prefix: "npc".into(),
            entity: entity.into(),
            members: None,
        };
        assert_ne!(stamp(domain("person")), stamp(true.into()));
        assert_ne!(stamp(domain("person")), stamp(domain("foe")));
        // A domain without a member subset keeps its 0.22 stamp (pinned from
        // the `{ prefix, entity }` shape); a subset narrows the contract and
        // restamps, per list.
        assert_eq!(
            stamp(domain("person")),
            "dbdc23d2e4e925eb7affe0c22aea62896a5ffaaf4ef7e2db820f82d846531c5a"
        );
        let subset = |members: &[&str]| OccasionTarget::Domain {
            prefix: "npc".into(),
            entity: "person".into(),
            members: Some(
                members
                    .iter()
                    .map(std::string::ToString::to_string)
                    .collect(),
            ),
        };
        assert_ne!(stamp(subset(&["maud"])), stamp(domain("person")));
        assert_ne!(stamp(subset(&["maud"])), stamp(subset(&["maud", "ivo"])));
    }

    #[test]
    fn sequence_select_restamps_and_first_all_keep_their_stamps() {
        // dsl 0.23.0 §3: `select: sequence` joins the enum. The existing
        // values keep the stamp every artifact already carries (pinned from
        // 0.22); a sequence occasion is a different contract and restamps.
        let stamp = |select: OccasionSelect| {
            let mut s = CapabilitySnapshot::default();
            s.occasions.insert(
                "talk".into(),
                OccasionDecl {
                    name: "talk".into(),
                    select,
                    ..Default::default()
                },
            );
            capability_version(&s)
        };
        assert_eq!(
            stamp(OccasionSelect::First),
            "f8319417baa3545c8d48f883dbb97174ac1fd2cdb3e93073bd82117cff8b0a72"
        );
        assert_eq!(
            stamp(OccasionSelect::All),
            "44eae9ec1c7bf2a426d3d73ffcc0dd2d1b8158eabe110d031392ff5052826d58"
        );
        assert_ne!(
            stamp(OccasionSelect::Sequence),
            stamp(OccasionSelect::First)
        );
        assert_ne!(stamp(OccasionSelect::Sequence), stamp(OccasionSelect::All));
    }

    #[test]
    fn judge_before_restamps_and_default_keeps_the_0_23_stamp() {
        // dsl 0.24.0 §2: `judge: before` joins the occasion contract. An
        // occasion that never declares it keeps the stamp every artifact
        // already carries (pinned from 0.23 above); `before` restamps.
        let stamp = |judge: crate::schema::OccasionJudge| {
            let mut s = CapabilitySnapshot::default();
            s.occasions.insert(
                "talk".into(),
                OccasionDecl {
                    name: "talk".into(),
                    judge,
                    ..Default::default()
                },
            );
            capability_version(&s)
        };
        assert_eq!(
            stamp(crate::schema::OccasionJudge::After),
            "f8319417baa3545c8d48f883dbb97174ac1fd2cdb3e93073bd82117cff8b0a72"
        );
        assert_ne!(
            stamp(crate::schema::OccasionJudge::Before),
            stamp(crate::schema::OccasionJudge::After)
        );
    }

    #[test]
    fn restrictive_permissions_change_hash_and_restrictions_conjoin() {
        let baseline = crate::core::load_core_snapshot();
        let mut snapshot = baseline.clone();
        let first = Permissions {
            layers: vec![
                yaml_serde::from_str("directives: [bg, music]\nstateWrites: [scene.*]\n").unwrap(),
            ],
        };
        snapshot.restrict_permissions(&first);
        assert_ne!(snapshot.version, baseline.version);
        assert!(snapshot.permissions.allows_directive("bg"));
        assert!(!snapshot.permissions.allows_directive("camera"));

        let after_first = snapshot.version.clone();
        let unrestricted = Permissions {
            layers: vec![yaml_serde::from_str(
                "directives: ['*']\nstateWrites: ['*']\nrewards: true\n",
            )
            .unwrap()],
        };
        snapshot.restrict_permissions(&unrestricted);
        assert_eq!(snapshot.version, after_first);
        assert!(!snapshot.permissions.allows_directive("camera"));

        let second = Permissions {
            layers: vec![yaml_serde::from_str("directives: [bg]\n").unwrap()],
        };
        snapshot.restrict_permissions(&second);
        assert!(snapshot.permissions.allows_directive("bg"));
        assert!(!snapshot.permissions.allows_directive("music"));
    }

    /// 0.50.0 §4.1: only tokens a plugin other than `lute.core` declares
    /// fold into the version — a snapshot holding only `userName` hashes as
    /// one with no token, and a plugin token (or a change of its type)
    /// changes the stamp.
    #[test]
    fn only_plugin_host_tokens_fold_into_the_version() {
        use crate::schema::{HostTokenType, CORE_PLUGIN};
        let token = |ty: HostTokenType, plugin: &str| HostTokenDecl {
            ty,
            plugin: plugin.to_string(),
        };
        let bare = CapabilitySnapshot::builder().build();
        let mut core = bare.clone();
        core.host_tokens
            .insert("userName".into(), token(HostTokenType::Str, CORE_PLUGIN));
        assert_eq!(capability_version(&core), bare.version);

        let mut plugin = core.clone();
        plugin
            .host_tokens
            .insert("rank".into(), token(HostTokenType::Int, "acme.stage"));
        let with_rank = capability_version(&plugin);
        assert_ne!(with_rank, bare.version);
        plugin
            .host_tokens
            .insert("rank".into(), token(HostTokenType::Str, "acme.stage"));
        assert_ne!(capability_version(&plugin), with_rank);
    }
}
