//! A rewritten text and its count of spliced spans.

#[derive(Default)]
pub(crate) struct Rewrite {
    pub(crate) text: String,
    pub(crate) changed: usize,
}

pub(crate) fn apply_edits(text: &str, mut edits: Vec<(usize, usize, String)>) -> Rewrite {
    edits.sort_by_key(|(start, _, _)| *start);
    let mut out = text.to_string();
    let mut changed = 0;
    for (start, end, replacement) in edits.into_iter().rev() {
        if start <= end && end <= out.len() && out.get(start..end).is_some() {
            out.replace_range(start..end, &replacement);
            changed += 1;
        }
    }
    Rewrite { text: out, changed }
}
