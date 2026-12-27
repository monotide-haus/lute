//! Read-only questions about a state.

use std::collections::BTreeMap;
use std::sync::Arc;

use serde_json::Value as Json;

use crate::session::{ExecProject, Session, clock_at};

use super::replay::ReplayFactory;
use super::{Evaluation, Gate, Rejected, Runtime, State, reject};

impl Runtime {
    pub fn candidates(
        &self,
        state: &State,
        occasion: &str,
        target: Option<&str>,
    ) -> Vec<crate::session::Candidate> {
        let mut f = ReplayFactory::new(Arc::clone(&self.project), Vec::new());
        let s = Session::resume(&self.project, (*state.world).clone(), &mut f);
        s.candidates(occasion, target)
    }
    pub fn eligibility(
        &self,
        state: &State,
        beat: &str,
        member: Option<&str>,
    ) -> Option<crate::session::Candidate> {
        let mut f = ReplayFactory::new(Arc::clone(&self.project), Vec::new());
        let s = Session::resume(&self.project, (*state.world).clone(), &mut f);
        s.eligibility(beat, member)
    }
    pub fn clock(&self, state: &State) -> Option<lute_manifest::clock::ClockAt> {
        clock_at(&self.project, &state.world)
    }
    /// The persistent presentation stage of a state: at a pending await,
    /// the stage at that await; otherwise the world's.
    pub fn stage(&self, state: &State) -> crate::Stage {
        match &state.continuation {
            Some(continuation) => continuation.stage.clone(),
            None => state.world.stage.clone(),
        }
    }
    pub fn terminal(&self, state: &State) -> bool {
        let mut f = ReplayFactory::new(Arc::clone(&self.project), Vec::new());
        Session::resume(&self.project, (*state.world).clone(), &mut f).terminal()
    }
    pub fn view(&self, state: &State, with_facts: bool) -> crate::session::WorldView {
        let mut f = ReplayFactory::new(Arc::clone(&self.project), Vec::new());
        Session::resume(&self.project, (*state.world).clone(), &mut f).view(with_facts)
    }

    /// dsl 0.41.0 §5.1: evaluate an IR `exprNode` over `state`'s world as a
    /// walk's guard is. `E-RUNTIME-INPUT` when `expr` is not an `exprNode`;
    /// `E-RUNTIME-EVAL` when it evaluates to an error.
    pub fn evaluate(&self, state: &State, expr: &Json) -> Result<Evaluation, Rejected> {
        let slot = crate::Slot::of_expr(expr)
            .ok_or_else(|| reject("E-RUNTIME-INPUT", "`expr` is not an IR exprNode"))?;
        self.evaluated(state, &slot)
    }

    /// dsl 0.41.0 §5.1: evaluate the index def `name` over `state`'s world,
    /// each `param` node bound to the positional argument of the same index
    /// in `args` (one JSON scalar per declared parameter). `E-RUNTIME-INPUT`
    /// when the bundle carries no such def, on an arity mismatch or an
    /// argument that does not fit its parameter type; `E-RUNTIME-EVAL` when
    /// it evaluates to an error.
    pub fn def(&self, state: &State, name: &str, args: &[Json]) -> Result<Evaluation, Rejected> {
        let def = self.project.index.defs.get(name).ok_or_else(|| {
            reject(
                "E-RUNTIME-INPUT",
                format!("the bundle carries no def `{name}`"),
            )
        })?;
        let bound = def_args(&self.project, name, &def.params, args)
            .map_err(|m| reject("E-RUNTIME-INPUT", m))?;
        let expr = serde_json::to_value(&def.expr).map_err(|e| {
            reject(
                "E-RUNTIME-INPUT",
                format!("def `{name}` does not encode: {e}"),
            )
        })?;
        let expr = crate::expr::bind_params(&expr, &bound);
        let slot = crate::Slot::of(&serde_json::json!({ "cel": def.cel, "expr": expr }))
            .ok_or_else(|| reject("E-RUNTIME-INPUT", format!("def `{name}` does not decode")))?;
        self.evaluated(state, &slot)
    }

    /// dsl 0.41.0 §5.2: whether a `raiseOccasion` of `occasion` (for
    /// `target`) with no writes would pass the seam now — the raise rule of
    /// `step` exactly. `E-RUNTIME-INPUT` when the bundle declares no such
    /// occasion. The state is read as `view` reads it and not changed.
    pub fn gate(
        &self,
        state: &State,
        occasion: &str,
        target: Option<&str>,
    ) -> Result<Gate, Rejected> {
        if !self.project.occasions.contains_key(occasion) {
            return Err(reject(
                "E-RUNTIME-INPUT",
                format!("the bundle declares no occasion `{occasion}`"),
            ));
        }
        Ok(
            match crate::seam::gate(&self.project, &state.world, occasion, target) {
                Ok(open) => Gate {
                    open,
                    unresolved: Vec::new(),
                },
                Err(unresolved) => Gate {
                    open: false,
                    unresolved,
                },
            },
        )
    }

    fn evaluated(&self, state: &State, slot: &crate::Slot) -> Result<Evaluation, Rejected> {
        match crate::session::evaluate(&self.project, &state.world, slot, None) {
            (crate::Value::Error(error), _) => Err(reject(
                "E-RUNTIME-EVAL",
                format!("`{}` evaluates to an error: {error}", slot.raw()),
            )),
            (value, atoms) => {
                let mut unresolved = Vec::new();
                if value == crate::Value::Unknown {
                    for atom in &atoms {
                        let reason = crate::session::describe_atom(atom);
                        if !unresolved.contains(&reason) {
                            unresolved.push(reason);
                        }
                    }
                }
                Ok(Evaluation { value, unresolved })
            }
        }
    }
}

/// dsl 0.41.0 §5.1 rule 8: `args` against def `name`'s declared `params`,
/// keyed by parameter name — one JSON scalar per parameter, each fitting
/// its type (`int` a JSON integer within `±2^53`, `double` a number, `bool`
/// a boolean, `string` a string, `enum` a member string, `domain` /
/// `entity` a string, a member when the kind is closed).
fn def_args<'d>(
    p: &ExecProject,
    name: &str,
    params: &'d [lute_manifest::schema::DefParam],
    args: &[Json],
) -> Result<BTreeMap<&'d str, crate::Value>, String> {
    use crate::Value;
    use lute_manifest::types::Type;
    if args.len() != params.len() {
        let declared: Vec<&str> = params.iter().map(|d| d.name.as_str()).collect();
        return Err(format!(
            "def `{name}` takes {} argument(s) ({}), not {}",
            params.len(),
            declared.join(", "),
            args.len()
        ));
    }
    let mut bound = BTreeMap::new();
    for (param, arg) in params.iter().zip(args) {
        let misfit = |what: &str| {
            format!(
                "argument `{}` of def `{name}` must be {what}, not `{arg}`",
                param.name
            )
        };
        let member = |kind: &str, members: Option<&[String]>| -> Result<Value, String> {
            let s = arg
                .as_str()
                .ok_or_else(|| misfit(&format!("a `{kind}` member string")))?;
            if let Some(members) = members {
                crate::session::member_of(kind, members, s)
                    .map_err(|m| format!("argument `{}` of def `{name}`: {m}", param.name))?;
            }
            Ok(Value::Str(s.to_string()))
        };
        let value = match &param.ty {
            Type::Int => crate::expr::host_int(arg)
                .map(Value::Int)
                .ok_or_else(|| misfit("a JSON integer within ±2^53"))?,
            Type::Double => arg
                .as_f64()
                .map(Value::Double)
                .ok_or_else(|| misfit("a number"))?,
            Type::Bool => arg
                .as_bool()
                .map(Value::Bool)
                .ok_or_else(|| misfit("a boolean"))?,
            Type::Str => arg
                .as_str()
                .map(|s| Value::Str(s.to_string()))
                .ok_or_else(|| misfit("a string"))?,
            Type::Enum(members) => member("enum", Some(members))?,
            Type::Domain(kind) | Type::Entity(kind) => {
                member(kind, crate::session::domain_members(p, kind))?
            }
            other => {
                return Err(format!(
                    "parameter `{}` of def `{name}` has type `{}`, which a host cannot pass",
                    param.name,
                    serde_json::to_string(other).unwrap_or_default()
                ));
            }
        };
        bound.insert(param.name.as_str(), value);
    }
    Ok(bound)
}
