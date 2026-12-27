//! `lute fix`: every mechanical migration applied to each file.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use lute_check::{FixKept, FixRule, RuleCounts};
use serde_json::json;

use super::cel_slots::rewrite_lute_cel;
use super::domain_renames::rewrite_yaml_domains;
use super::fix_inputs::FixInputs;
use super::version_stamps::{rewrite_bindings_version, rewrite_lute_version};
use super::volume::rewrite_volume;
use super::yaml_cel::rewrite_yaml_cel;
use super::{Outcome, Scope, out, read, require_readable, selected, write};
use crate::envelope::{self, CliError, outputs};

/// Apply `lute fix`'s mechanical migrations in place (dsl §7.1, §7.3, 0.18.0
/// §3 and 0.32.0 §1.3), rewriting a file only when a span was actually
/// changed (never with `--check`, which exits `1` when any fix applies). CEL
/// slots are visited through the shared syntax walker; YAML project surfaces
/// use the same byte-preserving CEL rewriter. Each changed file's line names
/// its [`FixRule`]s; a site the document's capability snapshot keeps from the
/// 0.37 attribute rename is printed on stderr, or is a `kept` row of the
/// report with `--json` (spec 0.53.0 §4.2, §4.3).
pub fn run_fix(paths: &[PathBuf], check: bool, json: bool) -> ExitCode {
    let (files, single) = match selected(paths, fix_targets, false) {
        Ok(found) => found,
        Err(err) => return envelope::fail(err),
    };
    if let Err(err) = require_readable(&files) {
        return envelope::fail(err);
    }
    let mut inputs = FixInputs::default();
    let volume = inputs.volume_eligibility(&files);
    let mut worst = Outcome::Unchanged;
    let mut failure: Option<CliError> = None;
    let mut rows: Vec<(PathBuf, FileFix)> = Vec::new();
    let (mut changed, mut fixes) = (0, 0);
    for (file, &volume) in files.iter().zip(&volume) {
        let scope = if single {
            Scope::Single
        } else {
            Scope::Tree(file)
        };
        match fix_file(file, scope, &inputs, volume, !check, &mut failure) {
            Ok(fixed) => {
                if fixed.outcome == Outcome::Changed {
                    changed += 1;
                    fixes += fixed.rules.total();
                }
                worst = worst.max(fixed.outcome);
                rows.push((file.clone(), fixed));
            }
            Err(err) => {
                envelope::write_failed(&mut failure, err);
                worst = Outcome::Failed;
            }
        }
    }
    if !single {
        let verb = if check { "would apply" } else { "applied" };
        out(&format!(
            "lute: {verb} {fixes} fix(es) in {changed} of {} file(s)",
            files.len()
        ));
    }
    let outcome = envelope::Outcome::passed(worst != Outcome::Failed && !(check && changed > 0));
    if !json {
        return outcome.into();
    }
    envelope::emit_report_failing(
        &outputs::FIX,
        outcome,
        failure,
        &json!({
            "applied": !check && changed > 0,
            "files": rows
                .iter()
                .map(|(path, fixed)| json!({
                    "path": path.display().to_string(),
                    "changed": fixed.outcome == Outcome::Changed,
                    "fixes": fixed.rules.total(),
                    "rules": fixed
                        .rules
                        .applied()
                        .map(|(rule, n)| json!({ "rule": rule.id(), "fixes": n }))
                        .collect::<Vec<_>>(),
                    "kept": fixed
                        .kept
                        .iter()
                        .map(|k| json!({
                            "line": k.line,
                            "column": k.column,
                            "rule": k.rule.id(),
                            "reason": k.reason.id(),
                        }))
                        .collect::<Vec<_>>(),
                }))
                .collect::<Vec<_>>(),
        }),
    )
}

/// The `long_about` of `lute fix --help`: every [`FixRule`] with its
/// description, and the stamp rule (spec 0.53.0 §4.3).
pub(crate) fn fix_long_about() -> String {
    let mut text = String::from(
        "Apply mechanical, meaning-preserving source migrations in place. `lute fix` applies \
         every migration of every older release, not only the version raise. Each changed \
         file's line names the rules that applied, with their counts:\n",
    );
    for rule in FixRule::ALL {
        text.push_str(&format!("\n  {}: {}", rule.id(), rule.describe()));
    }
    text.push_str(
        "\n\nA directive attribute key that the active profile declares as a stamp of that \
         directive is not a 0.37 spelling and is kept; so is every such key in a document whose \
         plugins did not resolve. Each kept site is printed on stderr \
         (`lute fix: <path>:<line>:<column>: kept …`).\n\n\
         Byte-exact and comment-preserving; writes back only when something changed. A \
         directory migrates `.lute` and project/schema YAML files recursively, sorted; several \
         paths migrate in the order given. Exit `0` on success, `1` when `--check` \
         finds a fix or a file cannot be written, `2` when a path cannot be read \
         (nothing is written then).",
    );
    text
}

/// What `lute fix` did to one file.
struct FileFix {
    outcome: Outcome,
    rules: RuleCounts,
    kept: Vec<FixKept>,
}

/// The files a directory operand migrates, sorted per directory. Like every
/// other walk ([`lute_load::find_lute_files`], model discovery) it does not
/// descend a directory symlink inside `path`; `path` itself is read even
/// when it is one, as an operand named explicitly is.
fn fix_targets(path: &Path) -> std::io::Result<Vec<PathBuf>> {
    fn visit(dir: &Path, out: &mut Vec<PathBuf>) -> std::io::Result<()> {
        let mut entries = std::fs::read_dir(dir)?.collect::<Result<Vec<_>, _>>()?;
        entries.sort_by_key(std::fs::DirEntry::file_name);
        for entry in entries {
            let p = entry.path();
            let kind = entry.file_type()?;
            if kind.is_dir() {
                visit(&p, out)?;
            } else if kind.is_symlink() && p.is_dir() {
                continue;
            } else if p
                .extension()
                .is_some_and(|ext| ext == "lute" || ext == "yaml" || ext == "yml")
            {
                out.push(p);
            }
        }
        Ok(())
    }
    let mut files = Vec::new();
    visit(path, &mut files)?;
    Ok(files)
}

fn fix_file(
    file: &Path,
    scope: Scope<'_>,
    inputs: &FixInputs,
    volume: bool,
    write_files: bool,
    failure: &mut Option<CliError>,
) -> Result<FileFix, CliError> {
    let text = read(file)?;
    let yaml = file
        .extension()
        .is_some_and(|ext| ext == "yaml" || ext == "yml");
    // A YAML file carries no directive a plugin could stamp: it is judged
    // against the core snapshot, as every key was before 0.53.
    let legacy = if yaml {
        lute_check::fix_document(&text, Some(lute_manifest::core::core_snapshot()))
    } else {
        inputs.fix_lute(file, &text)
    };
    // The report's `kept` rows carry these.
    if !envelope::json_mode() {
        for kept in &legacy.kept {
            eprintln!("lute fix: {}:{}", file.display(), kept.message());
        }
    }
    let (mut out, mut rules) = (legacy.text, legacy.rules);
    let cel = if yaml {
        rewrite_yaml_cel(&out)
    } else {
        rewrite_lute_cel(&out)
    };
    rules.add(FixRule::Cel032, cel.changed);
    out = cel.text;
    if yaml {
        let domains = rewrite_yaml_domains(&out);
        for (line, renamed) in &domains.kept {
            eprintln!(
                "lute fix: {}:{line}: kept `{}:` — `{}:` is already declared",
                file.display(),
                renamed.old,
                renamed.new
            );
        }
        rules.add(FixRule::DomainRename, domains.rewrite.changed);
        out = domains.rewrite.text;
    }
    let stamp = rewrite_lute_version(&out, file);
    rules.add(FixRule::LuteVersion, stamp.changed);
    out = stamp.text;
    let bindings = rewrite_bindings_version(&out, file);
    rules.add(FixRule::BindingsVersion, bindings.changed);
    out = bindings.text;
    if volume {
        let renamed = rewrite_volume(&out, yaml);
        rules.add(FixRule::Volume, renamed.changed);
        out = renamed.text;
    }
    let changed = rules.total();
    if changed == 0 {
        scope.say_unchanged("nothing to fix");
        return Ok(FileFix {
            outcome: Outcome::Unchanged,
            rules,
            kept: legacy.kept,
        });
    }
    let named = rules
        .applied()
        .map(|(rule, n)| format!("{} {n}", rule.id()))
        .collect::<Vec<_>>()
        .join(", ");
    if write_files {
        if let Err(error) = write(file, &out) {
            envelope::write_failed(failure, error);
            // Nothing of it was applied; what it keeps still stands.
            return Ok(FileFix {
                outcome: Outcome::Failed,
                rules: RuleCounts::default(),
                kept: legacy.kept,
            });
        }
        scope.say(&format!("applied {changed} fix(es): {named}"));
    } else {
        scope.say(&format!("would apply {changed} fix(es): {named}"));
    }
    Ok(FileFix {
        outcome: Outcome::Changed,
        rules,
        kept: legacy.kept,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// spec 0.53.0 §4.3 (#230): `lute fix --help` names every rule with its
    /// description, the 0.37 directive attribute renames included, and says
    /// a stamp is kept.
    #[test]
    fn fix_help_names_every_rule() {
        use clap::CommandFactory;
        let mut cli = crate::cli::Cli::command();
        let help = cli
            .find_subcommand_mut("fix")
            .expect("`lute fix` is a subcommand")
            .render_long_help()
            .to_string();
        for rule in FixRule::ALL {
            assert!(
                help.contains(&format!("{}: {}", rule.id(), rule.describe())),
                "`{}` missing from:\n{help}",
                rule.id()
            );
        }
        assert!(help.contains("`::cg{action}`"), "{help}");
        assert!(
            help.contains(
                "declares as a stamp of that directive is not a 0.37 spelling and is kept"
            ),
            "{help}"
        );
    }
}
