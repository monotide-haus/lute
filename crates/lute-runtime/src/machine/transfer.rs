//! The control transfers of a compiled record: which fields move control, and
//! where they are read.

use serde_json::Value as Json;

/// One control transfer field of a record ([`transfers`]).
pub(crate) struct Transfer<'a> {
    pub(crate) field: &'static str,
    /// The field's value, when present.
    pub(crate) value: Option<&'a Json>,
    /// The executor reads it unconditionally ([`required_target`]): absent
    /// or not a position string, the record is malformed.
    pub(crate) required: bool,
    pub(crate) role: TransferRole,
}

/// What a [`Transfer`] starts.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum TransferRole {
    /// Control moves within the running range: a jump, a menu's option,
    /// `return` or `converge`, a match arm. Reaching the end of a range
    /// around it ends that range.
    InRange,
    /// A declaration's body: a quest objective, handler, entry or beat runs
    /// it as its own range, never as the end of the range around the
    /// declaration (S4 review P2).
    BodyStart,
}

/// Every control transfer `cmd` makes — the one list the load check walks
/// (`Code::loop_table`). `None` for a kind the runtime does not execute;
/// every kind of `COMMAND_KINDS` is named here, so a new kind has to be
/// classified. The only structural back-transfer the compiler emits by
/// design has no target field: a `<hub>` presents itself again inside
/// `Machine::do_hub`'s loop (its options, `return` and `converge` all point
/// forward).
pub(crate) fn transfers(cmd: &Json) -> Option<Vec<Transfer<'_>>> {
    fn field<'a>(
        field: &'static str,
        of: &'a Json,
        required: bool,
        role: TransferRole,
    ) -> Transfer<'a> {
        // `options[].target` names the `target` key of each option.
        let key = field.rsplit('.').next().unwrap_or(field);
        Transfer {
            field,
            value: of.get(key),
            required,
            role,
        }
    }
    use TransferRole::{BodyStart, InRange};
    let each = |key: &str| {
        cmd.get(key)
            .and_then(Json::as_array)
            .map_or_default(Vec::as_slice)
    };
    let mut out = Vec::new();
    match cmd.get("kind").and_then(Json::as_str).unwrap_or("") {
        "jump" => out.push(field("target", cmd, true, InRange)),
        "choice" | "hub" => {
            for option in each("options") {
                out.push(field("options[].target", option, true, InRange));
            }
            out.push(field("return", cmd, false, InRange));
            out.push(field("converge", cmd, true, InRange));
        }
        "match" => {
            for arm in each("arms") {
                out.push(field("arms[].target", arm, true, InRange));
            }
            out.push(field("otherwise", cmd, false, InRange));
            out.push(field("converge", cmd, true, InRange));
        }
        // Segment starts: the body a quest objective, handler, entry or
        // beat runs, after its declaration.
        "quest" => {
            for objective in each("objectives") {
                out.push(field("objectives[].body", objective, false, BodyStart));
            }
        }
        "on" | "entry" | "beat" => out.push(field("body", cmd, true, BodyStart)),
        "accept" | "actor" | "assert" | "barrier" | "bg" | "camera" | "cg" | "end" | "line"
        | "music" | "plugin" | "retract" | "sequence" | "set" | "sfx" | "vfx" | "video" => {}
        _ => return None,
    }
    Some(out)
}

/// The required target `key` of `cmd` (a [`Transfer`] with `required`).
/// Every executed Code passed the load check (`Code::loop_table`; a
/// refused Code runs nothing), so the field is a position string here.
pub(crate) fn required_target<'a>(cmd: &'a Json, key: &str) -> &'a str {
    cmd.get(key).and_then(Json::as_str).expect(
        "a required target is a position string: checked at load (Code::loop_table), and a \
         refused Code runs nothing",
    )
}
