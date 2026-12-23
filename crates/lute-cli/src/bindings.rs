use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use lute_compile::ir::Command;
use lute_core_span::{Diagnostic, Layer, Severity, Span, TextIndex};
use lute_manifest::bindings::{Bindings, Idle};
use lute_manifest::relations::EntityKindDecl;
use lute_manifest::yaml_text::{YamlStep, yaml_span};
use lute_model::ProjectModel;

pub(crate) fn check_model(model: &ProjectModel) -> Vec<(PathBuf, Diagnostic)> {
    let path = model.root().join("player.bindings.yaml");
    if !path.is_file() {
        return Vec::new();
    }
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) => {
            return vec![(
                path,
                diag(
                    "E-BINDING-SHAPE",
                    format!("cannot read player bindings: {error}"),
                    Span {
                        byte_start: 0,
                        byte_end: 0,
                        line: 0,
                        column: 0,
                        utf16_range: (0, 0),
                    },
                ),
            )];
        }
    };
    if let Some(message) = effect_shape_error(&text) {
        let mut out = vec![(
            path.clone(),
            diag("E-BINDING-EFFECT", message, locate(&text, "effect")),
        )];
        if let Some(declared) = declared_version(&text) {
            check_version_value(&path, &text, &declared, &mut out);
        }
        return out;
    }
    let bindings = match yaml_serde::from_str::<Bindings>(&text) {
        Ok(value) => value,
        Err(error) => {
            let span = error.location().map_or_else(
                || locate(&text, "bindingsVersion"),
                |loc| {
                    let at = line_offset(&text, loc.line(), loc.column());
                    Span::from_bytes(
                        &TextIndex::new(&text),
                        at,
                        at.saturating_add(1).min(text.len()),
                    )
                },
            );
            let mut out = vec![(
                path.clone(),
                diag("E-BINDING-SHAPE", error.to_string(), span),
            )];
            if let Some(declared) = declared_version(&text) {
                check_version_value(&path, &text, &declared, &mut out);
            }
            return out;
        }
    };
    let mut out = Vec::new();
    let anchor = |needle: &str| locate(&text, needle);
    check_title_shape(&path, &text, &bindings, &mut out);
    check_version_value(&path, &text, &bindings.bindings_version, &mut out);
    check_section_lines(&path, &text, &bindings, &mut out);
    let mut domains = BTreeMap::<String, BTreeSet<String>>::new();
    let mut cast = BTreeSet::new();
    let mut occasions = BTreeMap::new();
    // The project's `entities:` kinds, merged across documents like
    // `occasions` — the vocabulary flow targets are checked against.
    let mut kinds = BTreeMap::<String, EntityKindDecl>::new();
    for document in model.documents() {
        for (name, domain) in document.folded.domains.iter() {
            domains
                .entry(name.clone())
                .or_default()
                .extend(domain.members.iter().cloned());
        }
        cast.extend(document.folded.cast.keys().cloned());
        occasions.extend(document.folded.occasions.clone());
        kinds.extend(document.folded.env.rel_vocab.kinds.clone());
    }
    check_domain_map(
        &bindings.anchors,
        "anchor",
        domains.get("anchor"),
        &anchor,
        &mut out,
    );
    check_domain_map(
        &bindings.actions,
        "action",
        domains.get("action"),
        &anchor,
        &mut out,
    );
    check_domain_map(
        &bindings.transitions,
        "transition",
        domains.get("transition"),
        &anchor,
        &mut out,
    );
    check_domain_map(
        &bindings.framing,
        "framing",
        domains.get("framing"),
        &anchor,
        &mut out,
    );
    check_domain_map(
        &bindings.camera_move,
        "cameraMove",
        domains.get("cameraMove"),
        &anchor,
        &mut out,
    );
    check_domain_map(
        &bindings.cg_layouts,
        "cgLayout",
        domains.get("cgLayout"),
        &anchor,
        &mut out,
    );
    check_domain_map(
        &bindings.text_styles,
        "textStyle",
        domains.get("textStyle"),
        &anchor,
        &mut out,
    );
    check_domain_map(
        &bindings.sequences,
        "sequence",
        domains.get("sequence"),
        &anchor,
        &mut out,
    );
    // 0.42.0 §3.2: one gain per `volume` member, each finite in [0, 1].
    check_domain_map(
        &bindings.volumes,
        "volume",
        domains.get("volume"),
        &anchor,
        &mut out,
    );
    for (member, gain) in &bindings.volumes {
        if !(gain.is_finite() && (0.0..=1.0).contains(gain)) {
            let span = yaml_span(
                &text,
                &[
                    YamlStep::Key("volumes"),
                    YamlStep::Key(member),
                    YamlStep::Value,
                ],
            )
            .unwrap_or_else(|| anchor(member));
            out.push((
                path.clone(),
                diag(
                    "E-BINDING-SHAPE",
                    format!(
                        "volume binding `{member}` gain must be a finite number in [0, 1], \
                         got `{gain}`"
                    ),
                    span,
                ),
            ));
        }
    }
    for (id, character) in &bindings.characters {
        if !cast.contains(id) {
            out.push((
                path.clone(),
                diag(
                    "E-BINDING-KEY",
                    unknown_key("character", id, &cast),
                    anchor(id),
                ),
            ));
        }
        check_domain_keys(
            &character.sprite.emotions,
            "emotion",
            domains.get("emotion"),
            &anchor,
            &mut out,
        );
        for (costume, sprite) in &character.costumes {
            if let Some(members) = domains.get("costume") {
                if !members.contains(costume) {
                    out.push((
                        path.clone(),
                        diag(
                            "E-BINDING-KEY",
                            unknown_key("costume", costume, members),
                            anchor(costume),
                        ),
                    ));
                }
            }
            check_domain_keys(
                &sprite.emotions,
                "emotion",
                domains.get("emotion"),
                &anchor,
                &mut out,
            );
        }
    }
    let mut used = Usage::default();
    if let Some(title) = &bindings.ui.title {
        for reference in [&title.background, &title.music].into_iter().flatten() {
            if bindings.assets.contains_key(reference.as_str()) {
                used.assets.insert(reference.clone());
            }
        }
    }
    if let Some(ended) = &bindings.ui.ended {
        for screen in ended.screens.values() {
            if let Some(reference) = &screen.background {
                if bindings.assets.contains_key(reference.as_str()) {
                    used.assets.insert(reference.clone());
                }
            }
        }
    }
    for document in model.documents() {
        if let Some(artifact) = &document.artifact {
            for command in &artifact.commands {
                used.add(command);
            }
        }
    }
    if let Some(ended) = &bindings.ui.ended {
        let members = model.documents().iter().find_map(|document| {
            document
                .folded
                .env
                .state
                .string_members(&ended.by)
                .map(|members| members.iter().cloned().collect::<BTreeSet<_>>())
        });
        match members {
            Some(members) => check_domain_keys(
                &ended.screens,
                "ended screen",
                Some(&members),
                &anchor,
                &mut out,
            ),
            None => out.push((
                path.clone(),
                diag(
                    "E-BINDING-KEY",
                    format!(
                        "ended binding `by: {}` is not a declared state path with a \
                         closed domain (enum or entity kind with `members:`)",
                        ended.by
                    ),
                    anchor(&ended.by),
                ),
            )),
        }
    }
    usage_check(&path, &text, &bindings, &used, &anchor, &mut out);
    files_check(model.root(), &bindings, &path, &text, &anchor, &mut out);
    for character in used.characters {
        if !bindings.characters.contains_key(&character) {
            out.push((
                path.clone(),
                diag(
                    "W-BINDING-MISSING",
                    format!(
                        "cast member `{character}` appears on stage but has no character binding"
                    ),
                    anchor(&character),
                ),
            ));
        }
    }
    check_flow(&bindings, &occasions, &kinds, &path, &anchor, &mut out);
    for (diagnostic_path, _) in &mut out {
        if diagnostic_path.as_os_str().is_empty() {
            *diagnostic_path = path.clone();
        }
    }
    out
}

/// 0.47.0 §4.2: the toolchain line — `MAJOR.MINOR` of
/// [`lute_check::LUTE_LANG_VERSION`] — the `bindingsVersion` a current
/// bindings file declares.
pub(crate) fn toolchain_line() -> String {
    let version = lute_check::LUTE_LANG_VERSION;
    let mut parts = version.splitn(3, '.');
    match (parts.next(), parts.next()) {
        (Some(major), Some(minor)) => format!("{major}.{minor}"),
        _ => version.to_string(),
    }
}

/// A `bindingsVersion` of the form `MAJOR.MINOR` (ASCII digits) as a
/// comparable pair; `None` for anything else.
pub(crate) fn bindings_line(value: &str) -> Option<(u64, u64)> {
    let (major, minor) = value.split_once('.')?;
    // A canonical decimal: `0` or digits without a leading zero, so a value
    // that parses equal to the line is spelled exactly like it.
    let number = |part: &str| {
        let canonical = !part.is_empty()
            && part.bytes().all(|b| b.is_ascii_digit())
            && (part == "0" || !part.starts_with('0'));
        canonical.then(|| part.parse().ok()).flatten()
    };
    Some((number(major)?, number(minor)?))
}

/// 0.47.0 §4.1: a written `ui.title` binds at least one of `text`,
/// `background`, `music`, and `text` is a non-empty string.
fn check_title_shape(
    path: &Path,
    text: &str,
    bindings: &Bindings,
    out: &mut Vec<(PathBuf, Diagnostic)>,
) {
    let Some(title) = &bindings.ui.title else {
        return;
    };
    let at =
        |steps: &[YamlStep<'_>]| yaml_span(text, steps).unwrap_or_else(|| locate(text, "title"));
    if title.text.is_none() && title.background.is_none() && title.music.is_none() {
        out.push((
            path.to_path_buf(),
            diag(
                "E-BINDING-SHAPE",
                "`ui.title` binds nothing — write at least one of `text`, `background`, `music`, \
                 or remove `ui.title` (dsl 0.47.0 §4.1)"
                    .to_string(),
                at(&[YamlStep::Key("ui"), YamlStep::Key("title")]),
            ),
        ));
    }
    if title.text.as_deref() == Some("") {
        out.push((
            path.to_path_buf(),
            diag(
                "E-BINDING-SHAPE",
                "`ui.title.text` is empty — it is the title heading and must be a non-empty \
                 string; remove the key to draw no heading (dsl 0.47.0 §4.1)"
                    .to_string(),
                at(&[
                    YamlStep::Key("ui"),
                    YamlStep::Key("title"),
                    YamlStep::Key("text"),
                ]),
            ),
        ));
    }
}

/// The declared `bindingsVersion` of a file that does not decode as
/// [`Bindings`] (an unknown section, a bad effect): read alone, so the
/// stale-value warning still says when the file is newer than the toolchain.
fn declared_version(text: &str) -> Option<String> {
    #[derive(serde::Deserialize)]
    struct Declared {
        #[serde(rename = "bindingsVersion")]
        bindings_version: String,
    }
    yaml_serde::from_str::<Declared>(text)
        .ok()
        .map(|declared| declared.bindings_version)
}

/// 0.47.0 §4.2: `W-BINDINGS-VERSION-STALE` at the `bindingsVersion` value
/// when it is not the toolchain line — older, newer or not `MAJOR.MINOR`.
/// The older wording names `lute fix` only when `lute fix` raises this file.
fn check_version_value(
    path: &Path,
    text: &str,
    declared: &str,
    out: &mut Vec<(PathBuf, Diagnostic)>,
) {
    let line = toolchain_line();
    if declared == line {
        return;
    }
    let current = lute_check::LUTE_LANG_VERSION;
    let message = match (bindings_line(declared), bindings_line(&line)) {
        (Some(d), Some(l)) if d > l => format!(
            "`bindingsVersion: \"{declared}\"` is newer than this toolchain's bindings line \
             \"{line}\" (Lute {current}) — upgrade the toolchain; do not downgrade the stamp \
             (dsl 0.47.0 §4.2)"
        ),
        (Some(_), _) => {
            let fix = if crate::rewrite::fixes_bindings_version(text, path) {
                " (`lute fix` does it)"
            } else {
                ""
            };
            format!(
                "`bindingsVersion: \"{declared}\"` is stale — this toolchain's bindings line is \
                 \"{line}\" (Lute {current}); update it to `bindingsVersion: \"{line}\"`{fix} \
                 (dsl 0.47.0 §4.2)"
            )
        }
        (None, _) => format!(
            "`bindingsVersion: \"{declared}\"` is not `MAJOR.MINOR` — restamp it as \
             `bindingsVersion: \"{line}\"`, this toolchain's bindings line (Lute {current}) \
             (dsl 0.47.0 §4.2)"
        ),
    };
    let span = yaml_span(text, &[YamlStep::Key("bindingsVersion"), YamlStep::Value])
        .unwrap_or_else(|| locate(text, "bindingsVersion"));
    out.push((
        path.to_path_buf(),
        diag("W-BINDINGS-VERSION-STALE", message, span),
    ));
}

/// 0.47.0 §4.2: `E-BINDINGS-VERSION` at each section newer than a
/// `MAJOR.MINOR` declared line.
fn check_section_lines(
    path: &Path,
    text: &str,
    bindings: &Bindings,
    out: &mut Vec<(PathBuf, Diagnostic)>,
) {
    let declared = bindings.bindings_version.as_str();
    let parsed = bindings_line(declared);
    let Some(declared_line) = parsed else {
        return;
    };
    // (section, line it needs, key path of the span)
    let mut sections: Vec<(String, (u64, u64), Vec<YamlStep<'_>>)> = Vec::new();
    for (name, spec) in &bindings.vfx {
        if matches!(spec, lute_manifest::bindings::VfxSpec::Custom(_)) {
            sections.push((
                format!("vfx.{name}` with `effect: custom"),
                (0, 41),
                vec![YamlStep::Key("vfx"), YamlStep::Key(name)],
            ));
        }
    }
    if !bindings.volumes.is_empty() {
        sections.push(("volumes".into(), (0, 42), vec![YamlStep::Key("volumes")]));
    }
    if bindings.ui.ended.is_some() {
        sections.push((
            "ui.ended".into(),
            (0, 46),
            vec![YamlStep::Key("ui"), YamlStep::Key("ended")],
        ));
    }
    if bindings.ui.title.as_ref().is_some_and(|t| t.text.is_some()) {
        sections.push((
            "ui.title.text".into(),
            (0, 47),
            vec![
                YamlStep::Key("ui"),
                YamlStep::Key("title"),
                YamlStep::Key("text"),
            ],
        ));
    }
    for (section, (major, minor), steps) in sections {
        if (major, minor) <= declared_line {
            continue;
        }
        let last = match steps.last() {
            Some(YamlStep::Key(key)) => *key,
            _ => "bindingsVersion",
        };
        let span = yaml_span(text, &steps).unwrap_or_else(|| locate(text, last));
        out.push((
            path.to_path_buf(),
            diag(
                "E-BINDINGS-VERSION",
                format!(
                    "`{section}` needs bindingsVersion \"{major}.{minor}\" or newer; this file \
                     declares \"{declared}\" (dsl 0.47.0 §4.2)"
                ),
                span,
            ),
        ));
    }
}

#[derive(Default)]
struct Usage {
    assets: BTreeSet<String>,
    backgrounds: BTreeSet<String>,
    times: BTreeSet<String>,
    moods: BTreeSet<String>,
    sfx: BTreeSet<String>,
    vfx: BTreeSet<String>,
    characters: BTreeSet<String>,
}
impl Usage {
    fn add(&mut self, command: &Command) {
        match command {
            Command::Bg(c) => {
                if let Some(v) = &c.location {
                    self.backgrounds.insert(v.clone());
                }
                if let Some(v) = &c.time {
                    self.times.insert(v.clone());
                }
                if let Some(v) = &c.asset_id {
                    self.assets.insert(v.clone());
                }
            }
            Command::Music(c) => {
                if let Some(v) = &c.mood {
                    self.moods.insert(v.clone());
                }
                if let Some(v) = &c.asset_id {
                    self.assets.insert(v.clone());
                }
            }
            Command::Sfx(c) => {
                if let Some(v) = &c.sound {
                    self.sfx.insert(v.clone());
                }
                if let Some(v) = &c.asset_id {
                    self.assets.insert(v.clone());
                }
            }
            Command::Vfx(c) => {
                self.vfx.insert(c.r#type.clone());
            }
            Command::Actor(c) => {
                self.characters.insert(c.character.clone());
            }
            Command::Cg(c) => {
                self.assets.insert(c.asset_id.clone());
            }
            Command::Video(c) => {
                self.assets.insert(c.asset_id.clone());
            }
            Command::Sequence(_)
            | Command::Camera(_)
            | Command::Line(_)
            | Command::Set(_)
            | Command::Assert(_)
            | Command::Retract(_)
            | Command::Choice(_)
            | Command::Match(_)
            | Command::Hub(_)
            | Command::Jump(_)
            | Command::End(_)
            | Command::Barrier(_)
            | Command::Quest(_)
            | Command::On(_)
            | Command::Plugin(_)
            | Command::Entry(_)
            | Command::Accept(_)
            | Command::Beat(_) => {}
        }
    }
}

fn usage_check(
    path: &Path,
    text: &str,
    bindings: &Bindings,
    used: &Usage,
    anchor: &impl Fn(&str) -> Span,
    out: &mut Vec<(PathBuf, Diagnostic)>,
) {
    for key in &used.assets {
        if !bindings.assets.contains_key(key) {
            out.push((
                path.to_path_buf(),
                diag(
                    "W-BINDING-MISSING",
                    format!("asset `{key}` is used but has no binding"),
                    anchor(key),
                ),
            ));
        }
    }
    for key in bindings.assets.keys() {
        if !used.assets.contains(key) {
            out.push((
                path.to_path_buf(),
                diag(
                    "W-BINDING-UNUSED",
                    format!("asset binding `{key}` is unused"),
                    anchor(key),
                ),
            ));
        }
    }
    for key in &used.backgrounds {
        if !bindings.backgrounds.contains_key(key) {
            out.push((
                path.to_path_buf(),
                diag(
                    "W-BINDING-MISSING",
                    format!("background `{key}` is used but has no binding"),
                    anchor(key),
                ),
            ));
        }
    }
    for key in bindings.backgrounds.keys() {
        if !used.backgrounds.contains(key) {
            out.push((
                path.to_path_buf(),
                diag(
                    "W-BINDING-UNUSED",
                    format!("background binding `{key}` is unused"),
                    anchor(key),
                ),
            ));
        }
    }
    for key in &used.times {
        if !bindings
            .backgrounds
            .values()
            .any(|bg| bg.times.contains_key(key))
        {
            out.push((
                path.to_path_buf(),
                diag(
                    "W-BINDING-MISSING",
                    format!("background time `{key}` is used but has no binding"),
                    anchor(key),
                ),
            ));
        }
    }
    for key in &used.moods {
        if !bindings.music.moods.contains_key(key) {
            out.push((
                path.to_path_buf(),
                diag(
                    "W-BINDING-MISSING",
                    format!("music mood `{key}` is used but has no binding"),
                    anchor(key),
                ),
            ));
        }
    }
    for key in bindings.music.moods.keys() {
        if !used.moods.contains(key) {
            out.push((
                path.to_path_buf(),
                diag(
                    "W-BINDING-UNUSED",
                    format!("music mood binding `{key}` is unused"),
                    anchor(key),
                ),
            ));
        }
    }
    for key in &used.sfx {
        if !bindings.sfx.contains_key(key) {
            out.push((
                path.to_path_buf(),
                diag(
                    "W-BINDING-MISSING",
                    format!("sfx `{key}` is used but has no binding"),
                    anchor(key),
                ),
            ));
        }
    }
    for key in bindings.sfx.keys() {
        if !used.sfx.contains(key) {
            out.push((
                path.to_path_buf(),
                diag(
                    "W-BINDING-UNUSED",
                    format!("sfx binding `{key}` is unused"),
                    anchor(key),
                ),
            ));
        }
    }
    for key in &used.vfx {
        if !bindings.vfx.contains_key(key) {
            out.push((
                path.to_path_buf(),
                diag(
                    "W-BINDING-MISSING",
                    format!("vfx `{key}` is used but has no binding"),
                    anchor(key),
                ),
            ));
        }
    }
    for key in bindings.vfx.keys() {
        if !used.vfx.contains(key) {
            out.push((
                path.to_path_buf(),
                diag(
                    "W-BINDING-UNUSED",
                    format!("vfx binding `{key}` is unused"),
                    anchor(key),
                ),
            ));
        }
    }
    let _ = text;
}

fn files_check(
    root: &Path,
    b: &Bindings,
    path: &Path,
    text: &str,
    anchor: &impl Fn(&str) -> Span,
    out: &mut Vec<(PathBuf, Diagnostic)>,
) {
    let base = path.parent().unwrap_or(root).join(&b.assets_base);
    let mut files = Vec::new();
    files.extend(b.assets.values());
    files.extend(b.backgrounds.values().map(|v| &v.image));
    for v in b.backgrounds.values() {
        files.extend(v.times.values());
    }
    for c in b.characters.values() {
        files.push(&c.sprite.default);
        files.extend(c.sprite.emotions.values());
        for s in c.costumes.values() {
            files.push(&s.default);
            files.extend(s.emotions.values());
        }
    }
    files.extend(b.music.moods.values());
    files.extend(b.sfx.values());
    files.extend(b.sequences.values().map(|v| &v.video));
    if let Some(title) = &b.ui.title {
        for reference in [&title.background, &title.music].into_iter().flatten() {
            if !b.assets.contains_key(reference) {
                files.push(reference);
            }
        }
    }
    if let Some(ended) = &b.ui.ended {
        for screen in ended.screens.values() {
            if let Some(background) = &screen.background {
                if !b.assets.contains_key(background) {
                    files.push(background);
                }
            }
        }
    }
    for file in files {
        if !base.join(file).is_file() {
            out.push((
                path.to_path_buf(),
                diag(
                    "E-BINDING-FILE",
                    format!(
                        "binding file `{file}` does not exist relative to assetsBase `{}`",
                        b.assets_base
                    ),
                    anchor(file),
                ),
            ));
        }
    }
    let _ = text;
}

fn check_flow(
    b: &Bindings,
    occasions: &BTreeMap<String, lute_manifest::schema::OccasionDecl>,
    kinds: &BTreeMap<String, EntityKindDecl>,
    path: &Path,
    anchor: &impl Fn(&str) -> Span,
    out: &mut Vec<(PathBuf, Diagnostic)>,
) {
    if let Some(flow) = &b.flow.new_game {
        flow_ref(
            &flow.occasion,
            flow.target.as_deref(),
            occasions,
            kinds,
            path,
            anchor,
            out,
        );
    }
    if let Some(Idle::Menu { menu }) = &b.flow.idle {
        for item in menu {
            flow_ref(
                &item.occasion,
                item.target.as_deref(),
                occasions,
                kinds,
                path,
                anchor,
                out,
            );
        }
    }
    if let Some(Idle::Raise { raise }) = &b.flow.idle {
        flow_ref(
            &raise.occasion,
            raise.target.as_deref(),
            occasions,
            kinds,
            path,
            anchor,
            out,
        );
    }
}
/// A `flow` occasion must be declared, and its `target` (0.47.1 §2) is the
/// full occasion target `raiseOccasion` takes (`place.square`), checked by
/// the rule beat targets and play step targets share
/// ([`lute_check::occasion_target_ok`]). As in plays, a target on an occasion
/// raised for none is refused.
fn flow_ref(
    occasion: &str,
    target: Option<&str>,
    occasions: &BTreeMap<String, lute_manifest::schema::OccasionDecl>,
    kinds: &BTreeMap<String, EntityKindDecl>,
    path: &Path,
    anchor: &impl Fn(&str) -> Span,
    out: &mut Vec<(PathBuf, Diagnostic)>,
) {
    let Some(decl) = occasions.get(occasion) else {
        out.push((
            path.to_path_buf(),
            diag(
                "E-BINDING-KEY",
                format!(
                    "flow occasion `{occasion}` is not declared{}",
                    suggest(occasion, occasions.keys())
                ),
                anchor(occasion),
            ),
        ));
        return;
    };
    let Some(target) = target else {
        return;
    };
    let refused = if decl.target.takes_target() {
        lute_check::occasion_target_ok(decl, target, kinds)
            .err()
            .map(|e| e.to_string())
    } else {
        Some(format!(
            "occasion `{occasion}` is not declared `target: true`, so it cannot be raised for \
             `{target}`"
        ))
    };
    if let Some(reason) = refused {
        out.push((
            path.to_path_buf(),
            diag(
                "E-BINDING-KEY",
                format!("flow target `{target}`: {reason}"),
                anchor(target),
            ),
        ));
    }
}

fn check_domain_map<T>(
    map: &BTreeMap<String, T>,
    domain: &str,
    members: Option<&BTreeSet<String>>,
    anchor: &impl Fn(&str) -> Span,
    out: &mut Vec<(PathBuf, Diagnostic)>,
) {
    check_domain_keys(map, domain, members, anchor, out);
    if let Some(members) = members {
        for member in members {
            if !map.contains_key(member) {
                out.push((
                    PathBuf::new(),
                    diag(
                        "W-BINDING-MISSING",
                        format!("declared {domain} member `{member}` has no binding"),
                        anchor(member),
                    ),
                ));
            }
        }
    }
}
fn check_domain_keys<T>(
    map: &BTreeMap<String, T>,
    domain: &str,
    members: Option<&BTreeSet<String>>,
    anchor: &impl Fn(&str) -> Span,
    out: &mut Vec<(PathBuf, Diagnostic)>,
) {
    if let Some(members) = members {
        for key in map.keys() {
            if !members.contains(key) {
                out.push((
                    PathBuf::new(),
                    diag(
                        "E-BINDING-KEY",
                        unknown_key(domain, key, members),
                        anchor(key),
                    ),
                ));
            }
        }
    }
}
fn unknown_key(kind: &str, key: &str, members: &BTreeSet<String>) -> String {
    format!(
        "{kind} binding key `{key}` is not declared{}",
        suggest(key, members.iter())
    )
}
fn suggest<'a>(key: &str, values: impl Iterator<Item = &'a String>) -> String {
    let values: Vec<&str> = values.map(String::as_str).collect();
    lute_manifest::suggest::nearest(key, values, 2)
        .map_or_else(String::new, |near| format!("; did you mean `{near}`?"))
}

fn effect_shape_error(text: &str) -> Option<String> {
    let value = yaml_serde::from_str::<yaml_serde::Value>(text).ok()?;
    for section in ["actions", "transitions", "cameraMove", "vfx"] {
        let Some(map) = value.get(section).and_then(yaml_serde::Value::as_mapping) else {
            continue;
        };
        for (name, item) in map {
            let Some(item) = item.as_mapping() else {
                continue;
            };
            let effect = item.get("effect").and_then(yaml_serde::Value::as_str)?;
            let custom = effect == "custom";
            if custom && section != "vfx" {
                return Some(format!(
                    "player effect `custom` is admitted only under `vfx`, not on {section} binding `{name:?}`"
                ));
            }
            if !custom && !known_effect(effect) {
                return Some(format!(
                    "unknown player effect `{effect}` on binding `{name:?}`"
                ));
            }
            let allowed: &[&str] = if custom {
                &["name", "duration"]
            } else {
                effect_params(effect)
            };
            for key in item.keys().filter_map(yaml_serde::Value::as_str) {
                if key != "effect" && !allowed.contains(&key) {
                    return Some(format!(
                        "effect `{effect}` does not accept parameter `{key}` on binding `{name:?}`"
                    ));
                }
            }
        }
    }
    None
}
fn known_effect(effect: &str) -> bool {
    matches!(
        effect,
        "fade"
            | "dissolve"
            | "wipeLeft"
            | "wipeRight"
            | "wipeUp"
            | "wipeDown"
            | "slideLeft"
            | "slideRight"
            | "cut"
            | "fadeIn"
            | "fadeOut"
            | "slideIn"
            | "slideOut"
            | "hop"
            | "shake"
            | "none"
            | "zoom"
            | "pan"
            | "flash"
            | "blur"
            | "tint"
    )
}
fn effect_params(effect: &str) -> &'static [&'static str] {
    match effect {
        "fade" | "dissolve" | "wipeLeft" | "wipeRight" | "wipeUp" | "wipeDown" | "slideLeft"
        | "slideRight" | "fadeIn" | "fadeOut" | "slideIn" | "slideOut" | "hop" => &["duration"],
        "shake" => &["duration", "strength"],
        "zoom" => &["duration", "scale"],
        "pan" => &["duration", "x", "y"],
        "flash" => &["duration", "color"],
        "blur" => &["duration", "strength"],
        "tint" => &["duration", "color"],
        "cut" | "none" => &[],
        _ => &["duration"],
    }
}
fn diag(code: &str, message: String, span: Span) -> Diagnostic {
    Diagnostic {
        code: code.to_string(),
        severity: if code.starts_with('W') {
            Severity::Warning
        } else {
            Severity::Error
        },
        message,
        span,
        layer: Layer::Staging,
        evidence: None,
        fixits: Vec::new(),
        provenance: None,
        covered: Vec::new(),
        related: Vec::new(),
    }
}
fn locate(text: &str, needle: &str) -> Span {
    let at = text.find(needle).unwrap_or(0);
    Span::from_bytes(
        &TextIndex::new(text),
        at,
        at.saturating_add(needle.len()).min(text.len()),
    )
}
fn line_offset(text: &str, line: usize, column: usize) -> usize {
    text.split_inclusive('\n')
        .take(line.saturating_sub(1))
        .map(str::len)
        .sum::<usize>()
        + column.saturating_sub(1)
}

#[cfg(test)]
mod tests {
    #[test]
    fn effect_validation_distinguishes_unknown_effect_and_parameter() {
        assert!(
            super::effect_shape_error("actions:\n  hop: {effect: hop, strength: 2}\n").is_some()
        );
        assert!(super::effect_shape_error("actions:\n  hop: {effect: teleport}\n").is_some());
    }

    #[test]
    fn custom_effect_is_admitted_only_under_vfx() {
        assert_eq!(
            super::effect_shape_error(
                "vfx:\n  lanterns: {effect: custom}\n  tideRise: {effect: custom, name: tide-rise, duration: 2}\n"
            ),
            None
        );
        for section in ["actions", "transitions", "cameraMove"] {
            let message =
                super::effect_shape_error(&format!("{section}:\n  x: {{effect: custom}}\n"))
                    .expect("custom outside vfx is rejected");
            assert!(message.contains("only under `vfx`"), "{message}");
        }
        let message = super::effect_shape_error("vfx:\n  x: {effect: custom, color: red}\n")
            .expect("custom keeps a closed parameter set");
        assert!(
            message.contains("does not accept parameter `color`"),
            "{message}"
        );
    }
}
