//! B3 — `{{…}}` interpolation referent validation (dsl §7.6). An interpolation
//! is a state READ: a `Path` gets the SAME cel-layer + definite-assignment
//! treatment as a `<when>` guard / `::set` RHS read (`E-UNDECLARED` /
//! `E-MAYBE-UNSET`), a `Ref` resolves against `defs:` (`E-UNDECLARED-REF`) and
//! must produce a renderable type (number/bool/enum → else `E-REF-TYPE`), and the
//! reserved `userName` token is always ok. Fed through the assembled `check()`
//! over inline `state:`/`defs:` frontmatter (mirrors `ref_type.rs`'s harness).
use lute_check::{CheckInput, Mode, SchemaImports, check};
use lute_manifest::provider::ProviderSet;

const HDR: &str = "---\nkind: scene\ncharacter: x\nseason: 1\nepisode: 1\n";

fn codes(text: &str) -> Vec<String> {
    let input = CheckInput::new(
        text.to_string(),
        "interp".into(),
        Mode::Author,
        lute_check::InputSources::from_parts(
            lute_manifest::core::load_core_snapshot(),
            ProviderSet::default(),
            SchemaImports::default(),
            Default::default(),
            Default::default(),
        ),
    );
    check(&input)
        .diagnostics
        .into_iter()
        .map(|d| d.code)
        .collect()
}

// `{{run.ghost}}` — `run.ghost` is not a declared state path ⇒ E-UNDECLARED
// (the cel-layer read-check owns undeclared reads, not E-MAYBE-UNSET).
#[test]
fn interp_undeclared_path() {
    let t = format!(
        "{HDR}state:\n  app.lang: {{ type: string, default: en }}\n---\n## Shot 1.\n\
         @marina: I sense a {{{{run.ghost}}}}\n"
    );
    let c = codes(&t);
    assert!(c.contains(&"E-UNDECLARED".to_string()), "got {c:?}");
}

// `{{run.x}}` — declared (number, no default), no dominating `::set`, no guard ⇒
// E-MAYBE-UNSET (definite-assignment), NOT E-UNDECLARED (it IS declared).
#[test]
fn interp_maybe_unset_path() {
    let t = format!(
        "{HDR}state:\n  run.x: {{ type: int }}\n---\n## Shot 1.\n\
         @marina: you have {{{{run.x}}}}\n"
    );
    let c = codes(&t);
    assert!(c.contains(&"E-MAYBE-UNSET".to_string()), "got {c:?}");
    assert!(
        !c.contains(&"E-UNDECLARED".to_string()),
        "declared ⇒ no E-UNDECLARED; got {c:?}"
    );
}

// `{{@nope}}` — `@nope` is not a declared `defs:` entry ⇒ E-UNDECLARED-REF.
#[test]
fn interp_undeclared_ref() {
    let t = format!(
        "{HDR}state:\n  app.lang: {{ type: string, default: en }}\n---\n## Shot 1.\n\
         @marina: {{{{@nope}}}}\n"
    );
    let c = codes(&t);
    assert!(c.contains(&"E-UNDECLARED-REF".to_string()), "got {c:?}");
}

// `{{userName}}` — the reserved token always renders ⇒ no interp diagnostic.
#[test]
fn interp_username_ok() {
    let t = format!("{HDR}---\n## Shot 1.\n@marina: hello {{{{userName}}}}\n");
    let c = codes(&t);
    for code in [
        "E-UNDECLARED",
        "E-MAYBE-UNSET",
        "E-UNDECLARED-REF",
        "E-REF-TYPE",
    ] {
        assert!(
            !c.contains(&code.to_string()),
            "{code} unexpected; got {c:?}"
        );
    }
}

// `{{app.lang}}` — declared with a default ⇒ definitely assigned ⇒ no diagnostic.
#[test]
fn interp_declared_path_ok() {
    let t = format!(
        "{HDR}state:\n  app.lang: {{ type: string, default: en }}\n---\n## Shot 1.\n\
         @marina: language is {{{{app.lang}}}}\n"
    );
    let c = codes(&t);
    for code in [
        "E-UNDECLARED",
        "E-MAYBE-UNSET",
        "E-UNDECLARED-REF",
        "E-REF-TYPE",
    ] {
        assert!(
            !c.contains(&code.to_string()),
            "{code} unexpected; got {c:?}"
        );
    }
}

// §7.6 rendering: an interpolated `@ref` MUST resolve to a renderable type
// (number/bool/enum). A `str` def is not renderable ⇒ E-REF-TYPE.
#[test]
fn interp_ref_nonrenderable_type() {
    let t = format!(
        "{HDR}defs:\n  greeting: {{ type: string, cel: \"'hi'\" }}\n---\n## Shot 1.\n\
         @marina: {{{{@greeting}}}}\n"
    );
    let c = codes(&t);
    assert!(
        c.contains(&"E-REF-TYPE".to_string()),
        "str def in interp must flag E-REF-TYPE; got {c:?}"
    );
}

// A renderable `@ref` (number) interpolates cleanly ⇒ no ref diagnostic.
#[test]
fn interp_ref_renderable_ok() {
    let t = format!(
        "{HDR}defs:\n  coins: {{ type: int, cel: \"1\" }}\n---\n## Shot 1.\n\
         @marina: you have {{{{@coins}}}} coins\n"
    );
    let c = codes(&t);
    for code in [
        "E-UNDECLARED-REF",
        "E-REF-TYPE",
        "E-MAYBE-UNSET",
        "E-UNDECLARED",
    ] {
        assert!(
            !c.contains(&code.to_string()),
            "{code} unexpected; got {c:?}"
        );
    }
}

// `$` (the match subject) is legal ONLY in a `<when test>` (dsl §8.2), never in a
// content interpolation — even one nested inside a `<match>` arm (§7.6 admits only
// Path/Ref/userName). The parser classifies `{{$}}` as a `Path` raw `"$"`; it must
// still be rejected regardless of the enclosing arm scope ⇒ E-DOLLAR-OUTSIDE-MATCH.
#[test]
fn interp_dollar_in_match_arm_rejected() {
    let t = format!(
        "{HDR}state:\n  scene.n: {{ type: int, default: 0 }}\n---\n## Shot 1.\n\
         <match subject=\"scene.n\">\n\
         <when test=\"scene.n > 0\">\n@marina: value {{{{$}}}}\n</when>\n\
         <otherwise>\n@marina: none\n</otherwise>\n\
         </match>\n"
    );
    let c = codes(&t);
    assert!(
        c.contains(&"E-DOLLAR-OUTSIDE-MATCH".to_string()),
        "`$` in a content interpolation is out of match scope (dsl §8.2); got {c:?}"
    );
}

// --- Fix 2: §7.6 interpolation grammar — arbitrary CEL is rejected ---

// `{{run.coins + 1}}` is profile-VALID CEL but an illegal interpolation: `{{…}}`
// admits only a bare state path, a def `@ref`/`@ref(args)`, or `userName`. The
// grammar gate must reject the compound ⇒ E-CEL-PROFILE.
#[test]
fn interp_arbitrary_cel_rejected() {
    let t = format!(
        "{HDR}state:\n  run.coins: {{ type: int, default: 0 }}\n---\n## Shot 1.\n\
         @marina: you have {{{{run.coins + 1}}}} coins\n"
    );
    let c = codes(&t);
    assert!(
        c.contains(&"E-CEL-PROFILE".to_string()),
        "arbitrary CEL in interp must flag E-CEL-PROFILE; got {c:?}"
    );
}

// The three legal interp forms — bare path, bare `@ref`, `@fn(args)` ref, and
// `userName` — never trip the grammar gate.
#[test]
fn interp_legal_forms_no_grammar_error() {
    let t = format!(
        "{HDR}state:\n  run.coins: {{ type: int, default: 0 }}  \
         scene.affect.marina: {{ type: int, default: 0 }}\n\
         defs:\n  fond: {{ type: bool, cel: \"scene.affect.marina >= 1\" }}  \
         atLeast: {{ type: bool, params: {{ n: int }}, cel: \"run.coins >= 1\" }}\n---\n## Shot 1.\n\
         @marina: {{{{run.coins}}}} {{{{@fond}}}} {{{{@atLeast(1)}}}} {{{{userName}}}}\n"
    );
    let c = codes(&t);
    assert!(
        !c.contains(&"E-CEL-PROFILE".to_string()),
        "legal interp forms must not flag E-CEL-PROFILE; got {c:?}"
    );
}

// --- Fix 3: §7.6 choice-label interpolations are validated (branch AND hub) ---

// A branch `<choice text="{{run.ghost}}">` — `run.ghost` is undeclared ⇒
// E-UNDECLARED (labels bypassed this before).
#[test]
fn choice_label_interp_branch_undeclared_path() {
    let t = format!(
        "{HDR}state:\n  run.helped: {{ type: bool }}\n---\n## Shot 1.\n\
         <branch id=\"b\">\n\
         <choice id=\"c\" text=\"{{{{run.ghost}}}}\">\n@marina: hi\n</choice>\n\
         </branch>\n"
    );
    let c = codes(&t);
    assert!(
        c.contains(&"E-UNDECLARED".to_string()),
        "branch label undeclared path must flag E-UNDECLARED; got {c:?}"
    );
}

// A hub `<choice text="{{@nope}}">` — `@nope` is not a declared def ⇒
// E-UNDECLARED-REF.
#[test]
fn choice_label_interp_hub_undeclared_ref() {
    let t = format!(
        "{HDR}---\n## Shot 1.\n\
         <hub id=\"h\">\n\
         <choice id=\"c\" text=\"{{{{@nope}}}}\" exit>\n@marina: hi\n</choice>\n\
         </hub>\n"
    );
    let c = codes(&t);
    assert!(
        c.contains(&"E-UNDECLARED-REF".to_string()),
        "hub label undeclared ref must flag E-UNDECLARED-REF; got {c:?}"
    );
}

// A branch label reading a declared-but-maybe-unset path (`run.x`, no default, no
// dominating write/guard) ⇒ E-MAYBE-UNSET (definite-assignment reaches labels).
#[test]
fn choice_label_interp_branch_maybe_unset() {
    let t = format!(
        "{HDR}state:\n  run.x: {{ type: int }}\n---\n## Shot 1.\n\
         <branch id=\"b\">\n\
         <choice id=\"c\" text=\"{{{{run.x}}}}\">\n@marina: hi\n</choice>\n\
         </branch>\n"
    );
    let c = codes(&t);
    assert!(
        c.contains(&"E-MAYBE-UNSET".to_string()),
        "branch label maybe-unset path must flag E-MAYBE-UNSET; got {c:?}"
    );
}

// `label="{{userName}}"` — the reserved token always renders ⇒ no interp
// diagnostic on the label.
#[test]
fn choice_label_interp_username_clean() {
    let t = format!(
        "{HDR}---\n## Shot 1.\n\
         <branch id=\"b\">\n\
         <choice id=\"c\" text=\"{{{{userName}}}}\">\n@marina: hi\n</choice>\n\
         </branch>\n"
    );
    let c = codes(&t);
    for code in [
        "E-UNDECLARED",
        "E-UNDECLARED-REF",
        "E-CEL-PROFILE",
        "E-MAYBE-UNSET",
    ] {
        assert!(
            !c.contains(&code.to_string()),
            "{code} unexpected on userName label; got {c:?}"
        );
    }
}

// --- dsl 0.24.0 §4: the `:ordinal` format hint ---

const ORDINAL_STATE: &str = "state:\n  user.deaths: { type: int, default: 0 }\n  \
     run.name: { type: string, default: x }\n  \
     run.mood: { type: { enum: [calm, tense] }, default: calm }\n\
defs:\n  next: { type: int, cel: \"user.deaths + 1\" }\n  \
  alive: { type: bool, cel: \"user.deaths == 0\" }\n  \
  title: { type: string, cel: \"'x'\" }\n";

fn ordinal_codes(text: &str) -> Vec<String> {
    codes(&format!(
        "{HDR}{ORDINAL_STATE}---\n## Shot 1.\n@marina: {text}\n"
    ))
}

fn ordinal_diags(text: &str) -> Vec<lute_core_span::Diagnostic> {
    let input = CheckInput::new(
        format!("{HDR}{ORDINAL_STATE}---\n## Shot 1.\n@marina: {text}\n"),
        "interp".into(),
        Mode::Author,
        lute_check::InputSources::from_parts(
            lute_manifest::core::load_core_snapshot(),
            ProviderSet::default(),
            SchemaImports::default(),
            Default::default(),
            Default::default(),
        ),
    );
    check(&input).diagnostics
}

fn codes_of(ds: &[lute_core_span::Diagnostic]) -> Vec<&str> {
    ds.iter().map(|d| d.code.as_str()).collect()
}

/// A number path and a number def take the hint cleanly, in a line and in a
/// choice label.
#[test]
fn ordinal_on_a_number_is_clean() {
    let c = ordinal_codes("Your {{user.deaths:ordinal}} death, the {{ @next : ordinal }} soon.");
    assert!(c.is_empty(), "got {c:?}");
    let c = codes(&format!(
        "{HDR}{ORDINAL_STATE}---\n## Shot 1.\n<branch id=\"b\">\n\
         <choice id=\"c\" text=\"Try a {{{{@next:ordinal}}}} time\">\n@marina: hi\n</choice>\n\
         </branch>\n"
    ));
    assert!(c.is_empty(), "got {c:?}");
}

/// A hint that is not one of the language's is the interpolation-grammar
/// code, naming the hints and the nearest one.
#[test]
fn an_unknown_hint_is_rejected() {
    let ds = ordinal_diags("{{user.deaths:cardinalword}}");
    assert_eq!(codes_of(&ds), ["E-CEL-PROFILE"], "{ds:?}");
    let m = &ds[0].message;
    assert!(m.contains("did you mean `cardinalWord`?"), "{m}");
    assert!(
        m.contains("`:capitalize`, `:start` and `:indefinite` format text"),
        "{m}"
    );
    assert!(!m.contains("dsl "), "{m}");
}

/// `plural` forms are bare text split on `|`: quoted forms (the quotes would
/// print) and a `,` separator each get `E-PLURAL-FORM` naming the rewrite; a
/// missing form too.
#[test]
fn plural_forms_are_bare_and_pipe_separated() {
    let ds =
        ordinal_diags("{{user.deaths:plural(\"One careful morning\"|\"# careful mornings\")}}");
    assert_eq!(codes_of(&ds), ["E-PLURAL-FORM"], "{ds:?}");
    assert!(
        ds[0].message.contains("bare text")
            && ds[0]
                .message
                .contains("`{{user.deaths:plural(One careful morning|# careful mornings)}}`"),
        "{}",
        ds[0].message
    );
    let ds = ordinal_diags("{{user.deaths:plural(coin,coins)}}");
    assert_eq!(codes_of(&ds), ["E-PLURAL-FORM"], "{ds:?}");
    assert!(
        ds[0].message.contains("with `|`, not `,`")
            && ds[0]
                .message
                .contains("`{{user.deaths:plural(coin|coins)}}`"),
        "{}",
        ds[0].message
    );
    assert_eq!(ordinal_codes("{{user.deaths:plural}}"), ["E-PLURAL-FORM"]);
    assert_eq!(
        ordinal_codes("{{user.deaths:plural(coin|)}}"),
        ["E-PLURAL-FORM"]
    );
    let c = ordinal_codes(
        "{{user.deaths:plural(One wagon|#Word wagons)}}, {{user.deaths:plural(a, b|c)}}",
    );
    assert!(c.is_empty(), "got {c:?}");
}

/// `cardinalWord` is a number hint like `ordinalWord`; `capitalize`,
/// `start` and `indefinite` format text — a string or enum path, a def of
/// an enum, `userName` — and are refused on a number or a bool.
#[test]
fn cardinal_word_and_text_hints() {
    let c = ordinal_codes(
        "{{user.deaths:cardinalWord}} {{@next:cardinalWord}} {{run.name:capitalize}} \
         {{run.mood:start}} {{run.name:indefinite}} {{userName:capitalize}}",
    );
    assert!(c.is_empty(), "got {c:?}");
    assert_eq!(ordinal_codes("{{run.name:cardinalWord}}"), ["E-REF-TYPE"]);
    for text in [
        "{{user.deaths:capitalize}}",
        "{{@alive:start}}",
        "{{@next:indefinite}}",
    ] {
        assert_eq!(ordinal_codes(text), ["E-REF-TYPE"], "{text}");
    }
    assert_eq!(
        ordinal_codes("{{run.name:capitalize(x)}}"),
        ["E-CEL-PROFILE"]
    );
}

/// `ordinal` formats a number: a string / enum path, a bool def and the
/// reserved `userName` are `E-REF-TYPE`, once each.
#[test]
fn ordinal_on_a_non_number_is_a_type_error() {
    for text in [
        "{{run.name:ordinal}}",
        "{{run.mood:ordinal}}",
        "{{@alive:ordinal}}",
        "{{userName:ordinal}}",
        // Already non-renderable: still one diagnostic, not two.
        "{{@title:ordinal}}",
    ] {
        let c = ordinal_codes(text);
        assert_eq!(c, ["E-REF-TYPE"], "{text}: got {c:?}");
    }
}

/// dsl 0.25.0 §8: `ordinalWord` is accepted wherever `ordinal` is, and
/// refused on a non-number the same way.
#[test]
fn ordinal_word_is_a_second_number_hint() {
    let c = ordinal_codes("The {{user.deaths:ordinalWord}} time, the {{ @next : ordinalWord }}.");
    assert!(c.is_empty(), "got {c:?}");
    let c = codes(&format!(
        "{HDR}{ORDINAL_STATE}---\n## Shot 1.\n<branch id=\"b\">\n\
         <choice id=\"c\" text=\"Try a {{{{@next:ordinalWord}}}} time\">\n@marina: hi\n</choice>\n\
         </branch>\n"
    ));
    assert!(c.is_empty(), "got {c:?}");
    for text in ["{{run.name:ordinalWord}}", "{{userName:ordinalWord}}"] {
        assert_eq!(ordinal_codes(text), ["E-REF-TYPE"], "{text}");
    }
    assert_eq!(
        ordinal_codes("{{user.deaths:ordinalword}}"),
        ["E-CEL-PROFILE"]
    );
}
