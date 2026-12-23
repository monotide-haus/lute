//! `textDocument/definition` + `textDocument/references` (Task 6.3).
//!
//! Pure functions over a parsed [`Document`] + [`CapabilitySnapshot`] + the
//! resolved imports + byte offset. [`definition_at`] jumps within the
//! document:
//! - an `@ref` -> its `defs:` decl site;
//! - a state path -> its `state:` decl (a `per:` family member -> the
//!   family's key);
//! - `scene.choices.<id>` -> the declaring `<branch id=…>` node;
//! - a `::jump{to=…}` value (or a `::label{name=…}` value) -> the `name=` value
//!   of the `::label` it names (dsl 0.37.0 §3.5).
//!
//! [`imported_definition_at`] jumps into another file: a def or state path of
//! an imported schema (dsl §9.2), or the component a `component=` names. A
//! snapshot-only (plugin) def has no file to jump to.
//!
//! [`references_at`] returns every use site in the document:
//! - an `@ref` -> all `@name` uses across the document's CEL slots;
//! - a state / choice path -> every `::set` target + CEL occurrence;
//! - a component name -> every `::use{component=…}` and `<beat use=…>` of it;
//! - a label name (on a jump target or a label declaration) -> every
//!   `::jump{to=…}` value naming it.
//!
//! ## Returned spans are byte-only
//! The in-document functions return [`Span`]s whose byte offsets are
//! authoritative; `line`/`column`/`utf16_range` may be zero for spans
//! synthesized from the frontmatter YAML. The backend re-derives the `Range`
//! from the bytes through its `TextIndex`, so the reported positions match the
//! headless surface to the code unit.

use lute_check::meta::meta_key_span;
use lute_check::rel_schema::DeclOrigin;
use lute_check::state_origins::StateOrigin;
use lute_check::{ComponentSet, SchemaImports, parse_meta};
use lute_core_span::Span;
use lute_manifest::relations::{KindShape, imply_sub_kind_members};
use lute_manifest::snapshot::CapabilitySnapshot;
use lute_syntax::ast::{Document, InterpKind};

use lute_resolve::cursor::{
    Cursor, branch_span, byte_span, choice_id, def_decl_span, interp_path, interp_ref_name,
    is_state_path, path_at, path_uses, ref_at, ref_uses, resolve, span_contains, state_decl_span,
};

/// The declaration site, in this document, of the symbol at byte offset `off`.
/// `None` when the cursor is not on a navigable symbol, or the symbol is
/// declared in another file ([`imported_definition_at`]) or nowhere.
pub fn definition_at(
    doc: &Document,
    snapshot: &CapabilitySnapshot,
    imports: &SchemaImports,
    off: usize,
) -> Option<Span> {
    if let Some(name) = super::label_name_at(doc, off) {
        return label_definition(doc, name);
    }
    match symbol_at(doc, off)? {
        Symbol::Def(name) => {
            let (meta, _) = parse_meta(&doc.meta, snapshot);
            meta.defs
                .contains_key(&name)
                .then(|| def_decl_span(doc, &name))
                .flatten()
        }
        Symbol::Path(path) => path_definition(doc, snapshot, imports, &path),
    }
}

/// The declaration, in another file, of the symbol at byte offset `off`: a def
/// or state path of an imported schema (a `per:` family member at its family's
/// key), from the import information hover reads; or a component, at its
/// `component:` name. The origin's span indexes that file's text. `None` for a
/// symbol this document declares or one nothing declares.
pub fn imported_definition_at(
    doc: &Document,
    snapshot: &CapabilitySnapshot,
    imports: &SchemaImports,
    components: &ComponentSet,
    off: usize,
) -> Option<DeclOrigin> {
    if let Some(name) = component_name_at(doc, off) {
        return component_origin(components, name);
    }
    if definition_at(doc, snapshot, imports, off).is_some() {
        return None;
    }
    match symbol_at(doc, off)? {
        Symbol::Def(name) => imports.rel.origins.defs.get(&name).cloned(),
        Symbol::Path(path) => match imports.rel.origins.state.origin(&path)? {
            StateOrigin::At(at) => Some(at.clone()),
            // A family member is declared by its family's key.
            StateOrigin::Member(home) => Some(home.locate(path.rsplit_once('.')?.0)),
        },
    }
}

/// The def or state/choice path a cursor names.
enum Symbol {
    Def(String),
    Path(String),
}

fn symbol_at(doc: &Document, off: usize) -> Option<Symbol> {
    match resolve(doc, off)? {
        Cursor::SetPath { path } => Some(Symbol::Path(path.to_string())),
        Cursor::Cel { slot, .. } => match ref_at(slot, off) {
            Some(r) => (!r.is_dollar).then_some(Symbol::Def(r.name)),
            None => path_at(slot, off).map(|(path, _)| Symbol::Path(path)),
        },
        Cursor::Interp(i) => match i.kind {
            InterpKind::Path => Some(Symbol::Path(interp_path(&i.raw))),
            InterpKind::Ref => interp_ref_name(&i.raw).map(Symbol::Def),
            // A reserved token has no decl site.
            InterpKind::Reserved => None,
        },
        _ => None,
    }
}

/// A state/choice path's decl site in this document: `scene.choices.<id>` ->
/// the `<branch>` node; any other state path -> its `state:` key.
fn path_definition(
    doc: &Document,
    snapshot: &CapabilitySnapshot,
    imports: &SchemaImports,
    path: &str,
) -> Option<Span> {
    if let Some(id) = choice_id(path) {
        if let Some(sp) = branch_span(doc, id) {
            return Some(sp);
        }
    }
    if !is_state_path(path) {
        return None;
    }
    state_decl_span(doc, path).or_else(|| family_definition(doc, snapshot, imports, path))
}

/// The `state:` key of the `per:` family this document declares `path` a
/// member of.
fn family_definition(
    doc: &Document,
    snapshot: &CapabilitySnapshot,
    imports: &SchemaImports,
    path: &str,
) -> Option<Span> {
    let (family, member) = path.rsplit_once('.')?;
    let key = state_decl_span(doc, family)?;
    let (meta, _) = parse_meta(&doc.meta, snapshot);
    // A kind only an imported schema declares leaves the family pending.
    let declared = meta.state.decls.family_of(path).is_some()
        || meta
            .per_pending
            .iter()
            .any(|p| p.path == family && imported_member(imports, &p.kind, member));
    declared.then_some(key)
}

/// Whether `member` is a member of the imported entity kind `kind`, its
/// sub-kinds' members included.
fn imported_member(imports: &SchemaImports, kind: &str, member: &str) -> bool {
    let mut kinds = imports.rel.kinds.clone();
    imply_sub_kind_members(&mut kinds, &imports.rel.kind_order);
    matches!(
        kinds.get(kind).map(|k| &k.shape),
        Some(KindShape::Members(members)) if members.iter().any(|m| m == member)
    )
}

/// Every place `doc` names a component — `::use{component="…"}` and
/// `<beat use="…">` — with the value's span, in document order.
fn component_uses(doc: &Document) -> Vec<(&str, Span)> {
    let mut out: Vec<(&str, Span)> = doc
        .beats
        .iter()
        .filter_map(|b| b.template.as_ref())
        .map(|t| (t.name.as_str(), t.span))
        .collect();
    super::for_each_directive(doc, &mut |d| {
        if d.tag == "use" {
            out.extend(super::str_attr(d, "component"));
        }
    });
    out.sort_by_key(|(_, span)| span.byte_start);
    out
}

fn component_name_at(doc: &Document, off: usize) -> Option<&str> {
    component_uses(doc)
        .into_iter()
        .find(|(_, span)| span_contains(*span, off))
        .map(|(name, _)| name)
}

/// Where the imported component `name` is declared: the value of its file's
/// `component:` key.
fn component_origin(components: &ComponentSet, name: &str) -> Option<DeclOrigin> {
    let def = components.table.get(name)?;
    let key = meta_key_span(&def.body.meta, "component");
    let span = def
        .text
        .get(key.byte_end..)
        .and_then(|rest| rest.find(name))
        .map_or(key, |at| {
            byte_span(key.byte_end + at, key.byte_end + at + name.len())
        });
    Some(DeclOrigin {
        file: def.src.clone(),
        span,
    })
}

/// The first `::label{name=…}` value declaring `name` (labels share one
/// document-wide namespace; a duplicate is the checker's diagnostic).
fn label_definition(doc: &Document, name: &str) -> Option<Span> {
    super::label_decls(doc)
        .into_iter()
        .find(|(label, _)| *label == name)
        .map(|(_, span)| span)
}

/// Every use site in the document of the symbol at byte offset `off`. Empty
/// when the cursor is not on a referable symbol.
///
/// When `include_declaration` is true, the symbol's in-document declaration
/// site — the same [`Span`] [`definition_at`] returns — is unioned into the
/// result, deduped by [`Span`] equality. A declaration in another file is
/// [`imported_definition_at`]'s.
pub fn references_at(
    doc: &Document,
    snapshot: &CapabilitySnapshot,
    imports: &SchemaImports,
    off: usize,
    include_declaration: bool,
) -> Vec<Span> {
    let mut uses: Vec<Span> = if let Some(name) = super::label_name_at(doc, off) {
        super::jump_targets(doc)
            .into_iter()
            .filter(|(target, _)| *target == name)
            .map(|(_, span)| span)
            .collect()
    } else if let Some(name) = component_name_at(doc, off) {
        component_uses(doc)
            .into_iter()
            .filter(|(used, _)| *used == name)
            .map(|(_, span)| span)
            .collect()
    } else {
        match symbol_at(doc, off) {
            Some(Symbol::Def(name)) => ref_uses(doc, &name),
            Some(Symbol::Path(path)) => path_uses(doc, &path),
            None => Vec::new(),
        }
    };
    if include_declaration {
        if let Some(decl) = definition_at(doc, snapshot, imports, off) {
            if !uses.contains(&decl) {
                uses.push(decl);
            }
        }
    }
    uses
}

#[cfg(test)]
mod tests {
    use super::*;
    use lute_core_span::TextIndex;
    use lute_manifest::core::load_core_snapshot;
    use lute_syntax::parse;

    fn parsed(text: &str) -> Document {
        parse(text).0
    }

    /// 1-based source line of a byte offset (matches `Span.line`).
    fn line_of(text: &str, byte: usize) -> u32 {
        TextIndex::new(text).position(byte).line
    }

    /// A Marina-shaped fixture: a `<branch id="number">` plus a `<match subject=…>` on
    /// its folded choice path, and a `@fond` def used in one arm.
    const MARINA: &str = "---\nkind: scene\ncharacter: marina\nseason: 1\nepisode: 2\nstate:\n  scene.affect.marina: { type: number, default: 0 }\ndefs:\n  fond: { type: bool, cel: \"scene.affect.marina >= 1\" }\n---\n## Shot 1.\n<branch id=\"number\">\n  <choice id=\"blunt\" text=\"Flat\">\n    @fixer: number.\n  </choice>\n  <choice id=\"soft\" text=\"Gentle\">\n    ::set{scene.affect.marina += 1}\n  </choice>\n</branch>\n<match subject=\"scene.choices.number\">\n  <when test=\"@fond\">\n    @fixer: gently.\n  </when>\n  <otherwise>\n    @fixer: bluntly.\n  </otherwise>\n</match>\n";

    #[test]
    fn definition_on_choices_path_jumps_to_branch() {
        let doc = parsed(MARINA);
        // Cursor inside the `on="scene.choices.number"` subject path.
        let off = MARINA.find("scene.choices.number").unwrap() + 5;
        let loc =
            definition_at(&doc, &load_core_snapshot(), &SchemaImports::default(), off).unwrap();
        let branch_line = line_of(MARINA, MARINA.find("<branch id=").unwrap());
        assert_eq!(line_of(MARINA, loc.byte_start), branch_line);
    }

    #[test]
    fn definition_on_ref_jumps_to_def_decl() {
        let doc = parsed(MARINA);
        let off = MARINA.find("@fond").unwrap() + 1;
        let loc =
            definition_at(&doc, &load_core_snapshot(), &SchemaImports::default(), off).unwrap();
        let def_line = line_of(MARINA, MARINA.find("  fond:").unwrap() + 2);
        assert_eq!(line_of(MARINA, loc.byte_start), def_line);
    }

    #[test]
    fn definition_on_state_path_jumps_to_decl() {
        let doc = parsed(MARINA);
        // The `::set{scene.affect.marina += 1}` target path.
        let set_at = MARINA.find("::set{").unwrap();
        let off = MARINA[set_at..].find("scene.affect.marina").unwrap() + set_at + 2;
        let loc =
            definition_at(&doc, &load_core_snapshot(), &SchemaImports::default(), off).unwrap();
        let decl_line = line_of(MARINA, MARINA.find("  scene.affect.marina:").unwrap() + 2);
        assert_eq!(line_of(MARINA, loc.byte_start), decl_line);
    }

    #[test]
    fn references_on_ref_used_twice_returns_two() {
        let text = "---\nkind: scene\ncharacter: marina\nseason: 1\nepisode: 2\ndefs:\n  fond: { type: bool, cel: \"scene.x >= 1\" }\n---\n## Shot 1.\n<match subject=\"scene.choices.number\">\n  <when test=\"@fond\">\n    @f: a.\n  </when>\n  <when test=\"@fond && true\">\n    @f: b.\n  </when>\n  <otherwise>\n    @f: c.\n  </otherwise>\n</match>\n";
        let doc = parsed(text);
        let off = text.find("@fond").unwrap() + 1; // on the first use
        let refs = references_at(
            &doc,
            &load_core_snapshot(),
            &SchemaImports::default(),
            off,
            false,
        );
        assert_eq!(refs.len(), 2, "two @fond uses: {refs:?}");
        // Both spans land on `@fond` occurrences.
        for r in &refs {
            assert_eq!(&text[r.byte_start..r.byte_end], "@fond");
        }
    }

    #[test]
    fn references_on_state_path_counts_set_and_reads() {
        let text = "---\nkind: scene\ncharacter: marina\nseason: 1\nepisode: 2\nstate:\n  scene.affect.marina: { type: number, default: 0 }\n---\n## Shot 1.\n::set{scene.affect.marina += 1}\n<match subject=\"scene.affect.marina\">\n  <otherwise>\n    @f: x.\n  </otherwise>\n</match>\n";
        let doc = parsed(text);
        let set_at = text.find("::set{").unwrap();
        let off = text[set_at..].find("scene.affect.marina").unwrap() + set_at + 2;
        let refs = references_at(
            &doc,
            &load_core_snapshot(),
            &SchemaImports::default(),
            off,
            false,
        );
        // One `::set` target path + one `<match subject=…>` CEL occurrence.
        assert_eq!(refs.len(), 2, "set + read: {refs:?}");
    }

    #[test]
    fn references_include_declaration_unions_decl_span() {
        let text = "---\nkind: scene\ncharacter: marina\nseason: 1\nepisode: 2\nstate:\n  scene.affect.marina: { type: number, default: 0 }\n---\n## Shot 1.\n::set{scene.affect.marina += 1}\n<match subject=\"scene.affect.marina\">\n  <otherwise>\n    @f: x.\n  </otherwise>\n</match>\n";
        let doc = parsed(text);
        let set_at = text.find("::set{").unwrap();
        let off = text[set_at..].find("scene.affect.marina").unwrap() + set_at + 2;
        let snap = load_core_snapshot();
        // Baseline (=false): use-set only, declaration excluded — byte-identical to today.
        let uses = references_at(&doc, &snap, &SchemaImports::default(), off, false);
        assert_eq!(uses.len(), 2, "set + read only: {uses:?}");
        let decl = definition_at(&doc, &snap, &SchemaImports::default(), off)
            .expect("state path has a decl site");
        assert!(
            !uses.contains(&decl),
            "decl must be excluded when include_declaration=false: {uses:?}"
        );
        // =true: the decl span is unioned in (deduped) alongside the use-set.
        let with_decl = references_at(&doc, &snap, &SchemaImports::default(), off, true);
        assert_eq!(with_decl.len(), 3, "set + read + decl: {with_decl:?}");
        assert!(
            with_decl.contains(&decl),
            "decl span must be present when include_declaration=true: {with_decl:?}"
        );
    }

    #[test]
    fn definition_off_symbol_is_none() {
        let doc = parsed("## Shot 1.\n@narrator: just prose.\n");
        let off = 20; // in the prose
        assert!(
            definition_at(&doc, &load_core_snapshot(), &SchemaImports::default(), off).is_none()
        );
    }

    /// A `<hub>` whose choice body nests a `<branch id="inner">` and a
    /// `::set{scene.x = 1}`, plus an outer `::set` and a `<match subject=…>` on the
    /// hub-nested choice path — the D2 recursion fixture.
    const HUB_NEST: &str = "---\ncharacter: marina\nseason: 1\nepisode: 2\nstate:\n  scene.x: { type: number, default: 0 }\n---\n## Shot 1.\n::set{scene.x = 0}\n<hub id=\"chat\">\n<choice id=\"ask\" text=\"Ask\" once>\n<branch id=\"inner\">\n<choice id=\"a\" text=\"A\">\n::set{scene.x = 1}\n</choice>\n</branch>\n</choice>\n<choice id=\"leave\" text=\"Leave\" exit>\n@fixer: bye.\n</choice>\n</hub>\n<match subject=\"scene.choices.inner\">\n<otherwise>\n@fixer: x.\n</otherwise>\n</match>\n";

    /// D2: go-to-definition on `scene.choices.inner` must resolve to the
    /// `<branch id="inner">` span even though the branch is nested inside a
    /// `<hub>` choice body (`branch_span_nodes` must descend into hub choices).
    #[test]
    fn definition_on_hub_nested_branch_choice_jumps_to_branch() {
        let doc = parsed(HUB_NEST);
        // Cursor inside the `on="scene.choices.inner"` subject path.
        let off = HUB_NEST.find("scene.choices.inner").unwrap() + 5;
        let loc =
            definition_at(&doc, &load_core_snapshot(), &SchemaImports::default(), off).unwrap();
        let branch_line = line_of(HUB_NEST, HUB_NEST.find("<branch id=\"inner\">").unwrap());
        assert_eq!(line_of(HUB_NEST, loc.byte_start), branch_line);
    }

    /// D2: find-references on `scene.x` must count the `::set{scene.x = 1}`
    /// nested inside a `<hub>` choice body (`collect_set_paths` must descend into
    /// hub choices) alongside the outer `::set`.
    #[test]
    fn references_on_state_path_counts_hub_nested_set() {
        let doc = parsed(HUB_NEST);
        // Cursor on the OUTER `::set{scene.x = 0}` target path.
        let off = HUB_NEST.find("scene.x = 0").unwrap();
        let refs = references_at(
            &doc,
            &load_core_snapshot(),
            &SchemaImports::default(),
            off,
            false,
        );
        assert_eq!(refs.len(), 2, "outer + hub-nested ::set: {refs:?}");
        let nested = HUB_NEST.find("scene.x = 1").unwrap();
        assert!(
            refs.iter().any(|r| r.byte_start == nested),
            "hub-nested ::set span must be present: {refs:?}"
        );
    }

    /// A snapshot with a `CH` assetKind (plugin §6.9 shape) and a `::portrait`
    /// directive whose `assetId` attr is typed `assetKind("CH")`.
    fn asset_snapshot() -> CapabilitySnapshot {
        use lute_manifest::schema::{
            AssetKindDecl, AssetResolve, AssetSegment, AttrDecl, DirectiveDecl, Lowering,
        };
        use lute_manifest::types::Type;
        let ch = AssetKindDecl {
            kind: "CH".to_string(),
            sep: ".".to_string(),
            resolve: AssetResolve::Compose,
            segments: vec![
                AssetSegment {
                    name: "prefix".to_string(),
                    r#const: Some("CH".to_string()),
                    ty: None,
                },
                AssetSegment {
                    name: "characterId".to_string(),
                    r#const: None,
                    ty: Some(Type::ProviderRef("character".to_string())),
                },
                AssetSegment {
                    name: "costume".to_string(),
                    r#const: None,
                    ty: Some(Type::Str),
                },
                AssetSegment {
                    name: "emotion".to_string(),
                    r#const: None,
                    ty: Some(Type::Enum(vec![
                        "delighted".to_string(),
                        "content".to_string(),
                        "neutral".to_string(),
                    ])),
                },
                AssetSegment {
                    name: "variant".to_string(),
                    r#const: None,
                    ty: Some(Type::Int),
                },
            ],
            provider: None,
            match_: Vec::new(),
            aliases: std::collections::BTreeMap::new(),
            fallback: Vec::new(),
            persistence: None,
        };
        let portrait = DirectiveDecl {
            name: "portrait".to_string(),
            layer: None,
            attrs: vec![AttrDecl {
                name: "assetId".to_string(),
                required: true,
                ty: Type::AssetKind("CH".to_string()),
                default: None,
            }],
            semantics: Vec::new(),
            state: None,
            effects: None,
            bridge: None,
            lower: Lowering::Builtin {
                kind: "builtin".to_string(),
                name: "portrait".to_string(),
            },
        };
        let mut snap = CapabilitySnapshot::default();
        snap.asset_kinds.insert("CH".to_string(), ch);
        snap.directives.insert("portrait".to_string(), portrait);
        snap
    }

    #[test]
    fn nav_asset_segment_none() {
        // Go-to-def on a providerRef asset segment resolves to no scene text —
        // provider decls are snapshot data, not document nodes — so it is `None`.
        let text = "## Shot 1.\n::portrait{assetId=\"CH.marina.waitress.delighted.3\"}\n";
        let doc = parsed(text);
        let off = text.find("marina").unwrap() + 1;
        assert!(definition_at(&doc, &asset_snapshot(), &SchemaImports::default(), off).is_none());
    }

    /// A directly-constructed `SchemaImports` (no disk): an imported `run.gold`
    /// state path and an imported `helped` def — exactly the shape `check()` sees
    /// after resolving a scene's `uses:` schema (dsl §9.2).
    fn schema_imports() -> lute_check::SchemaImports {
        use lute_check::{Namespace, StateDecl};
        use lute_manifest::types::Type;
        let mut imports = SchemaImports::default();
        imports.state.decls.insert(
            "run.gold".to_string(),
            StateDecl {
                ty: Type::Int,
                default: None,
                namespace: Namespace::Run,
                owner: None,
            },
        );
        imports.defs.insert(
            "helped".to_string(),
            yaml_serde::from_str("{ type: bool, cel: \"true\" }").unwrap(),
        );
        imports
    }

    #[test]
    fn references_on_imported_ref_returns_uses() {
        // `@helped` is only imported via `uses:` — its in-document uses are still
        // collected (nav scans the body; the declaration lives in another file).
        let text = "---\nkind: scene\ncharacter: marina\nseason: 1\nepisode: 2\n---\n## Shot 1.\n<match subject=\"scene.choices.number\">\n  <when test=\"@helped\">\n    @f: a.\n  </when>\n  <when test=\"@helped && true\">\n    @f: b.\n  </when>\n  <otherwise>\n    @f: c.\n  </otherwise>\n</match>\n";
        let doc = parsed(text);
        let off = text.find("@helped").unwrap() + 1;
        let refs = references_at(&doc, &load_core_snapshot(), &schema_imports(), off, false);
        assert_eq!(refs.len(), 2, "two @helped uses surfaced: {refs:?}");
        for r in &refs {
            assert_eq!(&text[r.byte_start..r.byte_end], "@helped");
        }
    }

    #[test]
    fn references_on_imported_state_path_returns_uses() {
        // `run.gold` is only imported via `uses:` — its `::set` target + CEL read
        // are still collected.
        let text = "---\nkind: scene\ncharacter: marina\nseason: 1\nepisode: 2\n---\n## Shot 1.\n::set{run.gold += 1}\n<match subject=\"run.gold\">\n  <otherwise>\n    @f: x.\n  </otherwise>\n</match>\n";
        let doc = parsed(text);
        let set_at = text.find("::set{").unwrap();
        let off = text[set_at..].find("run.gold").unwrap() + set_at + 2;
        let refs = references_at(&doc, &load_core_snapshot(), &schema_imports(), off, false);
        assert_eq!(refs.len(), 2, "set + read surfaced: {refs:?}");
    }

    #[test]
    fn definition_on_imported_symbol_is_none() {
        // An imported symbol has no in-document declaration site, so the
        // in-document lookup is `None`; its file and span are
        // `imported_definition_at`'s (dsl §9.2).
        let text = "---\nkind: scene\ncharacter: marina\nseason: 1\nepisode: 2\n---\n## Shot 1.\n<match subject=\"scene.choices.number\">\n  <when test=\"@helped\">\n    @f: a.\n  </when>\n  <otherwise>\n    @f: b.\n  </otherwise>\n</match>\n";
        let doc = parsed(text);
        let off = text.find("@helped").unwrap() + 1;
        assert!(definition_at(&doc, &load_core_snapshot(), &schema_imports(), off).is_none());
    }

    /// A content line with all three interp kinds plus a `::set` on the same
    /// state path — for interp definition / references.
    const WITH_INTERPS: &str = "---\ncharacter: marina\nseason: 1\nepisode: 2\nstate:\n  run.coins: { type: number, default: 0 }\ndefs:\n  fond: { type: bool, cel: \"run.coins >= 1\" }\n---\n## Shot 1.\n@marina: Hi {{userName}}, {{run.coins}} — {{@fond}}.\n::set{run.coins += 1}\n";

    /// D1: go-to-definition inside `{{@fond}}` jumps to the `@fond` def decl.
    #[test]
    fn definition_on_interp_ref_jumps_to_def_decl() {
        let doc = parsed(WITH_INTERPS);
        let off = WITH_INTERPS.find("{{@fond}}").unwrap() + 2;
        let loc =
            definition_at(&doc, &load_core_snapshot(), &SchemaImports::default(), off).unwrap();
        let def_line = line_of(WITH_INTERPS, WITH_INTERPS.find("  fond:").unwrap() + 2);
        assert_eq!(line_of(WITH_INTERPS, loc.byte_start), def_line);
    }

    /// D1: go-to-definition inside `{{run.coins}}` jumps to the `state:` decl.
    #[test]
    fn definition_on_interp_path_jumps_to_state_decl() {
        let doc = parsed(WITH_INTERPS);
        let off = WITH_INTERPS.find("{{run.coins}}").unwrap() + 2;
        let loc =
            definition_at(&doc, &load_core_snapshot(), &SchemaImports::default(), off).unwrap();
        let decl_line = line_of(WITH_INTERPS, WITH_INTERPS.find("  run.coins:").unwrap() + 2);
        assert_eq!(line_of(WITH_INTERPS, loc.byte_start), decl_line);
    }

    /// D1: find-references on a state path counts the `{{run.coins}}` interp
    /// occurrence alongside the `::set` target use.
    #[test]
    fn references_on_state_path_include_interp() {
        let doc = parsed(WITH_INTERPS);
        let set_at = WITH_INTERPS.find("::set{").unwrap();
        let off = WITH_INTERPS[set_at..].find("run.coins").unwrap() + set_at + 2;
        let refs = references_at(
            &doc,
            &load_core_snapshot(),
            &SchemaImports::default(),
            off,
            false,
        );
        assert!(
            refs.iter()
                .any(|r| &WITH_INTERPS[r.byte_start..r.byte_end] == "{{run.coins}}"),
            "the interp occurrence is among references: {refs:?}"
        );
        assert!(
            refs.iter()
                .any(|r| &WITH_INTERPS[r.byte_start..r.byte_end] == "run.coins"),
            "the ::set target use is still counted: {refs:?}"
        );
    }

    /// D1: find-references from inside `{{@fond}}` counts the interp among the
    /// `@fond` ref uses.
    #[test]
    fn references_on_interp_ref_include_interp() {
        let doc = parsed(WITH_INTERPS);
        let off = WITH_INTERPS.find("{{@fond}}").unwrap() + 2;
        let refs = references_at(
            &doc,
            &load_core_snapshot(),
            &SchemaImports::default(),
            off,
            false,
        );
        assert!(
            refs.iter()
                .any(|r| &WITH_INTERPS[r.byte_start..r.byte_end] == "{{@fond}}"),
            "the @fond interp is among its own references: {refs:?}"
        );
    }

    /// Two jumps to `detail`, one to `other`, and the `::label` declarations
    /// they target — one nested in a branch choice body.
    const LABELS: &str = "## Shot 1.\n::jump{to=\"detail\"}\n<branch id=\"pick\">\n<choice id=\"a\" text=\"A\">\n::jump{to=\"detail\"}\n</choice>\n<choice id=\"b\" text=\"B\">\n::jump{to=\"other\"}\n</choice>\n</branch>\n## Detail {#detail}\n::label{name=\"detail\"}\n@fixer: here.\n::label{name=\"other\"}\n@fixer: there.\n";

    fn unquoted(text: &str, span: Span) -> &str {
        text[span.byte_start..span.byte_end].trim_matches('"')
    }

    #[test]
    fn definition_on_jump_target_jumps_to_label() {
        let doc = parsed(LABELS);
        let off = LABELS.find("to=\"detail\"").unwrap() + "to=\"".len() + 2;
        let loc =
            definition_at(&doc, &load_core_snapshot(), &SchemaImports::default(), off).unwrap();
        let label_line = line_of(LABELS, LABELS.find("::label{name=\"detail\"}").unwrap());
        assert_eq!(line_of(LABELS, loc.byte_start), label_line);
        assert_eq!(unquoted(LABELS, loc), "detail");
    }

    #[test]
    fn definition_on_unknown_jump_target_is_none() {
        let text = "## Shot 1.\n::jump{to=\"nowhere\"}\n@fixer: x.\n";
        let doc = parsed(text);
        let off = text.find("nowhere").unwrap() + 1;
        assert!(
            definition_at(&doc, &load_core_snapshot(), &SchemaImports::default(), off).is_none()
        );
    }

    #[test]
    fn references_on_label_name_return_every_jump() {
        let doc = parsed(LABELS);
        let snap = load_core_snapshot();
        let off = LABELS.find("name=\"detail\"").unwrap() + "name=\"".len() + 1;
        let refs = references_at(&doc, &snap, &SchemaImports::default(), off, false);
        assert_eq!(
            refs.len(),
            2,
            "both jumps to `detail`, nested one included: {refs:?}"
        );
        for r in &refs {
            assert_eq!(unquoted(LABELS, *r), "detail");
            assert!(
                LABELS[..r.byte_start].ends_with("to=")
                    || LABELS[..r.byte_start].ends_with("to=\"")
            );
        }
        let with_decl = references_at(&doc, &snap, &SchemaImports::default(), off, true);
        assert_eq!(
            with_decl.len(),
            3,
            "jumps + the label declaration: {with_decl:?}"
        );
    }

    #[test]
    fn references_on_jump_target_match_label_references() {
        let doc = parsed(LABELS);
        let snap = load_core_snapshot();
        let off = LABELS.find("to=\"other\"").unwrap() + "to=\"".len() + 1;
        let refs = references_at(&doc, &snap, &SchemaImports::default(), off, true);
        let names: Vec<&str> = refs.iter().map(|r| unquoted(LABELS, *r)).collect();
        assert_eq!(
            names,
            ["other", "other"],
            "one jump + the declaration: {refs:?}"
        );
    }
}
