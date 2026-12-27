//! `lute loc report`: word and line counts per document and speaker.

use std::collections::BTreeMap;
use std::path::Path;
use std::process::ExitCode;

use super::collect::collect_units;
use super::units::Unit;
use crate::envelope::{Outcome, outputs};

/// Count words in a content line's `text` per the module's documented rule:
/// remove the `{{`/`}}` interpolation delimiters, then count whitespace-split
/// non-empty tokens.
fn word_count(text: &str) -> usize {
    text.replace("{{", "")
        .replace("}}", "")
        .split_whitespace()
        .count()
}

/// Per-speaker accumulator within one document (or project-wide).
#[derive(Default, Clone)]
struct SpeakerStat {
    lines: usize,
    words: usize,
}

/// One document's aggregated report row.
#[derive(Default)]
struct DocStat {
    lines: usize,
    tagged: usize,
    untagged: usize,
    words: usize,
    choices: usize,
    /// Branch/hub prompts (dsl 0.47.0 §3.1); their words are in `words`.
    prompts: usize,
    /// Directive `text` attributes (0.51.0 §5.5); their words are in
    /// `words`. Shown only when nonzero.
    directive_texts: usize,
    speakers: BTreeMap<String, SpeakerStat>,
}

/// Word/line-count report per document and speaker. See [`crate::LocCommand::Report`].
pub fn run_report(dir: &Path, json: bool) -> ExitCode {
    let units = match collect_units(dir) {
        Ok(u) => u,
        Err(code) => return code,
    };

    // Aggregate per document (BTreeMap keeps documents in stable path order).
    let mut docs: BTreeMap<String, DocStat> = BTreeMap::new();
    let mut totals = DocStat::default();
    for u in &units {
        let stat = docs.entry(u.file().to_string()).or_default();
        match u {
            Unit::Line {
                code,
                speaker,
                text,
                ..
            } => {
                let words = word_count(text);
                stat.lines += 1;
                stat.words += words;
                if code.is_some() {
                    stat.tagged += 1;
                } else {
                    stat.untagged += 1;
                }
                let sp = stat.speakers.entry(speaker.clone()).or_default();
                sp.lines += 1;
                sp.words += words;

                totals.lines += 1;
                totals.words += words;
                if code.is_some() {
                    totals.tagged += 1;
                } else {
                    totals.untagged += 1;
                }
                let tsp = totals.speakers.entry(speaker.clone()).or_default();
                tsp.lines += 1;
                tsp.words += words;
            }
            // A prompt is narration-like text with no speaker: its words
            // count toward the document and project totals, and it has its
            // own count (it is not a choice label).
            Unit::Choice {
                prompt: true, text, ..
            } => {
                let words = word_count(text);
                stat.prompts += 1;
                stat.words += words;
                totals.prompts += 1;
                totals.words += words;
            }
            Unit::Choice { .. } => {
                stat.choices += 1;
                totals.choices += 1;
            }
            // 0.51.0 §5.5: counted like a prompt — words in the document
            // and project totals (no speaker's), plus its own count.
            Unit::Directive { text, .. } => {
                let words = word_count(text);
                stat.directive_texts += 1;
                stat.words += words;
                totals.directive_texts += 1;
                totals.words += words;
            }
        }
    }

    if json {
        return crate::envelope::emit_report(
            &outputs::LOC_REPORT,
            Outcome::Success,
            &report_json(&docs, &totals),
        );
    }
    crate::envelope::emit_text(&render_report_human(&docs, &totals), Outcome::Success)
}

/// The report as a stable JSON object.
fn report_json(docs: &BTreeMap<String, DocStat>, totals: &DocStat) -> serde_json::Value {
    let speakers_json = |speakers: &BTreeMap<String, SpeakerStat>| -> Vec<serde_json::Value> {
        speakers
            .iter()
            .map(|(name, s)| {
                serde_json::json!({ "speaker": name, "lines": s.lines, "words": s.words })
            })
            .collect()
    };
    let documents: Vec<serde_json::Value> = docs
        .iter()
        .map(|(file, d)| {
            let mut doc = serde_json::json!({
                "file": file,
                "lines": d.lines,
                "tagged": d.tagged,
                "untagged": d.untagged,
                "words": d.words,
                "choices": d.choices,
                "prompts": d.prompts,
                "speakers": speakers_json(&d.speakers),
            });
            if d.directive_texts > 0 {
                doc["directiveTexts"] = d.directive_texts.into();
            }
            doc
        })
        .collect();
    let mut value = serde_json::json!({
        "documents": documents,
        "totals": {
            "documents": docs.len(),
            "lines": totals.lines,
            "tagged": totals.tagged,
            "untagged": totals.untagged,
            "words": totals.words,
            "choices": totals.choices,
            "prompts": totals.prompts,
            "speakers": speakers_json(&totals.speakers),
        },
    });
    if totals.directive_texts > 0 {
        value["totals"]["directiveTexts"] = totals.directive_texts.into();
    }
    value
}

/// Render the report as aligned human tables: a per-document summary, a
/// per-speaker project-wide summary, and a totals line.
fn render_report_human(docs: &BTreeMap<String, DocStat>, totals: &DocStat) -> String {
    let mut s = String::new();

    // Per-document table.
    let file_w = docs
        .keys()
        .map(std::string::String::len)
        .chain(std::iter::once("document".len()))
        .max()
        .unwrap_or(8);
    // 0.51.0 §5.5: a `directive texts` column only when a document has one.
    let texts = totals.directive_texts > 0;
    let row = |s: &mut String, name: &str, d: &DocStat| {
        s.push_str(&format!(
            "{:<file_w$}  {:>6}  {:>6}  {:>8}  {:>6}  {:>7}  {:>7}",
            name, d.lines, d.words, d.untagged, d.tagged, d.choices, d.prompts
        ));
        if texts {
            s.push_str(&format!("  {:>15}", d.directive_texts));
        }
        s.push('\n');
    };
    s.push_str(&format!(
        "{:<file_w$}  {:>6}  {:>6}  {:>8}  {:>6}  {:>7}  {:>7}",
        "document", "lines", "words", "untagged", "tagged", "choices", "prompts"
    ));
    if texts {
        s.push_str(&format!("  {:>15}", "directive texts"));
    }
    s.push('\n');
    for (file, d) in docs {
        row(&mut s, file, d);
    }
    row(&mut s, "TOTAL", totals);

    // Per-speaker (project-wide) table.
    if !totals.speakers.is_empty() {
        let sp_w = totals
            .speakers
            .keys()
            .map(std::string::String::len)
            .chain(std::iter::once("speaker".len()))
            .max()
            .unwrap_or(7);
        s.push('\n');
        s.push_str(&format!(
            "{:<sp_w$}  {:>6}  {:>6}\n",
            "speaker", "lines", "words"
        ));
        for (name, sp) in &totals.speakers {
            s.push_str(&format!(
                "{:<sp_w$}  {:>6}  {:>6}\n",
                name, sp.lines, sp.words
            ));
        }
    }

    s.push_str(&format!(
        "\n{} document(s), {} line(s), {} word(s), {} choice(s), {} prompt(s)",
        docs.len(),
        totals.lines,
        totals.words,
        totals.choices,
        totals.prompts
    ));
    if texts {
        s.push_str(&format!(", {} directive text(s)", totals.directive_texts));
    }
    s.push('\n');
    s
}
