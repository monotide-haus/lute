//! A directive's bridge binding against the capability it names (plugin §8):
//! the operation is declared, every `fromBridgeResult` field is one of its
//! `result:` fields, and that field's type fits the slot it is written to.
//! Judged at assembly, where every active plugin's capabilities, shapes and
//! state templates are known. A path only a project schema declares is not
//! visible here.

use std::collections::BTreeMap;

use crate::schema::{DirectiveDecl, WriteDecl, WriteValue};
use crate::snapshot::{CapabilitySnapshot, Domain};
use crate::types::{PathSegment, Type, type_str};

/// Why `d`'s bridge binding does not hold against `snap`: one clause per
/// fault, read after the directive's name.
pub(crate) fn binding_faults(d: &DirectiveDecl, snap: &CapabilitySnapshot) -> Vec<String> {
    let Some(bridge) = &d.bridge else {
        return Vec::new();
    };
    let id = format!("{}.{}", bridge.service, bridge.operation);
    let Some(capability) = snap
        .bridge_capabilities
        .get(&(bridge.service.clone(), bridge.operation.clone()))
    else {
        // A capability dropped as invalid has its own report.
        if snap
            .invalid
            .contains_key(&("bridge".to_string(), id.clone()))
        {
            return Vec::new();
        }
        let declared: Vec<String> = snap
            .bridge_capabilities
            .keys()
            .map(|(service, operation)| format!("{service}.{operation}"))
            .collect();
        return vec![format!(
            "binds bridge operation `{id}`, which no active plugin declares{}",
            crate::suggest::did_you_mean(&id, declared.iter().map(String::as_str))
        )];
    };
    d.effects
        .iter()
        .flat_map(|e| &e.writes)
        .filter_map(|w| {
            let WriteValue::FromBridgeResult { from_bridge_result } = &w.value else {
                return None;
            };
            let fields = || capability.result.iter().map(|f| f.name.as_str());
            let Some(result) = capability
                .result
                .iter()
                .find(|f| &f.name == from_bridge_result)
            else {
                let listed: Vec<&str> = fields().collect();
                return Some(format!(
                    "reads `fromBridgeResult: {from_bridge_result}`, which `{id}` does not list \
                     in `result:` ({}){}",
                    if listed.is_empty() {
                        "it lists no field".to_string()
                    } else {
                        format!("fields: {}", listed.join(", "))
                    },
                    crate::suggest::did_you_mean(from_bridge_result, fields())
                ));
            };
            let slot = written_type(d, w, snap)?;
            (!fits(&result.ty, slot, &snap.domains)).then(|| {
                format!(
                    "writes `fromBridgeResult: {from_bridge_result}` of `{id}`, of type {}, to a \
                     slot of type {} (`{}`)",
                    type_str(&result.ty),
                    type_str(slot),
                    shown_path(w)
                )
            })
        })
        .collect()
}

/// The type of the shape field `w` writes, under the longest slot prefix that
/// `d` declares or a state template opens; `None` when no such slot holds it.
fn written_type<'a>(
    d: &DirectiveDecl,
    w: &WriteDecl,
    snap: &'a CapabilitySnapshot,
) -> Option<&'a Type> {
    let declared = d
        .state
        .iter()
        .flat_map(|s| &s.declares)
        .map(|s| (s.scope.as_str(), s.path.as_slice(), s.shape.as_str()));
    let templates = snap
        .state_templates
        .values()
        .map(|t| (t.scope.as_str(), t.path.as_slice(), t.shape.as_str()));
    let (depth, shape) = declared
        .chain(templates)
        .filter(|(scope, path, _)| {
            *scope == w.scope
                && path.len() < w.path.len()
                && path.iter().zip(&w.path).all(|(a, b)| same_segment(a, b))
        })
        .map(|(_, path, shape)| (path.len(), shape))
        .max_by_key(|(depth, _)| *depth)?;
    let mut shape = snap.state_shapes.get(shape)?;
    let mut rest = w.path[depth..].iter();
    loop {
        let PathSegment::Literal(name) = rest.next()? else {
            return None;
        };
        let field = shape.fields.iter().find(|f| &f.name == name)?;
        match &field.shape {
            Some(nested) => shape = snap.state_shapes.get(nested)?,
            None => return rest.next().is_none().then_some(&field.ty),
        }
    }
}

/// Two segments naming the same key: a slot's `slotType` is not part of it.
fn same_segment(a: &PathSegment, b: &PathSegment) -> bool {
    match (a, b) {
        (PathSegment::Literal(a), PathSegment::Literal(b)) => a == b,
        (PathSegment::FromAttr { from_attr: a }, PathSegment::FromAttr { from_attr: b }) => {
            a.name == b.name
        }
        _ => false,
    }
}

/// `scope.a.<attr>.field`, as a manifest writes the path.
fn shown_path(w: &WriteDecl) -> String {
    let mut out = w.scope.clone();
    for segment in &w.path {
        out.push('.');
        match segment {
            PathSegment::Literal(s) => out.push_str(s),
            PathSegment::FromAttr { from_attr } => {
                out.push('<');
                out.push_str(&from_attr.name);
                out.push('>');
            }
        }
    }
    out
}

/// Whether every value of `from` is a value of `to`. A domain only the
/// project declares is unknown here and admitted.
fn fits(from: &Type, to: &Type, domains: &BTreeMap<String, Domain>) -> bool {
    if from == to {
        return true;
    }
    match (from, to) {
        (Type::Int, Type::Double) => true,
        (Type::Enum(_) | Type::Domain(_) | Type::ProviderRef(_) | Type::Entity(_), Type::Str) => {
            true
        }
        (Type::Enum(members), Type::Enum(allowed)) => members.iter().all(|m| allowed.contains(m)),
        (Type::Enum(members), Type::Domain(name)) => domains
            .get(name)
            .is_none_or(|d| d.open || members.iter().all(|m| d.members.contains(m))),
        (Type::Domain(name), Type::Enum(allowed)) => domains
            .get(name)
            .is_none_or(|d| !d.open && d.members.iter().all(|m| allowed.contains(m))),
        (Type::Str, Type::Domain(name)) => domains.get(name).is_none_or(|d| d.open),
        (Type::List(from), Type::List(to)) => fits(from, to, domains),
        (
            Type::Map { key, value },
            Type::Map {
                key: to_key,
                value: to_value,
            },
        ) => fits(key, to_key, domains) && fits(value, to_value, domains),
        _ => false,
    }
}
