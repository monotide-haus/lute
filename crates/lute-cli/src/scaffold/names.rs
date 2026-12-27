//! A new document's id, path and title from its name.

use std::path::{Path, PathBuf};

use lute_check::ident_from_name;

/// A `lute new` document id from its name: every `/`- or `.`-separated
/// segment through [`ident_from_name`], joined by `.` — so a dotted name keeps its
/// dots (`isolde.night` → `isolde.night`, `talk/mara-first` →
/// `talk.maraFirst`), matching the dotted `<group>.<name>` ids the templates
/// and docs use, while `-` (forbidden in a segment, dsl §9.4) still camels.
pub(crate) fn to_id(name: &str, fallback: &str) -> String {
    let segs: Vec<String> = name
        .split(['/', '.'])
        .map(|seg| ident_from_name(seg, fallback))
        .collect();
    segs.join(".")
}

/// Where a `lute new` document named `name` lands under `folder`: named
/// after its id — each `/` of the name a subfolder (its own id segment),
/// the last part's id the file stem (`talk/mara-first` →
/// `talk/maraFirst.lute`, `The Epilogue` → `theEpilogue.lute`,
/// `isolde.night` → `isolde.night.lute`).
pub(crate) fn id_path(folder: &Path, name: &str, fallback: &str) -> PathBuf {
    let mut parts: Vec<&str> = name.split('/').collect();
    let last = parts.pop().unwrap_or(name);
    let mut path = folder.to_path_buf();
    for dir in parts {
        path.push(ident_from_name(dir, fallback));
    }
    path.push(format!("{}.lute", to_id(last, fallback)));
    path
}

/// A `lute new` document's `title:` from its name: the last `/` segment,
/// split at `-`, `_`, `.`, spaces and lower→upper camel boundaries, each word
/// capitalized (`the-cellar` → `The Cellar`, `talk/maraFirst` → `Mara
/// First`) — a title reads as prose, not as a file stem (round-5 FS-F11).
pub(crate) fn title_case(name: &str) -> String {
    let stem = name.rsplit('/').next().unwrap_or(name);
    let mut words: Vec<String> = Vec::new();
    let mut word = String::new();
    let mut prev_lower = false;
    for ch in stem.chars() {
        if (matches!(ch, '-' | '_' | '.' | ' ') || (ch.is_uppercase() && prev_lower))
            && !word.is_empty()
        {
            words.push(std::mem::take(&mut word));
        }
        if !matches!(ch, '-' | '_' | '.' | ' ') {
            if word.is_empty() {
                word.extend(ch.to_uppercase());
            } else {
                word.push(ch);
            }
        }
        prev_lower = ch.is_lowercase() || ch.is_ascii_digit();
    }
    if !word.is_empty() {
        words.push(word);
    }
    if words.is_empty() {
        stem.to_string()
    } else {
        words.join(" ")
    }
}
