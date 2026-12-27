//! The state slots plugin templates and directive results open.

use crate::check::{
    Arm, AttrValue, CapabilitySnapshot, ClipNode, ComponentSet, Directive, Document, Node,
    SlotDecl, StateShape, Type, use_target,
};

/// Pre-pass: expand every active directive's `state.declares[]` into concrete
/// state slots at each use site (plugin §8/§9). A `::minigame{resultKey="k"}`
/// whose declaration declares `scene.minigame.<resultKey>` with shape
/// `minigameResult` opens `scene.minigame.k.<field>` for each field of that
/// shape, feeding the SAME `schema` the walk + defassign consume. Walks every
/// directive location (top-level, branch choices, match arms, timeline clips),
/// mirroring the CEL/inject walkers' recursion.
///
/// dsl 0.26.0 §3.1: a `::use` declares, in its host, the slots of every
/// plugin directive its component's body holds (nested `::use`s included),
/// bound to this use's arguments — exactly the slots the expanded body would
/// declare written here. Every consumer of the folded schema (the checker,
/// the compiled `state` table, trace's mocks, `lute play`) sees them.
pub(crate) fn fold_directive_slots(
    doc: &Document,
    snapshot: &CapabilitySnapshot,
    components: &ComponentSet,
    schema: &mut crate::meta::StateSchema,
) {
    let mut cx = SlotFold {
        snapshot,
        components,
        schema,
        stack: Vec::new(),
    };
    let bodies = doc
        .sections
        .iter()
        .map(|s| &s.body)
        .chain(doc.quests.iter().map(|q| &q.body))
        // dsl 0.19.0 §4: a directive in an entry body is an admission error;
        // folding its declared slots keeps that the only report.
        .chain(doc.entries.iter().map(|e| &e.body))
        .chain(doc.beats.iter().map(|b| &b.body));
    for body in bodies {
        cx.nodes(body, None);
    }
}

/// The walk [`fold_directive_slots`] makes. `bind` is `Some` inside a
/// component body: each directive there is bound to the enclosing `::use`'s
/// arguments before its slots resolve. `stack` guards a `::use` cycle
/// (reported elsewhere as `E-COMPONENT-CYCLE`).
struct SlotFold<'a> {
    snapshot: &'a CapabilitySnapshot,
    components: &'a ComponentSet,
    schema: &'a mut crate::meta::StateSchema,
    stack: Vec<String>,
}

type SlotBinding<'b> = (
    &'b std::collections::BTreeMap<String, AttrValue>,
    &'b [(String, Type)],
);

impl SlotFold<'_> {
    fn nodes(&mut self, nodes: &[Node], bind: Option<SlotBinding<'_>>) {
        for node in nodes {
            match node {
                Node::Directive(d) => self.directive(d, bind),
                Node::Branch(b) => {
                    for c in &b.choices {
                        self.nodes(&c.body, bind);
                    }
                }
                Node::Match(m) => {
                    for arm in &m.arms {
                        match arm {
                            Arm::When { body, .. } | Arm::Otherwise { body, .. } => {
                                self.nodes(body, bind);
                            }
                        }
                    }
                }
                Node::Timeline(tl) => {
                    for track in &tl.tracks {
                        for clip in &track.clips {
                            if let ClipNode::Directive(d) = &clip.node {
                                self.directive(d, bind);
                            }
                        }
                    }
                }
                Node::Hub(h) => {
                    for b in h.bodies() {
                        self.nodes(b, bind);
                    }
                }
                // Quest-only arms (dsl 0.2.0 §4, §6.4): a directive-opening slot
                // (e.g. `::minigame{resultKey="k"}`) may be used directly inside
                // an `<on>` event arm or an `<objective>` body — recurse so its
                // declared state slots open for the quest walk + defassign, same
                // as a scene shot's directives do.
                Node::On(o) => self.nodes(&o.body, bind),
                Node::Objective(o) => self.nodes(&o.body, bind),
                Node::Line(_) | Node::Set(_) => {}
                Node::Assert(_) | Node::Retract(_) => {}
            }
        }
    }

    fn directive(&mut self, d: &Directive, bind: Option<SlotBinding<'_>>) {
        let bound;
        let d = match bind {
            Some((args, params)) => {
                let mut b = d.clone();
                crate::component_effects::bind_attrs(&mut b.attrs, args, params);
                bound = b;
                &bound
            }
            None => d,
        };
        if d.tag != "use" {
            expand_directive_slots(d, self.snapshot, self.schema);
            return;
        }
        let components = self.components;
        let Some((name, def)) = use_target(d).and_then(|n| components.table.get_key_value(n))
        else {
            return;
        };
        if self.stack.contains(name) {
            return;
        }
        let args = crate::component_effects::use_args_for(d, def);
        self.stack.push(name.clone());
        for shot in &def.body.sections {
            self.nodes(&shot.body, Some((&args, &def.params)));
        }
        self.stack.pop();
    }
}

/// Expand one directive USE: look up its declaration, and for each declared slot
/// resolve the concrete path and [`open_slot`] it. A directive with no
/// declaration / no `state` / an unresolvable path is skipped.
fn expand_directive_slots(
    dir: &Directive,
    snapshot: &CapabilitySnapshot,
    schema: &mut crate::meta::StateSchema,
) {
    let Some(decl) = snapshot.directive(&dir.tag) else {
        return;
    };
    let Some(state) = &decl.state else {
        return;
    };
    for slot in &state.declares {
        if let Some(base) = resolve_slot_path(slot, dir) {
            open_slot(schema, &base, &slot.shape, snapshot);
        }
    }
}

/// plugin §6.3: each active state template opens its slot in every document of
/// a profile that activates it, as a `state:` row does. A path the project
/// declares itself keeps that row. A template with a `fromAttr` segment has no
/// call to read the attribute from.
pub(crate) fn fold_template_slots(snapshot: &CapabilitySnapshot, schema: &mut crate::StateView) {
    let mut slots = crate::meta::StateSchema::default();
    for template in snapshot.state_templates.values() {
        if let Some(base) = crate::permissions::resolve_path(&template.scope, &template.path, &[]) {
            open_slot(&mut slots, &base, &template.shape, snapshot);
        }
    }
    for (path, decl) in slots.decls.explicit() {
        if !schema.contains(path) && !schema.is_faulty(path) {
            schema.insert(path.clone(), decl.clone());
        }
    }
}

/// Insert one `StateDecl` per field of the shape `shape` under `base`. A
/// missing shape / an untierable base is skipped.
fn open_slot(
    schema: &mut crate::meta::StateSchema,
    base: &str,
    shape: &str,
    snapshot: &CapabilitySnapshot,
) {
    let Some(shape) = snapshot.state_shapes.get(shape) else {
        return;
    };
    let Some(ns) = crate::meta::namespace_of(base) else {
        return;
    };
    insert_shape_fields(
        schema,
        base,
        ns,
        shape,
        snapshot,
        &mut std::collections::BTreeSet::new(),
    );
}

/// Resolve a `SlotDecl`'s path (scope + segments) into a concrete dotted path at
/// a use site: literal segments verbatim; `fromAttr` segments -> that attr's
/// value. Returns `None` if any `fromAttr` attr is absent or not a plain string.
fn resolve_slot_path(slot: &SlotDecl, dir: &Directive) -> Option<String> {
    crate::permissions::resolve_path(&slot.scope, &slot.path, &dir.attrs)
}

/// The string value of a directive attribute — a plain string literal only; a
/// Ref/CEL-valued key cannot seed a static path, so it yields `None`.
pub(crate) fn attr_str(dir: &Directive, key: &str) -> Option<String> {
    dir.attrs
        .iter()
        .find(|a| a.key == key)
        .and_then(|a| match &a.value {
            AttrValue::Str(s) => Some(s.clone()),
            _ => None,
        })
}

/// Insert one `StateDecl` per shape field at `<base>.<field>`; a field that
/// itself references a nested shape recurses into that shape. `visiting` tracks
/// the shapes on the current expansion path (by name) with stack semantics: a
/// shape already on the path is a cycle and is skipped, guaranteeing
/// termination on self- or mutually-referential shapes. Removing the name after
/// the field loop keeps legitimate diamonds (a shape reached via two disjoint
/// paths) from being flagged as false cycles.
fn insert_shape_fields(
    schema: &mut crate::meta::StateSchema,
    base: &str,
    ns: crate::meta::Namespace,
    shape: &StateShape,
    snapshot: &CapabilitySnapshot,
    visiting: &mut std::collections::BTreeSet<String>,
) {
    if !visiting.insert(shape.name.clone()) {
        return;
    }
    for f in &shape.fields {
        let path = format!("{base}.{}", f.name);
        if let Some(nested_name) = &f.shape
            && let Some(nested) = snapshot.state_shapes.get(nested_name)
        {
            insert_shape_fields(schema, &path, ns, nested, snapshot, visiting);
            continue;
        }
        schema.decls.insert(
            path,
            crate::meta::StateDecl {
                ty: f.ty.clone(),
                default: f.default.clone(),
                namespace: ns,
                owner: None,
            },
        );
    }
    visiting.remove(&shape.name);
}
