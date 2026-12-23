//! Lore presentations: one `entry` (dsl 0.19.0, first-read effects) or one
//! bundle `beat` (dsl 0.23.0 §4), each run as the body segment its head
//! record opens.

use std::sync::Arc;

use serde_json::{Value as Json, json};

use super::{Machine, Site, addr, required_target};
use crate::Value;
use crate::driver::{Driver, SiteKind};
use crate::eval::Read;

impl<D: Driver> Machine<D> {
    /// Present ONE lore entry (dsl 0.19.0 §6, `docs/runtime/lore-entries.md`
    /// `present()`): `firstRead = !entry.<id>.read`; run the body segment —
    /// from `body` up to the next `entry` or `beat` record (dsl 0.23.0 §4:
    /// a lore artifact interleaves both), the `<on>`-body
    /// termination rule — with `set`/`assert`/`retract` applied only on a
    /// first read; then, on a first read that ran to completion, the
    /// ENGINE's `entry.<id>.read = true` write. `when` is evaluated and
    /// recorded as `eligible` (true / false / null = unknown) on the `entry`
    /// transcript event, not enforced: `--entry` asks for the presentation.
    pub(crate) fn run_entry(&mut self) {
        let id = self.entry.clone().unwrap_or_default();
        let Some(at) = self.code.commands.iter().position(|c| {
            c.get("kind").and_then(Json::as_str) == Some("entry")
                && c.get("id").and_then(Json::as_str) == Some(id.as_str())
        }) else {
            let declared: Vec<&str> = self
                .code
                .commands
                .iter()
                .filter(|c| c.get("kind").and_then(Json::as_str) == Some("entry"))
                .filter_map(|c| c.get("id").and_then(Json::as_str))
                .collect();
            self.fatal = Some(format!(
                "`--entry {id}` names no entry in this artifact (declared: {})",
                declared.join(", ")
            ));
            return;
        };
        let code = Arc::clone(&self.code);
        let cmd = &code.commands[at];
        // dsl 0.28.0 (T1-6): a `for="kind:<kind>"` entry is read per member
        // — the member bound as `occasion.target` has its own first read.
        let member = match self
            .store
            .read(lute_manifest::semantics::beats::OCCASION_TARGET)
        {
            Read::Value(Value::Str(m)) if cmd.get("forKind").is_some() => Some(m),
            _ => None,
        };
        let any_read = format!("entry.{id}.read");
        let read_path = match &member {
            Some(m) => crate::cadence::entry_member_read_path(&id, m),
            None => any_read.clone(),
        };
        let first_read = self.store.read(&read_path) != Read::Value(Value::Bool(true));
        let eligible = match code.slot(cmd.get("when")) {
            None => Json::Bool(true),
            Some(when) => {
                let site = Site::new(SiteKind::EntryWhen, &id, addr(cmd));
                self.judge(&when, site).map_or(Json::Null, Json::Bool)
            }
        };
        if self.stopped() {
            return;
        }
        self.driver.emit(json!({
            "position": addr(cmd),
            "kind": "entry",
            "id": id,
            "firstRead": first_read,
            "eligible": eligible,
        }));
        let body = required_target(cmd, "body");
        let start = self.resolve(body);
        let stop = self.segment_stop(at);
        self.apply_effects = first_read;
        self.run_body(start, stop);
        self.apply_effects = true;
        if !self.incomplete && self.fatal.is_none() {
            // D11: the engine's post-presentation flags, for every driver —
            // `read` on a first read, `everRead` on any completed read.
            if first_read {
                self.write(&read_path, Value::Bool(true));
                if member.is_some() {
                    self.write(&any_read, Value::Bool(true));
                }
            }
            self.write(&format!("entry.{id}.everRead"), Value::Bool(true));
        }
    }

    /// Where the body segment of the lore head record at `at` ends: the next
    /// `entry` or `beat` head record, or the end of the artifact.
    fn segment_stop(&self, at: usize) -> usize {
        self.code.commands[at + 1..]
            .iter()
            .position(|c| matches!(c.get("kind").and_then(Json::as_str), Some("entry" | "beat")))
            .map_or(self.code.commands.len(), |i| at + 1 + i)
    }

    /// Present ONE bundle beat (dsl 0.23.0 §4): its body segment runs like a
    /// scene's — every effect applies (a beat is spent by presentation, not
    /// by a read flag). `when` is evaluated and recorded as `eligible` on the
    /// `beat` transcript event, not enforced, exactly as an entry's. The id
    /// matches the record's canonical `<document id>.<beat id>`, or its bare
    /// beat id.
    pub(crate) fn run_bundle_beat(&mut self) {
        let id = self.bundle_beat.clone().unwrap_or_default();
        let suffix = format!(".{id}");
        let beats: Vec<usize> = (0..self.code.commands.len())
            .filter(|&i| self.code.commands[i].get("kind").and_then(Json::as_str) == Some("beat"))
            .collect();
        let record_id = |i: usize| {
            self.code.commands[i]
                .get("id")
                .and_then(Json::as_str)
                .unwrap_or("")
        };
        let at = beats
            .iter()
            .copied()
            .find(|&i| record_id(i) == id)
            .or_else(|| {
                beats
                    .iter()
                    .copied()
                    .find(|&i| record_id(i).ends_with(&suffix))
            });
        let Some(at) = at else {
            let declared: Vec<&str> = beats.iter().map(|&i| record_id(i)).collect();
            self.fatal = Some(format!(
                "`--beat {id}` names no beat in this artifact (declared: {})",
                declared.join(", ")
            ));
            return;
        };
        let code = Arc::clone(&self.code);
        let cmd = &code.commands[at];
        let canonical = cmd
            .get("id")
            .and_then(Json::as_str)
            .unwrap_or("")
            .to_string();
        let eligible = match code.slot(cmd.get("when")) {
            None => Json::Bool(true),
            Some(when) => {
                let site = Site::new(SiteKind::BeatWhen, &canonical, addr(cmd));
                self.judge(&when, site).map_or(Json::Null, Json::Bool)
            }
        };
        if self.stopped() {
            return;
        }
        self.driver.emit(json!({
            "position": addr(cmd),
            "kind": "beat",
            "id": cmd.get("id").cloned().unwrap_or(Json::Null),
            "eligible": eligible,
        }));
        let body = required_target(cmd, "body");
        let start = self.resolve(body);
        let stop = self.segment_stop(at);
        self.run_body(start, stop);
    }
}
