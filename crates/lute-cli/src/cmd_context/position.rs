//! `lute context --at`: the expected type and visible symbols at a source position.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use super::query_outline::position_outline;
use super::{attr_type_str, refuse_position};
use crate::envelope::{self, CliError, ErrorCode, Outcome, outputs};
use crate::project::{discover_project, resolve_project};
use lute_load::build_input;

pub(crate) fn run_position_context(
    _file: &Path,
    json: bool,
    providers: Option<&Path>,
    project: Option<&Path>,
    permission_profile: Option<&str>,
    spec: &str,
) -> ExitCode {
    let (path, line, column) = match parse_position(spec) {
        Ok(value) => value,
        Err(error) => {
            let given = format!("invalid --at `{spec}`: {error}");
            let masked = format!("invalid --at: {error}");
            return refuse_position(envelope::shown(&given, &masked));
        }
    };
    let source = match std::fs::read_to_string(&path) {
        Ok(source) => source,
        Err(error) => {
            return envelope::fail(CliError::io(
                &path,
                error.kind(),
                format!("lute: cannot read {}: {error}", path.display()),
            ));
        }
    };
    // Preserve the legacy `--at` note: this path probed the nearest manifest
    // even when an explicit project was supplied, while the project still won.
    let root = if project.is_some() {
        let discovered = discover_project(&path, None);
        project.map(Path::to_path_buf).or(discovered)
    } else {
        resolve_project(&path, None)
    };
    let built = match build_input(&path, providers, root.as_deref(), permission_profile) {
        Ok(built) => built,
        Err(e) => return envelope::fail(e.into()),
    };
    let (doc, _) = lute_syntax::parse(&source);
    let Some(offset) = line_column_offset(&source, line, column) else {
        let given = format!("--at {spec} is outside the source");
        return refuse_position(envelope::shown(
            &given,
            "the --at coordinate is outside the source",
        ));
    };
    let resolution = match lute_resolve::resolve_position(
        lute_resolve::PositionQuery {
            document: &doc,
            source: &source,
            byte_offset: offset,
        },
        built.input.imports(),
        built.input.snapshot(),
    ) {
        Ok(resolution) => resolution,
        Err(error) => {
            return envelope::fail(CliError::new(
                ErrorCode::ContextFailed,
                format!("lute: position query refused: {error:?}"),
            ));
        }
    };
    let value = serde_json::json!({
        "expectedType": resolution.expected_type.as_ref().map(|ty| attr_type_str(ty).0),
        "visibleSymbols": resolution.visible_symbols.iter().map(symbol_json).collect::<Vec<_>>(),
        "cursor": resolution.cursor.map(|cursor| serde_json::json!({"kind":cursor.kind,"span":cursor.span})),
    });
    if json {
        envelope::emit_report(&outputs::CONTEXT_POSITION, Outcome::Success, &value)
    } else {
        envelope::emit_text(&position_outline(&value), Outcome::Success)
    }
}

fn symbol_json(symbol: &lute_resolve::Symbol) -> serde_json::Value {
    let (ty, members) = symbol
        .ty
        .as_ref()
        .map(attr_type_str)
        .map_or((None, None), |(label, members)| (Some(label), members));
    serde_json::json!({"name":symbol.name,"kind":symbol.kind,"type":ty,"members":members,"declaration":symbol.declaration.as_ref().map(|d| serde_json::json!({"file":d.file,"span":d.span}))})
}

fn parse_position(raw: &str) -> Result<(PathBuf, usize, usize), String> {
    let mut fields = raw.rsplitn(3, ':');
    #[expect(
        clippy::map_err_ignore,
        reason = "the usage message says what is wrong; the `ParseIntError` text adds nothing"
    )]
    let column = fields
        .next()
        .ok_or("missing column")?
        .parse()
        .map_err(|_| "column must be a positive integer")?;
    #[expect(
        clippy::map_err_ignore,
        reason = "the usage message says what is wrong; the `ParseIntError` text adds nothing"
    )]
    let line = fields
        .next()
        .ok_or("missing line")?
        .parse()
        .map_err(|_| "line must be a positive integer")?;
    let path = fields.next().ok_or("missing file")?;
    if line == 0 || column == 0 {
        return Err("line and column are one-based".into());
    }
    Ok((PathBuf::from(path), line, column))
}

fn line_column_offset(source: &str, line: usize, column: usize) -> Option<usize> {
    let mut start = 0usize;
    let mut current = 1usize;
    let mut line_text = None;
    for segment in source.split_inclusive('\n') {
        if current == line {
            line_text = Some((start, segment.strip_suffix('\n').unwrap_or(segment)));
            break;
        }
        start = start.checked_add(segment.len())?;
        current = current.checked_add(1)?;
    }
    let (start, line_text) = match line_text {
        Some(line) => line,
        None if source.ends_with('\n') && current == line => (source.len(), ""),
        None => return None,
    };
    let wanted = u32::try_from(column.checked_sub(1)?).ok()?;
    let mut units = 0u32;
    for (offset, character) in line_text.char_indices() {
        if units >= wanted {
            return Some(start + offset);
        }
        let next = units.checked_add(
            u32::try_from(character.len_utf16()).expect("a char is 1 or 2 UTF-16 units"),
        )?;
        if next > wanted {
            return Some(start + offset + character.len_utf8());
        }
        units = next;
    }
    (units == wanted).then_some(start + line_text.len())
}

#[cfg(test)]
mod tests {
    use super::line_column_offset;

    #[test]
    fn position_columns_use_utf16_units() {
        let source = "x 😀 run.state";
        let byte = source.find("run.state").unwrap();
        let column = source[..byte].encode_utf16().count() + 1;
        assert_eq!(line_column_offset(source, 1, column), Some(byte));
    }

    #[test]
    fn position_columns_beyond_line_are_rejected() {
        assert_eq!(line_column_offset("abc", 1, 5), None);
        assert_eq!(line_column_offset("abc\n", 1, 4), Some(3));
        assert_eq!(line_column_offset("abc", 2, 1), None);
    }
}
