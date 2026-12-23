//! 0.50.0 §5.4 at every document boundary: a fact is proven beyond one only
//! when every reset that clears it also undoes what carried it there.

use crate::support;

use support::{TempProject, run_cli};

/// `lute check --project` over `met(ada)` of `tier`, asserted by `s.wake` and
/// by the entry `note`, and read by `s.close` behind `after: visited` and by
/// `s.ask` behind `entry.note.read`, each under `guard`.
fn check(tag: &str, tier: &str, guard: &str) -> String {
    let dir = TempProject::new(tag);
    dir.write(
        "lute.project.yaml",
        "defaultProfile: core\nprofiles:\n  core:\n    plugins: {}\n",
    );
    dir.write(
        "world.schema.yaml",
        &format!(
            "state:\n  run.open: {{ type: bool, default: false }}\nseasons:\n  \
             harvest: {{ live: \"run.open\" }}\nentities:\n  person: {{ members: [ada] }}\n\
             relations:\n  met: {{ args: [person], tier: {tier} }}\n"
        ),
    );
    dir.write(
        "wake.lute",
        "---\nkind: scene\nid: s.wake\non: wake\nuses: [world.schema.yaml]\n---\n\n## Wake\n\
         ::assert{ met(ada) }\n@narrator: Hello Ada.\n",
    );
    dir.write(
        "close.lute",
        &format!(
            "---\nkind: scene\nid: s.close\non: close\nafter: 'visited(\"s.wake\")'\nonce: false\n\
             uses: [world.schema.yaml]\n---\n\n## Close\n@narrator{{when=\"{guard}\"}}: Line.\n"
        ),
    );
    dir.write(
        "note.lute",
        "---\nkind: lore\nid: l\ntitle: Notes\nuses: [world.schema.yaml]\n---\n\
         <entry id=\"note\">\n  ::assert{ met(ada) }\n  @narrator: Noted.\n</entry>\n",
    );
    dir.write(
        "ask.lute",
        &format!(
            "---\nkind: scene\nid: s.ask\non: ask\nuses: [world.schema.yaml]\n---\n\n## Ask\n\
             <branch id=\"b\">\n<choice id=\"noted\" text=\"Ask\" when=\"entry.note.read\">\n\
             @narrator{{when=\"{guard}\"}}: Line.\n</choice>\n\
             <choice id=\"leave\" text=\"Leave\">\n@narrator: Bye.\n</choice>\n</branch>\n"
        ),
    );
    let out = run_cli([
        "check".as_ref(),
        "--project".as_ref(),
        dir.path().as_os_str(),
    ]);
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    // Nothing but a proof may fail the fixture, or an absent proof says nothing.
    assert!(
        text.contains("(4 file(s)")
            && !text
                .lines()
                .any(|l| l.contains("error [") && !l.contains("[E-ARM-DEAD]")),
        "{text}{}",
        String::from_utf8_lossy(&out.stderr)
    );
    text
}

/// The files the diagnostics of `code` name, sorted.
fn files_with<'a>(text: &'a str, code: &str) -> Vec<&'a str> {
    let mut files: Vec<&str> = text
        .lines()
        .filter(|l| l.contains(code))
        .filter_map(|l| l.split_once(':').map(|(path, _)| path))
        .map(|path| path.rsplit('/').next().unwrap_or(path))
        .collect();
    files.sort_unstable();
    files
}

/// Which readers of `met(ada)` are proven, per tier: `visited()` survives
/// every reset, `entry.note.read` is cleared by a new run only.
#[test]
fn a_fact_is_proven_only_where_no_reset_can_clear_it_alone() {
    for (tier, proven) in [
        ("run", &["ask.lute"][..]),
        ("season:harvest", &[]),
        ("user", &["ask.lute", "close.lute"]),
    ] {
        let tag = tier.replace(':', "-");
        let held = check(&format!("reset-held-{tag}"), tier, "holds('met', ['ada'])");
        assert_eq!(
            files_with(&held, "[W-FACT-GUARANTEED]"),
            proven,
            "{tier}: {held}"
        );
        assert!(!held.contains("E-ARM-DEAD"), "{tier}: {held}");
        let absent = check(
            &format!("reset-absent-{tag}"),
            tier,
            "!holds('met', ['ada'])",
        );
        assert_eq!(
            files_with(&absent, "[E-ARM-DEAD]"),
            proven,
            "{tier}: {absent}"
        );
    }
}
