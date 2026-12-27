//! Line identity: the `identity:` templates and the rename ledger.

use serde::{Deserialize, Serialize};

use super::ResolveDiag;

/// A resolved canonical identity migration entry. The manifest loader keeps
/// source spans separately; this wire DTO is intentionally only the two
/// canonical keys that engines consume.
#[cfg_attr(feature = "json-schema", derive(schemars::JsonSchema))]
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct IdentityRename {
    /// The retired canonical NodeKey (e.g. `quest:oldQuest`).
    pub from: String,
    /// The canonical NodeKey that replaces it.
    pub to: String,
}

/// One authored ledger entry together with its manifest declaration location.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IdentityRenameDecl {
    pub rename: IdentityRename,
    pub span: Option<lute_core_span::Span>,
}

/// Diagnostic code for a malformed `identity:` template (0.8.0 §9).
pub const E_IDENTITY_TEMPLATE: &str = "E-IDENTITY-TEMPLATE";

/// 0.7.0's hardcoded `lineId` shape. The default, so a project that omits
/// `identity:` compiles byte-identically to 0.7.0.
pub const DEFAULT_LINE_ID_TEMPLATE: &str = "{prefix}.{speaker}_{code}";

/// The default `voiceKey` shape (v1: the voice bank IS the speaker, dsl §11).
/// `{prefix}` since dsl 0.22.0 §11: the 0.7.0 default `{speaker}-{code}`
/// repeated across documents, so every scene's `@ann{code="0010"}` landed on
/// one voice asset. A project with audio recorded against the old keys pins
/// `identity.voiceKey: "{speaker}-{code}"`.
pub const DEFAULT_VOICE_KEY_TEMPLATE: &str = "{prefix}.{speaker}-{code}";

/// The COMPLETE identity-template token set. Any other `{token}` is
/// [`E_IDENTITY_TEMPLATE`] at project load.
pub const IDENTITY_TOKENS: [&str; 3] = ["prefix", "speaker", "code"];

/// Raw `identity:` block — both template keys optional, with an optional
/// canonical-key rename mapping retained as YAML so malformed entries can
/// receive the ledger diagnostic rather than a generic manifest-shape error.
#[derive(Debug, Default, Deserialize, Clone)]
pub(crate) struct RawIdentity {
    #[serde(rename = "lineId", default)]
    line_id: Option<String>,
    #[serde(rename = "voiceKey", default)]
    voice_key: Option<String>,
    #[serde(rename = "requireStable", default)]
    pub(crate) require_stable: bool,
    #[serde(default)]
    pub(crate) renames: Option<yaml_serde::Value>,
}

/// Resolve the YAML mapping while retaining one source location per entry.
/// Graph-dependent endpoint checks belong to the project model.
pub(crate) fn resolve_identity_renames(
    raw: Option<yaml_serde::Value>,
    text: &str,
    locate: &dyn Fn(&[&str]) -> Option<std::ops::Range<usize>>,
) -> (Vec<IdentityRenameDecl>, Vec<ResolveDiag>) {
    let text_index = lute_core_span::TextIndex::new(text);
    let mut entries = Vec::new();
    let mut diags = Vec::new();
    let Some(raw) = raw else {
        return (entries, diags);
    };
    let yaml_serde::Value::Mapping(map) = raw else {
        diags.push(ResolveDiag {
            span: locate(&["identity", "renames"]),
            code: "E-RENAME-LEDGER".into(),
            message:
                "`identity.renames` must be a mapping from canonical NodeKey to canonical NodeKey"
                    .into(),
        });
        return (entries, diags);
    };
    for (from, to) in map {
        let Some(from) = from.as_str() else {
            diags.push(ResolveDiag {
                span: locate(&["identity", "renames"]),
                code: "E-RENAME-LEDGER".into(),
                message: "rename source keys must be canonical NodeKey strings".into(),
            });
            continue;
        };
        let span = locate(&["identity", "renames", from]);
        let Some(to) = to.as_str() else {
            diags.push(ResolveDiag {
                span,
                code: "E-RENAME-LEDGER".into(),
                message: format!(
                    "rename destination for `{from}` must be a canonical NodeKey string"
                ),
            });
            continue;
        };
        entries.push(IdentityRenameDecl {
            rename: IdentityRename {
                from: from.to_string(),
                to: to.to_string(),
            },
            span: span.map(|r| lute_core_span::Span::from_bytes(&text_index, r.start, r.end)),
        });
    }
    (entries, diags)
}

/// The resolved `identity:` block (0.8.0 §9, adoption G4): the `lineId` and
/// `voiceKey` join shapes the compiler stamps onto every line.
///
/// Pre-0.8.0 both were hardcoded, which blocked adopters whose existing assets
/// already key voice/translation tables on a different convention (Stage's
/// 6,640 rows use `npc_koyuki_ep05.koyuki-0010`, i.e. a `-` join). Templating
/// them costs nothing when unused: [`Default`] is the documented default pair.
///
/// Only the LINE identity is templated. A choice/hub option's
/// `{prefix}.{branchOrHubId}.{optionId}` is structural, not a content join,
/// and stays fixed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IdentityTemplates {
    pub line_id: String,
    pub voice_key: String,
}

impl Default for IdentityTemplates {
    fn default() -> Self {
        Self {
            line_id: DEFAULT_LINE_ID_TEMPLATE.to_string(),
            voice_key: DEFAULT_VOICE_KEY_TEMPLATE.to_string(),
        }
    }
}

impl IdentityTemplates {
    /// Render `line_id` for one line. Never panics.
    pub fn render_line_id(&self, prefix: &str, speaker: &str, code: &str) -> String {
        render_identity_template(&self.line_id, prefix, speaker, code)
    }

    /// Render `voice_key` for one voiced line. Never panics.
    pub fn render_voice_key(&self, prefix: &str, speaker: &str, code: &str) -> String {
        render_identity_template(&self.voice_key, prefix, speaker, code)
    }

    /// Every [`E_IDENTITY_TEMPLATE`] this pair raises, in `lineId`-then-
    /// `voiceKey` order. Empty for a conforming pair (in particular for
    /// [`Default`]). Pure — `load_project` uses the same check to decide which
    /// field to reset.
    pub fn validate(&self) -> Vec<ResolveDiag> {
        let mut diags = Vec::new();
        validate_template(&self.line_id, "lineId", &mut diags);
        validate_template(&self.voice_key, "voiceKey", &mut diags);
        diags
    }
}

/// Walk `template` once, handing each run of literal text plus the `{token}`
/// that terminates it (bare name, braces stripped) to `piece`; the trailing
/// literal arrives with `None`. An unterminated `{` is literal text. The scan
/// never fails, so validation and rendering can never disagree about a
/// template's decomposition.
fn scan_template(template: &str, mut piece: impl FnMut(&str, Option<&str>)) {
    let mut rest = template;
    while let Some(open) = rest.find('{') {
        // `tail` starts AT the `{`; `close` is the `}` offset within its name.
        let (lit, tail) = rest.split_at(open);
        let Some(close) = tail[1..].find('}') else {
            piece(rest, None);
            return;
        };
        piece(lit, Some(&tail[1..1 + close]));
        rest = &tail[close + 2..];
    }
    piece(rest, None);
}

/// Substitute `{prefix}`/`{speaker}`/`{code}` in `template`. Never panics and
/// never allocates twice: the output is sized up front.
///
/// An unknown token is rejected at project load, and the offending template is
/// reset to its default there — so this arm is reachable only for a hand-built
/// [`IdentityTemplates`], where the token is emitted verbatim rather than
/// silently dropped.
pub fn render_identity_template(template: &str, prefix: &str, speaker: &str, code: &str) -> String {
    let mut out = String::with_capacity(template.len() + prefix.len() + speaker.len() + code.len());
    scan_template(template, |lit, token| {
        out.push_str(lit);
        match token {
            Some("prefix") => out.push_str(prefix),
            Some("speaker") => out.push_str(speaker),
            Some("code") => out.push_str(code),
            Some(other) => {
                out.push('{');
                out.push_str(other);
                out.push('}');
            }
            None => {}
        }
    });
    out
}

/// Push every [`E_IDENTITY_TEMPLATE`] `template` raises onto `diags`; `true`
/// when it conforms. `field` is the authored key (`lineId`/`voiceKey`) so the
/// message points at the YAML the author wrote.
///
/// Two rejections: an unknown `{token}` (a typo would otherwise be emitted
/// literally into every id), and a template that renders empty — checked by
/// rendering against non-empty probes, so only a literally empty template
/// trips it.
fn validate_template(template: &str, field: &str, diags: &mut Vec<ResolveDiag>) -> bool {
    let mut ok = true;
    let mut tilde = false;
    scan_template(template, |lit, token| {
        tilde |= lit.contains('~');
        if let Some(name) = token
            && !IDENTITY_TOKENS.contains(&name)
        {
            ok = false;
            diags.push(ResolveDiag {
                span: None,
                code: E_IDENTITY_TEMPLATE.to_string(),
                message: format!(
                    "unknown token `{{{name}}}` in identity template `{field}`; \
                         valid tokens are {{prefix}}, {{speaker}}, {{code}}"
                ),
            });
        }
    });
    // 0.51.0 §5.3: `~` separates a directive text identity
    // (`{prefix}~{tag}~{code}~{attr}`), which no line id may imitate.
    if tilde && field == "lineId" {
        ok = false;
        diags.push(ResolveDiag {
            span: None,
            code: E_IDENTITY_TEMPLATE.to_string(),
            message: format!(
                "identity template `{field}` contains `~`, which is reserved for directive \
                 text identities"
            ),
        });
    }
    if ok && render_identity_template(template, "x", "x", "x").is_empty() {
        ok = false;
        diags.push(ResolveDiag {
            span: None,
            code: E_IDENTITY_TEMPLATE.to_string(),
            message: format!("identity template `{field}` resolves to an empty string"),
        });
    }
    ok
}

/// Resolve the raw `identity:` block: each key defaults to its default shape
/// independently, and a REJECTED key falls back to that same default (fail
/// closed — a malformed template must never reach the artifact). Returns the
/// resolved pair plus its `E-IDENTITY-TEMPLATE` diagnostics.
pub(crate) fn resolve_identity(
    raw: Option<RawIdentity>,
    locate: &dyn Fn(&[&str]) -> Option<std::ops::Range<usize>>,
) -> (IdentityTemplates, Vec<ResolveDiag>) {
    let raw = raw.unwrap_or_default();
    let mut diags = Vec::new();
    let mut resolved = IdentityTemplates::default();
    for (field, t, into) in [
        ("lineId", raw.line_id, &mut resolved.line_id),
        ("voiceKey", raw.voice_key, &mut resolved.voice_key),
    ] {
        let Some(t) = t else { continue };
        let before = diags.len();
        if validate_template(&t, field, &mut diags) {
            *into = t;
        }
        for d in &mut diags[before..] {
            d.span = locate(&["identity", field]);
        }
    }
    (resolved, diags)
}

#[cfg(test)]
mod tests {
    use crate::project::load_project;

    #[test]
    fn identity_rename_mapping_is_loaded_with_source_location() {
        let root_scratch = lute_scratch::ScratchDir::new();
        let root = root_scratch.join("identity-renames");
        std::fs::create_dir_all(&root).unwrap();
        let path = root.join("lute.project.yaml");
        std::fs::write(
            &path,
            "defaultProfile: core\nprofiles:\n  core:\n    plugins: {}\nidentity:\n  renames:\n    \"quest:old\": \"quest:new\"\n",
        )
        .unwrap();
        let config = load_project(&root).unwrap().unwrap();
        assert_eq!(config.identity_renames.len(), 1);
        assert_eq!(config.identity_renames[0].rename.from, "quest:old");
        assert!(config.identity_renames[0].span.is_some());
    }
}
