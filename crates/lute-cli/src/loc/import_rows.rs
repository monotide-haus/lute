//! The rows of an export file, read back from JSON or CSV.

use super::export::CSV_COLUMNS;

/// One parsed input row: the join key and the translated string.
pub(crate) struct ImportRow {
    /// `None`/empty when the source row carries no reproducible `lineId`.
    pub(crate) line_id: Option<String>,
    /// A per-row locale override; `None` falls back to the file's own tag.
    pub(crate) locale: Option<String>,
    pub(crate) text: String,
    /// The `{{…}}` grammar of the row's source surface (0.53.0 §8.1), from
    /// its `kind`; a CSV without a `kind` column reads as the label grammar
    /// (a `{{` with no `}}` is literal), and `compile --locale-bundle` judges
    /// a line by the line grammar.
    pub(crate) grammar: lute_compile::locale::TextGrammar,
    /// The row's `sourceHash` (dsl 0.47.0 §3.2); `None` when absent/empty.
    pub(crate) source_hash: Option<String>,
    /// 1-based position for error messages (a CSV record index including the
    /// header row, or a JSON array index + 1).
    pub(crate) row: usize,
}

/// Parse `loc export`'s JSON array back into rows.
pub(crate) fn parse_json_rows(text: &str) -> Result<Vec<ImportRow>, String> {
    let value: serde_json::Value =
        serde_json::from_str(text).map_err(|e| format!("not valid JSON: {e}"))?;
    let arr = value
        .as_array()
        .ok_or_else(|| "root must be an array of export rows".to_string())?;
    let mut rows = Vec::with_capacity(arr.len());
    for (i, entry) in arr.iter().enumerate() {
        let row = i + 1;
        let obj = entry
            .as_object()
            .ok_or_else(|| format!("entry {row} is not an object"))?;
        // Every row's translatable string is its `text` (dsl 0.37.0 D7) —
        // exactly what `render_json` writes for both kinds.
        let (field, grammar) = match obj.get("kind").and_then(serde_json::Value::as_str) {
            Some(kind @ ("line" | "choice" | "prompt" | "directive")) => {
                ("text", lute_compile::locale::TextGrammar::of_row_kind(kind))
            }
            Some(other) => {
                return Err(format!(
                    "entry {row} has unknown `kind` `{other}` (expected `line`, `choice`, \
                     `prompt` or `directive`)"
                ));
            }
            None => return Err(format!("entry {row} has no `kind`")),
        };
        let text = obj
            .get(field)
            .and_then(serde_json::Value::as_str)
            .ok_or_else(|| format!("entry {row} has no string `{field}`"))?;
        rows.push(ImportRow {
            line_id: obj
                .get("lineId")
                .and_then(serde_json::Value::as_str)
                .map(str::to_string),
            // PRESENT-but-empty is preserved (the caller reports it as an
            // empty locale tag); only an absent/`null` key means "no override".
            // JSON, unlike CSV, can tell those two apart, so it does.
            locale: match obj.get("locale") {
                None | Some(serde_json::Value::Null) => None,
                Some(serde_json::Value::String(s)) => Some(s.clone()),
                Some(_) => return Err(format!("entry {row} has a non-string `locale`")),
            },
            text: text.to_string(),
            grammar,
            source_hash: match obj.get("sourceHash") {
                None | Some(serde_json::Value::Null) => None,
                Some(serde_json::Value::String(s)) => {
                    Some(s.trim().to_string()).filter(|s| !s.is_empty())
                }
                Some(_) => return Err(format!("entry {row} has a non-string `sourceHash`")),
            },
            row,
        });
    }
    Ok(rows)
}

/// Parse `loc export --format csv`'s table back into rows, BY HEADER NAME.
pub(crate) fn parse_csv_rows(text: &str) -> Result<Vec<ImportRow>, String> {
    let records = parse_csv(text)?;
    let mut records = records.into_iter().enumerate();
    let (_, header) = records
        .next()
        .ok_or_else(|| "empty CSV: no header row".to_string())?;
    let column = |name: &str| header.iter().position(|h| h.trim() == name);
    let expected = CSV_COLUMNS.join(",");
    let line_id_at = column("lineId")
        .ok_or_else(|| format!("CSV header has no `lineId` column (expected `{expected}`)"))?;
    let text_at = column("text")
        .ok_or_else(|| format!("CSV header has no `text` column (expected `{expected}`)"))?;
    let locale_at = column("locale");
    let hash_at = column("sourceHash");
    let kind_at = column("kind");

    let mut rows = Vec::new();
    for (i, record) in records {
        let row = i + 1;
        // A blank separator line is not a row.
        if record.iter().all(String::is_empty) {
            continue;
        }
        let Some(text) = record.get(text_at) else {
            return Err(format!(
                "row {row} has {} field(s), too few for the {} declared column(s)",
                record.len(),
                header.len()
            ));
        };
        rows.push(ImportRow {
            line_id: record.get(line_id_at).cloned(),
            locale: locale_at
                .and_then(|at| record.get(at))
                .filter(|s| !s.is_empty())
                .cloned(),
            text: text.clone(),
            grammar: kind_at
                .and_then(|at| record.get(at))
                .map_or(lute_compile::locale::TextGrammar::Label, |kind| {
                    lute_compile::locale::TextGrammar::of_row_kind(kind.trim())
                }),
            source_hash: hash_at
                .and_then(|at| record.get(at))
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty()),
            row,
        });
    }
    Ok(rows)
}

/// Split RFC-4180 text into records of fields — the exact dialect
/// `render_csv`/[`csv_field`](super::export::csv_field) write: `,` separators, `CRLF` (or bare `LF`)
/// record breaks, `"`-quoted fields with `""` escaping a literal quote, and
/// quoted fields free to contain separators and newlines.
///
/// Hand-rolled rather than pulling in a CSV crate for one reader: the dialect
/// is fixed by our own writer sitting twenty lines above, and the whole thing
/// is a character loop with one flag.
fn parse_csv(text: &str) -> Result<Vec<Vec<String>>, String> {
    let mut records: Vec<Vec<String>> = Vec::new();
    let mut record: Vec<String> = Vec::new();
    let mut field = String::new();
    let mut in_quotes = false;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if in_quotes {
            match c {
                // A doubled quote is one literal quote; a lone one closes.
                '"' if chars.peek() == Some(&'"') => {
                    chars.next();
                    field.push('"');
                }
                '"' => in_quotes = false,
                _ => field.push(c),
            }
            continue;
        }
        match c {
            '"' if field.is_empty() => in_quotes = true,
            '"' => return Err("unescaped `\"` inside an unquoted field".to_string()),
            ',' => record.push(std::mem::take(&mut field)),
            '\r' | '\n' => {
                if c == '\r' && chars.peek() == Some(&'\n') {
                    chars.next();
                }
                record.push(std::mem::take(&mut field));
                records.push(std::mem::take(&mut record));
            }
            _ => field.push(c),
        }
    }
    if in_quotes {
        return Err("unterminated quoted field".to_string());
    }
    // A file not ending in a newline still has one last record.
    if !field.is_empty() || !record.is_empty() {
        record.push(field);
        records.push(record);
    }
    Ok(records)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::loc::export::csv_field;
    #[test]
    fn csv_reader_round_trips_the_writers_quoting() {
        // Every quoting case `csv_field` produces: a comma, a doubled quote,
        // and an embedded newline inside one quoted field.
        let written = format!(
            "{}\r\n{}\r\n",
            CSV_COLUMNS.join(","),
            [
                csv_field("line"),
                csv_field("a.lute"),
                csv_field("7"),
                csv_field("x.n_0010"),
                csv_field("0010"),
                csv_field("n"),
                csv_field(""),
                csv_field("he said \"hi, there\"\nand left"),
            ]
            .join(",")
        );
        let rows = parse_csv_rows(&written).expect("writer output re-reads");
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].line_id.as_deref(), Some("x.n_0010"));
        assert_eq!(rows[0].text, "he said \"hi, there\"\nand left");
        assert_eq!(
            rows[0].locale, None,
            "no `locale` column -> the file stem decides"
        );
    }

    #[test]
    fn csv_reader_rejects_an_unterminated_quote() {
        let bad = format!(
            "{}\r\nline,a.lute,1,x,0010,n,,\"oops\r\n",
            CSV_COLUMNS.join(",")
        );
        assert!(parse_csv_rows(&bad).is_err());
    }

    #[test]
    fn csv_reader_takes_columns_by_name_and_honors_a_locale_column() {
        let src = "text,locale,lineId\r\nこんにちは,ja-JP,x.n_0010\r\n";
        let rows = parse_csv_rows(src).expect("column order is free");
        assert_eq!(rows[0].line_id.as_deref(), Some("x.n_0010"));
        assert_eq!(rows[0].locale.as_deref(), Some("ja-JP"));
        assert_eq!(rows[0].text, "こんにちは");
    }

    /// 0.53.0 §8.1: a CSV row's grammar is its `kind`'s; a CSV without a
    /// `kind` column reads every row by the label grammar (a `{{` with no
    /// `}}` is literal text), and `compile` still judges a line by its own.
    #[test]
    fn csv_reader_defaults_to_the_label_grammar_without_a_kind_column() {
        use lute_compile::locale::{TextGrammar, marker_syntax_fault};
        let rows = parse_csv_rows("lineId,text\r\nx.n_0010,open {{ here\r\n").expect("parses");
        assert_eq!(rows[0].grammar, TextGrammar::Label);
        assert_eq!(marker_syntax_fault(&rows[0].text, rows[0].grammar), None);
        let rows = parse_csv_rows(
            "kind,lineId,text\r\nline,x.n_0010,open {{ here\r\nprompt,x.b.prompt,P\r\n",
        )
        .expect("parses");
        assert_eq!(rows[0].grammar, TextGrammar::Line);
        assert!(marker_syntax_fault(&rows[0].text, rows[0].grammar).is_some());
        assert_eq!(rows[1].grammar, TextGrammar::Label);
    }

    #[test]
    fn json_reader_takes_text_for_a_choice_and_a_line() {
        let src = r#"[
          {"kind":"line","file":"a.lute","line":1,"lineId":"x.n_0010","code":"0010","speaker":"n","text":"hi"},
          {"kind":"choice","file":"a.lute","line":2,"lineId":"x.b.go","key":"b.go","text":"Go"},
          {"kind":"line","file":"a.lute","line":3,"lineId":null,"code":null,"speaker":"n","text":"untagged"}
        ]"#;
        let rows = parse_json_rows(src).expect("export shape parses");
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0].text, "hi");
        assert_eq!(
            rows[1].text, "Go",
            "a choice row's translation is its `text`"
        );
        assert_eq!(rows[2].line_id, None, "an untagged row carries no join key");
    }

    #[test]
    fn json_reader_rejects_a_shape_export_never_writes() {
        assert!(parse_json_rows("{}").is_err(), "root must be an array");
        assert!(
            parse_json_rows(r#"[{"text":"hi"}]"#).is_err(),
            "`kind` is required"
        );
        assert!(
            parse_json_rows(r#"[{"kind":"song","text":"hi"}]"#).is_err(),
            "an unknown `kind` is a defect, not something to guess past"
        );
    }
}
