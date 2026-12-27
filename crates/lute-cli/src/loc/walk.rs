//! The document walk that extracts units and stamps each `lineId`.

use lute_check::meta::canonical_episode_key;
use lute_manifest::project::IdentityTemplates;
use lute_manifest::snapshot::CapabilitySnapshot;
use lute_syntax::ast::{Arm, Attr, AttrValue, Choice, ClipNode, Directive, Document, Node};

use super::units::Unit;

/// The component region a walk is currently inside: the component's file path
/// and the byte offset of the `::use` site IN THE CALLER (the sentinel's own
/// span, `normalize/use_expand.rs`). `None` outside any region.
type Region<'a> = Option<(&'a str, usize)>;

/// Everything one document's walk needs to stamp a `lineId`: the display path,
/// the identity PREFIX of the document scope being walked (`None` when the
/// document has none — a schema fragment), the project's
/// [`IdentityTemplates`], the resolved component table the
/// `__component-begin` sentinels name, and the capability snapshot that
/// says which directive attributes are `text` (0.51.0 §5.1). Carried by
/// reference so the recursive walk allocates nothing per node. A component
/// expansion's lines use the prefix extended by its `{component}#{n}`
/// segment ([`walk_nodes`]).
struct Cx<'a> {
    file: &'a str,
    prefix: Option<&'a str>,
    templates: &'a IdentityTemplates,
    components: &'a lute_check::ComponentSet,
    snapshot: &'a CapabilitySnapshot,
}

/// Push one unit per `text` attribute of directive call `d` (0.51.0 §5.5),
/// in the directive's declaration order. Its `lineId` is the addressing
/// pass's `{prefix}~{tag}~{code}~{attr}` — outside the `lineId` template —
/// reproducible, as a line's is, only when the call carries an authored
/// `code` (an untagged call's code is back-filled by the compiler).
fn walk_directive<'a>(
    cx: &Cx<'a>,
    d: &Directive,
    region: Region<'a>,
    prefix: Option<&str>,
    out: &mut Vec<Unit>,
) {
    let Some(decl) = cx.snapshot.directive(&d.tag).filter(|d| d.has_text_attr()) else {
        return;
    };
    let code = line_code(&d.attrs);
    for t in decl.text_attrs() {
        // A `@ref` or bare value is `E-ATTR-TYPE` and has no text of its own.
        let Some(text) = attr_str(&d.attrs, &t.name) else {
            continue;
        };
        out.push(Unit::Directive {
            file: cx.file.to_string(),
            line: d.span.line,
            byte: d.span.byte_start,
            outer_byte: region.map_or(d.span.byte_start, |(_, at)| at),
            source: region.map(|(f, _)| (f.to_string(), d.span.line)),
            line_id: prefix
                .zip(code.as_deref())
                .map(|(p, c)| format!("{p}~{}~{c}~{}", d.tag, t.name)),
            code: code.clone(),
            key: format!("{}.{}", d.tag, t.name),
            // The compiled `fields.<attr>`: the value with its `{{…}}`
            // markers as authored — the stale check's input.
            source_hash: lute_compile::locale::source_hash(text),
            text: text.to_string(),
        });
    }
}

/// A line's authored stable `code` (dsl §12), trimmed to the exact string the
/// addressing pass keys `lineId`/`voiceKey` on — mirrors
/// `lute-check`'s own `authored_code`. `None` when the line has no `code`, or
/// its `code` is not a string literal (an `@ref`/bare value is not a stable
/// code).
fn line_code(attrs: &[Attr]) -> Option<String> {
    attrs
        .iter()
        .find(|a| a.key == "code")
        .and_then(|a| match &a.value {
            AttrValue::Str(s) => Some(s.trim().to_string()),
            _ => None,
        })
}

/// A string-valued attribute (used for a `<hub>`'s `id`, which — unlike a
/// `<branch>` — has no dedicated AST field, dsl §7.3.2).
fn attr_str<'a>(attrs: &'a [Attr], key: &str) -> Option<&'a str> {
    attrs
        .iter()
        .find(|a| a.key == key)
        .and_then(|a| match &a.value {
            AttrValue::Str(s) => Some(s.as_str()),
            _ => None,
        })
}

/// Push a branch's or hub's prompt unit (dsl 0.47.0 §3.1), when it has one.
/// Its byte is the branch/hub's own, so it sorts before every option.
fn walk_prompt<'a>(
    cx: &Cx<'a>,
    group_id: &str,
    attrs: &[Attr],
    span: lute_core_span::Span,
    region: Region<'a>,
    out: &mut Vec<Unit>,
) {
    // Exactly the value the compiler stages as the record's `prompt`.
    let Some(text) = lute_compile::lower::attr_string(attrs, "prompt") else {
        return;
    };
    let key = format!("{group_id}.prompt");
    out.push(Unit::Choice {
        file: cx.file.to_string(),
        line: span.line,
        byte: span.byte_start,
        outer_byte: region.map_or(span.byte_start, |(_, at)| at),
        source: region.map(|(f, _)| (f.to_string(), span.line)),
        // The options' prefix (`walk_choice`): the document scope's.
        line_id: cx.prefix.map(|p| format!("{p}.{key}")),
        key,
        source_hash: lute_compile::locale::source_hash(&text),
        text,
        prompt: true,
    });
}

/// Push one choice/hub label unit plus recurse into its body. An option's
/// identity is the STRUCTURAL `{prefix}.{branchOrHubId}.{optionId}` the
/// addressing pass writes verbatim (`address.rs`'s `Choice`/`Hub` arms) — dsl
/// 0.8.0 §9 templates the LINE join only, never this one — under the
/// document scope (`cx.prefix`), as are prompts ([`walk_prompt`]). The body
/// is walked under `prefix`, the prefix in force at the choice (0.52.0 §8.3):
/// a body line inside a component expansion takes its scoped prefix, as
/// compile mints it.
fn walk_choice<'a>(
    cx: &Cx<'a>,
    group_id: &str,
    choice: &Choice,
    region: Region<'a>,
    prefix: Option<&str>,
    out: &mut Vec<Unit>,
) {
    let key = format!("{group_id}.{}", choice.id);
    out.push(Unit::Choice {
        file: cx.file.to_string(),
        line: choice.span.line,
        byte: choice.span.byte_start,
        outer_byte: region.map_or(choice.span.byte_start, |(_, at)| at),
        source: region.map(|(f, _)| (f.to_string(), choice.span.line)),
        line_id: cx.prefix.map(|p| format!("{p}.{key}")),
        key,
        text: choice.text.clone(),
        source_hash: lute_compile::locale::source_hash(&choice.text),
        prompt: false,
    });
    walk_nodes(cx, &choice.body, region, prefix, out);
}

/// Recursively collect translatable units from a node stream in document order
/// (mirrors `lute-check`'s `collect_lines` descent).
///
/// `region` is the component expansion the stream sits inside, if any. The
/// stream is post-`normalize_document`, so an expansion appears INLINE as
/// `__component-begin`, the bound body, `__component-end` — siblings in this
/// very list, and nestable, hence the local stack rather than a recursion.
/// Every other descent forwards `region` unchanged.
///
/// `prefix` is the identity prefix in force: the document scope's, extended
/// by each open expansion's `{component}#{n}` segment — exactly the prefix
/// the addressing pass mints that line under (dsl 0.22.0 §11).
fn walk_nodes<'a>(
    cx: &Cx<'a>,
    nodes: &[Node],
    region: Region<'a>,
    prefix: Option<&str>,
    out: &mut Vec<Unit>,
) {
    let mut region = region;
    let mut stack: Vec<Region<'a>> = Vec::new();
    // One entry per open expansion: its scoped prefix (`None` when the
    // document scope has no prefix to extend).
    let mut scoped: Vec<Option<String>> = Vec::new();
    for node in nodes {
        let prefix = scoped.last().map_or(prefix, |p| p.as_deref());
        match node {
            Node::Directive(d) if d.tag == lute_compile::normalize::COMPONENT_BEGIN => {
                let name = attr_str(&d.attrs, "component").unwrap_or("");
                // `'a`-bound, never borrowed from `nodes`: the fallback is
                // a literal, not `name`, so the region outlives this node.
                let src: &'a str = cx
                    .components
                    .table
                    .get(name)
                    .and_then(|def| def.src.to_str())
                    .unwrap_or("<unresolved component>");
                stack.push(region);
                // The FILE is the innermost component — that is where the line
                // is written. The OFFSET stays the outermost `::use` site,
                // because only that one is an offset into the caller; a nested
                // `::use`'s span points into the enclosing component file and
                // would sort the inner expansion nowhere near its invocation.
                region = Some((src, region.map_or(d.span.byte_start, |(_, at)| at)));
                let segment = lute_compile::normalize::component_scope(d);
                scoped.push(prefix.map(|p| format!("{p}.{segment}")));
            }
            Node::Directive(d) if d.tag == lute_compile::normalize::COMPONENT_END => {
                region = stack.pop().flatten();
                scoped.pop();
            }
            Node::Line(l) => {
                let code = line_code(&l.attrs);
                // Both halves must be known: an untagged line's code is
                // BACK-FILLED by the addressing pass from the post-expansion
                // command stream, which no source-only walk can reproduce.
                let line_id = match (prefix, &code) {
                    (Some(prefix), Some(code)) => {
                        Some(cx.templates.render_line_id(prefix, &l.speaker, code))
                    }
                    _ => None,
                };
                out.push(Unit::Line {
                    file: cx.file.to_string(),
                    line: l.span.line,
                    byte: l.span.byte_start,
                    outer_byte: region.map_or(l.span.byte_start, |(_, at)| at),
                    // The node is a CLONE of the component's own, so its span
                    // is the component file's position — exactly the line
                    // `source` wants.
                    source: region.map(|(f, _)| (f.to_string(), l.span.line)),
                    line_id,
                    code,
                    speaker: l.speaker.clone(),
                    text: l.text.clone(),
                    // dsl 0.47.0 §3.2: the compiled `LineCmd.text` — inline
                    // markup and escapes removed.
                    source_hash: lute_compile::locale::source_hash(&l.plain_text()),
                });
            }
            Node::Branch(b) => {
                walk_prompt(cx, &b.id, &b.attrs, b.span, region, out);
                for choice in &b.choices {
                    walk_choice(cx, &b.id, choice, region, prefix, out);
                }
            }
            Node::Hub(h) => {
                let id = attr_str(&h.attrs, "id").unwrap_or("");
                walk_prompt(cx, id, &h.attrs, h.span, region, out);
                for choice in &h.choices {
                    walk_choice(cx, id, choice, region, prefix, out);
                }
                if let Some(r) = &h.on_return {
                    walk_nodes(cx, &r.body, region, prefix, out);
                }
            }
            Node::Match(m) => {
                for arm in &m.arms {
                    match arm {
                        Arm::When { body, .. } | Arm::Otherwise { body, .. } => {
                            walk_nodes(cx, body, region, prefix, out);
                        }
                    }
                }
            }
            Node::Objective(o) => walk_nodes(cx, &o.body, region, prefix, out),
            Node::On(o) => walk_nodes(cx, &o.body, region, prefix, out),
            Node::Directive(d) => walk_directive(cx, d, region, prefix, out),
            Node::Timeline(t) => {
                for clip in t.tracks.iter().flat_map(|track| &track.clips) {
                    if let ClipNode::Directive(d) = &clip.node {
                        walk_directive(cx, d, region, prefix, out);
                    }
                }
            }
            Node::Set(_) => {}
            Node::Assert(_) | Node::Retract(_) => {}
        }
    }
}

/// A scene document's identity prefix: authored `id:` (dsl 0.15.0 §2) when
/// present and valid, else `{character}.{episodeId}` via the SHARED
/// [`canonical_episode_key`] `lute-compile`'s own prefix join and
/// whole-project `check`'s scene-key grouping both call. `None` when the
/// frontmatter carries neither a usable authored id nor a usable
/// `character`/`season`/`episode` triad — a quest document (whose prefix is
/// per-`<quest>`), a component/schema fragment, or a scene too broken to
/// identify. Reads the raw mapping directly (mirroring `connectivity.rs`'s
/// own `scene_identity`) because `id`/`episodeId` are never lifted into a
/// syntax-layer type here.
fn scene_prefix(doc: &Document) -> Option<String> {
    if let Some(id) = authored_doc_id(doc) {
        return Some(id);
    }
    let value: yaml_serde::Value = yaml_serde::from_str(&doc.meta.raw_yaml).ok()?;
    let yaml_serde::Value::Mapping(map) = value else {
        return None;
    };
    let key = |k: &str| yaml_serde::Value::String(k.to_string());
    let character = map.get(key("character"))?.as_str()?.to_string();
    if character.is_empty() {
        return None;
    }
    let season = map.get(key("season"))?.as_i64()?;
    let episode = map.get(key("episode"))?.as_i64()?;
    let episode_id = map.get(key("episodeId")).and_then(|v| v.as_str());
    Some(canonical_episode_key(
        &character, season, episode, episode_id,
    ))
}

/// The document's authored frontmatter `id:`, validated to the dsl 0.15.0 §2
/// charset (the whole-project compile gate rejects anything else, but `loc
/// export` never runs the checker so we mirror the charset here rather than
/// stamping an id `lute compile` would refuse). `None` when absent or
/// invalid; [`scene_prefix`] then falls through to the triad derivation.
fn authored_doc_id(doc: &Document) -> Option<String> {
    let value: yaml_serde::Value = yaml_serde::from_str(&doc.meta.raw_yaml).ok()?;
    let id = value.get("id")?.as_str()?.trim();
    let valid = !id.is_empty()
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-'));
    valid.then(|| id.to_string())
}

/// Collect every translatable unit from one parsed document. A scene's shots
/// all share ONE document-wide prefix (compile folds them into a single
/// identity scope); each `<quest>` is its OWN scope prefixed by its id (IR
/// addendum §4) — mirroring `address.rs`'s two `ShotRecords.prefix` callers
/// exactly — and so is each lore `<entry>` (dsl 0.19.0 §4) and each lore
/// `<beat>` bundle, prefixed by its canonical `<document id>.<beat id>` (dsl
/// 0.23.0 §4; no reproducible prefix without an authored document `id:`).
pub(crate) fn document_units(
    file: &str,
    doc: &Document,
    templates: &IdentityTemplates,
    components: &lute_check::ComponentSet,
    snapshot: &CapabilitySnapshot,
    out: &mut Vec<Unit>,
) {
    let scene = scene_prefix(doc);
    let cx = Cx {
        file,
        prefix: scene.as_deref(),
        templates,
        components,
        snapshot,
    };
    for shot in &doc.sections {
        walk_nodes(&cx, &shot.body, None, cx.prefix, out);
    }
    for quest in &doc.quests {
        let cx = Cx {
            prefix: Some(&quest.id),
            ..cx
        };
        walk_nodes(&cx, &quest.body, None, cx.prefix, out);
    }
    for entry in &doc.entries {
        let cx = Cx {
            prefix: Some(&entry.id),
            ..cx
        };
        walk_nodes(&cx, &entry.body, None, cx.prefix, out);
    }
    let doc_id = (!doc.beats.is_empty())
        .then(|| authored_doc_id(doc))
        .flatten();
    for beat in &doc.beats {
        let key = doc_id
            .as_deref()
            .map(|doc_id| lute_check::bundle_beat_key(doc_id, &beat.id));
        let cx = Cx {
            prefix: key.as_deref(),
            ..cx
        };
        walk_nodes(&cx, &beat.body, None, cx.prefix, out);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lute_core_span::Severity;

    /// 0.52.0 §8.3 (#213): a `<branch>` inside a component expansion — the
    /// latent path (a check-clean project refuses it, `E-COMPONENT-BODY`)
    /// — keeps its option and prompt under the document scope and walks
    /// its body under the expansion's scoped prefix, as compile mints them.
    #[test]
    fn a_choice_body_in_an_expansion_takes_the_scoped_prefix() {
        let (mut doc, diags) = lute_syntax::parse(
            "---\nkind: scene\nid: s\n---\n## Shot 1.\n::begin{component=\"c\" \
             scope=\"c#a\"}\n<branch id=\"pick\" prompt=\"Which?\">\n  <choice id=\"yes\" \
             text=\"Yes\">\n    @mira{code=\"0010\"}: Hi.\n  </choice>\n</branch>\n::end\n",
        );
        assert!(
            diags.iter().all(|d| d.severity != Severity::Error),
            "{diags:?}"
        );
        // The sentinels `normalize_document` writes around an expansion.
        for node in &mut doc.sections[0].body {
            if let Node::Directive(d) = node {
                d.tag = match d.tag.as_str() {
                    "begin" => lute_compile::normalize::COMPONENT_BEGIN.to_string(),
                    "end" => lute_compile::normalize::COMPONENT_END.to_string(),
                    _ => continue,
                };
            }
        }
        let mut out = Vec::new();
        document_units(
            "s.lute",
            &doc,
            &IdentityTemplates::default(),
            &lute_check::ComponentSet::default(),
            &CapabilitySnapshot::default(),
            &mut out,
        );
        let ids: Vec<Option<&str>> = out
            .iter()
            .map(|unit| match unit {
                Unit::Line { line_id, .. }
                | Unit::Choice { line_id, .. }
                | Unit::Directive { line_id, .. } => line_id.as_deref(),
            })
            .collect();
        assert_eq!(
            ids,
            [
                Some("s.pick.prompt"),
                Some("s.pick.yes"),
                Some("s.c#a.mira_0010")
            ]
        );
    }
}
