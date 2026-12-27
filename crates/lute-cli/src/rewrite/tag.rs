//! `lute tag`: back-fill or renumber the stable codes of each file.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use lute_check::LineRenumber;
use serde_json::{Value, json};

use super::tag_sources::TextTagSources;
use super::{Outcome, Scope, out, read, require_readable, selected, write};
use crate::envelope::{self, CliError, outputs};

/// What `lute tag` was asked for.
pub struct TagOptions<'a> {
    pub paths: &'a [PathBuf],
    /// The dangerous mode: renumber every line `code`.
    pub renumber: bool,
    /// With `renumber`: write (0.47.2's `--force`); else preview.
    pub commit: bool,
    /// Write nothing; exit `1` when a file would change.
    pub check: bool,
    pub json: bool,
}

/// One file's row of the `lute tag` report.
struct TagFile {
    path: PathBuf,
    /// Written, or — when nothing is written — would be.
    changed: bool,
    written: bool,
    lines: usize,
    instances: usize,
    refused: Option<String>,
    renumbered: Option<Vec<LineRenumber>>,
}

impl TagFile {
    fn new(path: &Path, renumber: bool) -> Self {
        TagFile {
            path: path.to_path_buf(),
            changed: false,
            written: false,
            lines: 0,
            instances: 0,
            refused: None,
            renumbered: renumber.then(Vec::new),
        }
    }

    /// Refuse the file with `message`: on stderr in text mode, in its row for
    /// the report.
    fn refuse(&mut self, message: String) {
        if !envelope::json_mode() {
            eprintln!("lute: {message}");
        }
        self.refused = Some(message);
    }

    fn to_json(&self) -> Value {
        let mut row = json!({
            "path": self.path.display().to_string(),
            "changed": self.changed,
            "lines": self.lines,
            "instances": self.instances,
        });
        if let Some(message) = &self.refused {
            row["refused"] = json!(message);
        }
        if let Some(changes) = &self.renumbered {
            row["renumbered"] = changes
                .iter()
                .map(|c| json!({"line": c.line, "from": c.from, "to": c.to}))
                .collect();
        }
        row
    }
}

/// Back-fill a stable `code` into every untagged `:line` and an `instance`
/// into every component use (dsl §12), rewriting each file in place. A thin
/// shell over [`lute_check::tag_document`] (the pure core that owns the
/// tagging logic): read, tag, and — only when at least one line was tagged —
/// write the result back, so an already-tagged document is left
/// byte-identical (idempotent).
///
/// `--renumber` renumbers instead ([`lute_check::retag_document`]): every
/// line's code is rewritten in clean document order — a drafting tool, so it
/// previews by default and writes only with `--commit` (0.47.2's `--force`).
/// Refused when frontmatter declares `codesLocked:` (published codes are
/// `lineId`/`voiceKey` identity; renumbering severs the localization/voice
/// join; missing component instance keys are still added) or when the
/// document has structural errors.
pub fn run_tag(opts: &TagOptions<'_>) -> ExitCode {
    let (files, single) = match selected(opts.paths, crate::find_lute_files, true) {
        Ok(found) => found,
        Err(err) => return envelope::fail(err),
    };
    if let Err(err) = require_readable(&files) {
        return envelope::fail(err);
    }
    let write_files = !opts.check && (!opts.renumber || opts.commit);
    let preview = opts.renumber && !opts.commit;
    let mut worst = Outcome::Unchanged;
    let mut failure: Option<CliError> = None;
    let mut records: Vec<TagFile> = Vec::new();
    let (mut changed, mut units) = (0, 0);
    let mut sources = TextTagSources {
        cache: &lute_load::InputCache::default(),
        users: BTreeMap::new(),
    };
    for file in &files {
        let scope = if single {
            Scope::Single
        } else {
            Scope::Tree(file)
        };
        let text_tags = match sources.text_directive_tags(file) {
            Ok(tags) => tags,
            Err(conflict) => {
                let shown = crate::render_diagnostics(
                    file,
                    std::slice::from_ref(&*conflict),
                    &crate::SeverityPolicy::default(),
                );
                // The report names the refused file, not where the fault is.
                if envelope::json_mode() {
                    eprintln!("{}", shown.trim_end());
                } else {
                    out(shown.trim_end());
                }
                let mut record = TagFile::new(file, opts.renumber);
                record.refused = Some(conflict.message);
                records.push(record);
                worst = worst.max(Outcome::Refused);
                continue;
            }
        };
        match tag_file(file, opts, write_files, scope, &text_tags) {
            Ok((outcome, record)) => {
                if outcome == Outcome::Changed {
                    changed += 1;
                    units += record.lines + record.instances;
                }
                worst = worst.max(outcome);
                records.push(record);
            }
            Err(err) => {
                envelope::write_failed(&mut failure, err);
                // Its row says nothing was changed.
                records.push(TagFile::new(file, opts.renumber));
                worst = Outcome::Failed;
            }
        }
    }
    let total = files.len();
    if preview || opts.check {
        if opts.renumber {
            out(&format!(
                "lute: would renumber {units} line(s) in {changed} of {total} file(s); \
                 pass --commit to apply"
            ));
        } else if !single {
            out(&format!(
                "lute: would tag {units} line(s) in {changed} of {total} file(s)"
            ));
        }
    } else if !single {
        let verb = if opts.renumber {
            "renumbered"
        } else {
            "tagged"
        };
        out(&format!(
            "lute: {verb} {units} line(s) in {changed} of {total} file(s)"
        ));
    }
    let would_change = opts.check && records.iter().any(|r| r.changed);
    let outcome = envelope::Outcome::passed(worst < Outcome::Refused && !would_change);
    if !opts.json {
        return outcome.into();
    }
    envelope::emit_report_failing(
        &outputs::TAG,
        outcome,
        failure,
        &json!({
            "mode": if opts.renumber { "renumber" } else { "tag" },
            "applied": records.iter().any(|r| r.written),
            "files": records.iter().map(TagFile::to_json).collect::<Vec<_>>(),
        }),
    )
}

fn tag_file(
    file: &Path,
    opts: &TagOptions<'_>,
    write_files: bool,
    scope: Scope<'_>,
    text_tags: &BTreeSet<String>,
) -> Result<(Outcome, TagFile), CliError> {
    let text = read(file)?;
    let mut record = TagFile::new(file, opts.renumber);

    if opts.renumber {
        let outcome = match lute_check::retag_document(&text, text_tags) {
            lute_check::RetagOutcome::LockedInstances { text: out, added } => {
                record.changed = true;
                record.instances = added;
                let message = if write_files {
                    write(file, &out)?;
                    record.written = true;
                    format!(
                        "{} declares `codesLocked:` — refusing line-code renumber; \
                         added {added} component instance key(s)",
                        file.display()
                    )
                } else {
                    self::out(&format!(
                        "{}: would add {added} component instance key(s)",
                        file.display()
                    ));
                    format!(
                        "{} declares `codesLocked:` — refusing line-code renumber",
                        file.display()
                    )
                };
                record.refuse(message);
                Outcome::Refused
            }
            lute_check::RetagOutcome::Locked => {
                let message = format!(
                    "{} declares `codesLocked:` — its codes are published identity \
                     (lineId/voiceKey); refusing to renumber. Remove the key or set it \
                     `false` to renumber a draft.",
                    file.display()
                );
                record.refuse(message);
                Outcome::Refused
            }
            lute_check::RetagOutcome::Broken => {
                let message = format!(
                    "{} has structural errors — fix `lute check` findings first; \
                     nothing was rewritten",
                    file.display()
                );
                record.refuse(message);
                Outcome::Refused
            }
            lute_check::RetagOutcome::Renumbered {
                text: out,
                renumbered,
                skipped,
                changes,
            } => {
                let outcome = if renumbered > 0 {
                    record.changed = true;
                    record.lines = renumbered;
                    if write_files {
                        write(file, &out)?;
                        record.written = true;
                        scope.say(&format!("renumbered {renumbered} line(s)"));
                    } else {
                        for change in &changes {
                            self::out(&format!(
                                "{}:{}: {} -> {}",
                                file.display(),
                                change.line,
                                change.from.as_deref().unwrap_or("(none)"),
                                change.to
                            ));
                        }
                    }
                    Outcome::Changed
                } else {
                    scope.say_unchanged("codes already in order");
                    Outcome::Unchanged
                };
                record.renumbered = Some(changes);
                if skipped > 0 {
                    scope.warn(&format!(
                        "{skipped} line(s) skipped (non-string `code` value)"
                    ));
                }
                outcome
            }
        };
        return Ok((outcome, record));
    }

    let tagged = lute_check::tag_document(&text, text_tags);
    if tagged.added == 0 {
        scope.say_unchanged("already tagged");
        return Ok((Outcome::Unchanged, record));
    }
    record.changed = true;
    record.lines = tagged.added - tagged.instances;
    record.instances = tagged.instances;
    if write_files {
        write(file, &tagged.text)?;
        record.written = true;
        scope.say(&format!("tagged {} line(s)", tagged.added));
    } else {
        scope.say(&format!("would tag {} line(s)", tagged.added));
    }
    Ok((Outcome::Changed, record))
}
