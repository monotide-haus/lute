//! Real `<hub>` checking semantics (dsl §7.3.2, §11.1.3).
//!
//! A `<hub id>` is a revisit conversation. Its static contract:
//! - `E-HUB-NO-EXIT` unless it has an unguarded `exit` choice OR every choice is
//!   `once` (so the eligible set provably empties → auto-exit).
//! - hub ids share the per-episode uniqueness domain with `<branch>` ids
//!   (`E-DUP-BRANCH`); choice ids are unique within a hub (`E-CHOICE-DUP`).
//! - it implicitly declares `scene.choices.<hubId>` (enum of choice ids ∪
//!   `unset`) and, per choice, `scene.visited.<hubId>.<choiceId>: bool`
//!   (default `false`) — both readable in a later `<match>`/`<when>`.
//!
//! Replaces the transitional `E-HUB-UNSUPPORTED` gate (Plan A Task 8).
use lute_check::{CheckInput, CheckResult, Mode, SchemaImports, check};
use lute_manifest::provider::ProviderSet;

fn run(text: &str) -> CheckResult {
    let input = CheckInput::new(
        text.to_string(),
        "hub".into(),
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
}

fn codes(text: &str) -> Vec<String> {
    run(text).diagnostics.into_iter().map(|d| d.code).collect()
}

const FM: &str = "---\nkind: scene\ncharacter: x\nseason: 1\nepisode: 1\n---\n";
const FM_FLAG: &str = "---\nkind: scene\ncharacter: x\nseason: 1\nepisode: 1\nstate:\n  scene.flag: { type: bool, default: false }\n---\n";

// (a) A hub with only sticky (`once`) / guarded (`when`) choices — no unguarded
// exit and not every choice `once` — cannot provably terminate: E-HUB-NO-EXIT.
#[test]
fn hub_no_exit_rejected() {
    let out = codes(&format!(
        "{FM_FLAG}## Shot 1.\n<hub id=\"h\">\n\
         <choice id=\"a\" text=\"A\" once>\n@narrator: a.\n</choice>\n\
         <choice id=\"b\" text=\"B\" when=\"scene.flag\">\n@narrator: b.\n</choice>\n</hub>\n",
    ));
    assert!(
        out.contains(&"E-HUB-NO-EXIT".to_string()),
        "a hub with no unguarded exit and not all-`once` must yield E-HUB-NO-EXIT; got {out:?}",
    );
}

// (a') A choice named `exit` that lacks the flag is the likely intent: the
// verdict points at that choice and names the fix.
#[test]
fn hub_choice_named_exit_without_the_flag_is_pointed_at() {
    let text = format!(
        "{FM}## Shot 1.\n<hub id=\"h\">\n\
         <choice id=\"read\" text=\"Read\">\n@narrator: a.\n</choice>\n\
         <choice id=\"exit\" text=\"Leave\">\n@narrator: bye.\n</choice>\n</hub>\n",
    );
    let ds: Vec<_> = run(&text)
        .diagnostics
        .into_iter()
        .filter(|d| d.code == "E-HUB-NO-EXIT")
        .collect();
    assert_eq!(ds.len(), 1, "{ds:?}");
    assert!(
        text[ds[0].span.byte_start..].starts_with("<choice id=\"exit\""),
        "{ds:?}"
    );
    assert!(
        ds[0]
            .message
            .contains("`<choice id=\"exit\" text=\"Leave\" exit>`"),
        "{}",
        ds[0].message
    );
}

// (b) A single unguarded `<choice … exit>` satisfies the exit obligation.
#[test]
fn hub_unguarded_exit_ok() {
    let out = codes(&format!(
        "{FM}## Shot 1.\n<hub id=\"h\">\n\
         <choice id=\"a\" text=\"A\" once>\n@narrator: a.\n</choice>\n\
         <choice id=\"leave\" text=\"Leave\" exit>\n@narrator: bye.\n</choice>\n</hub>\n",
    ));
    assert!(
        !out.contains(&"E-HUB-NO-EXIT".to_string()),
        "an unguarded `exit` choice must satisfy the exit obligation; got {out:?}",
    );
}

// (c) Every choice `once` → the eligible set provably empties (auto-exit), so no
// E-HUB-NO-EXIT even without an `exit` choice; the doc checks clean.
#[test]
fn hub_all_once_ok() {
    let text = format!(
        "{FM}## Shot 1.\n<hub id=\"h\">\n\
         <choice id=\"a\" text=\"A\" once>\n@narrator: a.\n</choice>\n\
         <choice id=\"b\" text=\"B\" once>\n@narrator: b.\n</choice>\n</hub>\n",
    );
    let res = run(&text);
    assert!(
        res.ok,
        "an all-`once` hub must check clean; got {:?}",
        res.diagnostics
    );
}

// (d) The implicit recording decls are folded: a later `<match subject="scene.choices.h">`
// (enum of choice ids ∪ `unset`) and `<match subject="scene.visited.h.a">` (bool,
// default false) type-check exhaustively — proving both namespaces were declared.
#[test]
fn hub_records_choices_and_visited() {
    let text = format!(
        "{FM}## Shot 1.\n<hub id=\"h\">\n\
         <choice id=\"a\" text=\"A\" once>\n@narrator: a.\n</choice>\n\
         <choice id=\"leave\" text=\"Leave\" exit>\n@narrator: bye.\n</choice>\n</hub>\n\
         <match subject=\"scene.choices.h\">\n\
         <when is=\"a\">\n@narrator: pa.\n</when>\n\
         <when is=\"leave\">\n@narrator: pl.\n</when>\n\
         <when is=\"unset\">\n@narrator: pu.\n</when>\n</match>\n\
         <match subject=\"scene.visited.h.a\">\n\
         <when is=\"true\">\n@narrator: yes.\n</when>\n\
         <when is=\"false\">\n@narrator: no.\n</when>\n</match>\n",
    );
    let res = run(&text);
    let out: Vec<String> = res.diagnostics.iter().map(|d| d.code.clone()).collect();
    assert!(
        !out.contains(&"E-NONEXHAUSTIVE".to_string()),
        "scene.choices.<hub>/scene.visited.<hub>.<choice> must be folded as finite domains so \
         the matches are exhaustive; got {out:?}",
    );
    assert!(
        res.ok,
        "the recording matches must check clean; got {out:?}"
    );
}

// (e) Hub ids and branch ids share one per-episode uniqueness domain: a hub id
// colliding with an earlier branch id is E-DUP-BRANCH.
#[test]
fn hub_dup_id_with_branch() {
    let out = codes(&format!(
        "{FM}## Shot 1.\n<branch id=\"dup\">\n\
         <choice id=\"x\" text=\"X\">\n@narrator: x.\n</choice>\n</branch>\n\
         <hub id=\"dup\">\n\
         <choice id=\"a\" text=\"A\" exit>\n@narrator: a.\n</choice>\n</hub>\n",
    ));
    assert!(
        out.contains(&"E-DUP-BRANCH".to_string()),
        "a hub id colliding with a branch id (shared domain) must yield E-DUP-BRANCH; got {out:?}",
    );
}

// (f) Choice ids are unique within a hub: a repeat is E-CHOICE-DUP.
#[test]
fn hub_dup_choice_id() {
    let out = codes(&format!(
        "{FM}## Shot 1.\n<hub id=\"h\">\n\
         <choice id=\"a\" text=\"A\" exit>\n@narrator: a1.\n</choice>\n\
         <choice id=\"a\" text=\"A2\">\n@narrator: a2.\n</choice>\n</hub>\n",
    ));
    assert!(
        out.contains(&"E-CHOICE-DUP".to_string()),
        "a repeated `<choice id>` within a hub must yield E-CHOICE-DUP; got {out:?}",
    );
}

// (g) A full valid hub document passes clean — no residual `E-HUB-UNSUPPORTED`
// gate (the transitional const is removed by Plan B).
#[test]
fn hub_passes_clean_check_end_to_end() {
    let text = format!(
        "{FM}## Shot 1.\n<hub id=\"chatWithMarina\">\n\
         <choice id=\"askCoffee\" text=\"Ask about the coffee\" once>\n\
         @narrator: House blend. Bold, like the clientele.\n</choice>\n\
         <choice id=\"leave\" text=\"Head out\" exit>\n@narrator: I'd better get moving.\n</choice>\n</hub>\n",
    );
    let res = run(&text);
    let out: Vec<String> = res.diagnostics.iter().map(|d| d.code.clone()).collect();
    assert!(
        !out.contains(&"E-HUB-UNSUPPORTED".to_string()),
        "the transitional hub gate must be gone; got {out:?}",
    );
    assert!(
        res.ok,
        "a valid hub document must check ok=true; got {out:?}"
    );
}

// Regression (Task-8 review fix): defassign still walks each hub choice's `when`
// guard. A maybe-unset DECLARED read inside a guard must flag E-MAYBE-UNSET —
// it must not escape definite-assignment (mirroring `walk_branch`).
#[test]
fn hub_choice_when_guard_is_checked_by_defassign() {
    let out = codes(
        "---\nkind: scene\ncharacter: x\nseason: 1\nepisode: 1\nstate:\n  scene.n: { type: int }\n---\n## Shot 1.\n\
         <hub id=\"h\">\n<choice id=\"a\" text=\"A\" when=\"scene.n > 0\">\n@narrator: hi.\n</choice>\n\
         <choice id=\"leave\" text=\"Leave\" exit>\n@narrator: bye.\n</choice>\n</hub>\n",
    );
    assert!(
        out.contains(&"E-MAYBE-UNSET".to_string()),
        "a hub choice `when` reading a declared no-default path must flag E-MAYBE-UNSET \
         (guard must not escape defassign); got {out:?}",
    );
}

const HUB_PROMPT_BODY: &str = "<choice id=\"a\" text=\"A\" once>\n@narrator: a.\n</choice>\n\
     <choice id=\"leave\" text=\"Leave\" exit>\n@narrator: bye.\n</choice>\n</hub>\n";

// dsl 0.23.0 §4: `<hub prompt>` is a permitted attribute — a hub carrying one
// checks clean (it was `E-UNKNOWN-ATTR` before 0.23.0).
#[test]
fn hub_prompt_checks_clean() {
    let res = run(&format!(
        "{FM}## Shot 1.\n<hub id=\"look\" prompt=\"Where do you look?\">\n{HUB_PROMPT_BODY}"
    ));
    let out: Vec<String> = res.diagnostics.iter().map(|d| d.code.clone()).collect();
    assert!(out.is_empty(), "{out:?}");
    assert!(res.ok);
}

// An empty/whitespace `<hub prompt>` is the same fault as an empty
// `<branch prompt>`: `E-BRANCH-PROMPT`, anchored at the attribute, with a
// message naming `<hub prompt>`.
#[test]
fn hub_empty_prompt_is_branch_prompt_error() {
    for bad in ["", "   "] {
        let t = format!("{FM}## Shot 1.\n<hub id=\"look\" prompt=\"{bad}\">\n{HUB_PROMPT_BODY}");
        let diags = run(&t).diagnostics;
        let codes: Vec<&str> = diags.iter().map(|d| d.code.as_str()).collect();
        assert_eq!(codes, vec!["E-BRANCH-PROMPT"], "{bad:?}");
        let d = &diags[0];
        assert_eq!(
            &t[d.span.byte_start..d.span.byte_end],
            format!("prompt=\"{bad}\"")
        );
        assert!(d.message.contains("`<hub prompt>`"), "{}", d.message);
    }
}

// Admitting `prompt` does not reopen the hub's attribute set.
#[test]
fn hub_unknown_attr_still_rejected_beside_prompt() {
    let out = codes(&format!(
        "{FM}## Shot 1.\n<hub id=\"look\" prompt=\"Where?\" timeout=\"5\">\n{HUB_PROMPT_BODY}"
    ));
    assert_eq!(out, vec!["E-UNKNOWN-ATTR".to_string()]);
}

/// dsl 0.28.0 §5: a hub's revisit text.
fn lamp(back: &str) -> String {
    format!(
        "---\nkind: scene\ncharacter: x\nseason: 1\nepisode: 1\nstate:\n  scene.n: {{ type: int }}\n---\n\
         ## Shot 1.\n<hub id=\"lamp\">\n{back}\
         <choice id=\"ledger\" text=\"Read the ledger\">\n@narrator: smudged.\n</choice>\n\
         <choice id=\"leave\" text=\"Leave\" exit>\n@narrator: bye.\n</choice>\n</hub>\n"
    )
}

#[test]
fn hub_return_checks_clean() {
    let res = run(&lamp(
        "<return>\n@narrator: The lamp room again.\n</return>\n",
    ));
    assert!(res.ok, "{:?}", res.diagnostics);
    assert!(res.diagnostics.is_empty(), "{:?}", res.diagnostics);
}

// The `<return>` body is checked like an option body: a read of a no-default
// path there is E-MAYBE-UNSET, and an undeclared one is reported too.
#[test]
fn hub_return_body_is_checked() {
    let text = lamp("<return>\n@narrator: {{scene.n}} and {{scene.nope}}.\n</return>\n");
    let res = run(&text);
    let line = |code: &str| {
        res.diagnostics
            .iter()
            .filter(|d| d.code == code)
            .map(|d| d.span.line)
            .collect::<Vec<_>>()
    };
    assert_eq!(line("E-MAYBE-UNSET"), [12], "{:?}", res.diagnostics);
    assert!(!res.ok);
    assert!(
        res.diagnostics
            .iter()
            .any(|d| d.span.line == 12 && d.code != "E-MAYBE-UNSET"),
        "the undeclared `scene.nope` must be reported inside <return>: {:?}",
        res.diagnostics
    );
}

// A write that dominates the hub still proves a read in the `<return>` block.
#[test]
fn hub_return_read_proven_by_dominating_write() {
    let text = lamp("<return>\n@narrator: {{scene.n}}.\n</return>\n")
        .replace("## Shot 1.\n", "## Shot 1.\n::set{scene.n = 1}\n");
    let res = run(&text);
    assert!(res.ok, "{:?}", res.diagnostics);
}

// `<return>` takes no attributes; a `when=` names the remedy.
#[test]
fn hub_return_attr_rejected() {
    let res = run(&lamp(
        "<return when=\"scene.n > 0\">\n@narrator: again.\n</return>\n",
    ));
    let codes: Vec<&str> = res.diagnostics.iter().map(|d| d.code.as_str()).collect();
    assert_eq!(codes, ["E-UNKNOWN-ATTR"], "{:?}", res.diagnostics);
    assert!(
        res.diagnostics[0].message.contains("guard its lines"),
        "{}",
        res.diagnostics[0].message
    );
    // Any other attribute says it takes none (the list was empty and the
    // sentence dangled: "its attributes are ").
    let res = run(&lamp(
        "<return id=\"again\">\n@narrator: again.\n</return>\n",
    ));
    let m = &res.diagnostics[0].message;
    assert!(m.ends_with("it takes no attributes"), "{m}");
}

// Outside a hub, a second one, or inside an option body: an error naming
// where it belongs.
#[test]
fn hub_return_misplaced_is_an_error() {
    let outside = format!("{FM}## Shot 1.\n<return>\n@narrator: again.\n</return>\n");
    let second = lamp("<return>\n@narrator: a.\n</return>\n<return>\n@narrator: b.\n</return>\n");
    let nested = lamp("").replace(
        "@narrator: smudged.\n",
        "@narrator: smudged.\n<return>\n@narrator: again.\n</return>\n",
    );
    for text in [outside, second, nested] {
        let res = run(&text);
        let codes: Vec<&str> = res.diagnostics.iter().map(|d| d.code.as_str()).collect();
        assert_eq!(codes, ["E-LOGIC-CONTENT"], "{text}");
        assert!(res.diagnostics[0].message.contains("<return>"), "{text}");
        assert!(!res.ok);
    }
}
