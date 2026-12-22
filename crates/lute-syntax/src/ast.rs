use lute_core_span::{Span, StableId};

#[derive(Clone, Debug)]
pub struct Document {
    pub meta: Meta,
    pub sections: Vec<Section>,
    pub quests: Vec<Quest>,
    /// Top-level `<entry>` declarations (dsl 0.19.0 §2), in document order.
    pub entries: Vec<Entry>,
    /// Top-level `<beat>` declarations of a lore document (dsl 0.23.0 §4,
    /// beat bundles), in document order.
    pub beats: Vec<BundleBeat>,
    /// The root nodes of a screen document (`kind: screen`), in document
    /// order; empty for every other kind.
    pub screen: Vec<Node>,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct Meta {
    pub raw_yaml: String,
    pub span: Span,
} // parsed into typed form in check

#[derive(Clone, Debug)]
pub struct Section {
    pub heading: String,
    pub id: Option<(String, Span)>,
    pub body: Vec<Node>,
    pub span: Span,
}

#[derive(Clone, Debug)]
#[expect(
    clippy::large_enum_variant,
    reason = "AST nodes stay inline to preserve parser hot-path performance"
)]
pub enum Node {
    Line(Line),
    Directive(Directive),
    Set(Set),
    Branch(Branch),
    Match(Match),
    Timeline(Timeline),
    Hub(Hub),
    Objective(Objective),
    On(On),
    Assert(Assert),
    Retract(Retract),
    Element(Element),
}

/// `<name attrs>` Node* `</name>`: a component with children (screen documents).
/// A component without children is a [`Directive`].
#[derive(Clone, Debug)]
pub struct Element {
    pub tag: String,
    pub tag_span: Span,
    pub attrs: Vec<Attr>,
    /// The `when="COND"` guard, lifted into a CEL slot as [`Directive::when`].
    pub when: Option<CelSlot>,
    pub body: Vec<Node>,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct Line {
    pub speaker: String,
    pub attrs: Vec<Attr>,
    /// The gated-line guard (dsl 0.4.0 §7.2): `@s{when="G"}: T`.
    pub when: Option<CelSlot>,
    pub text: String,
    pub text_span: Span,
    pub interps: Vec<Interp>,
    /// Ordered inline text syntax, including nested modifiers and text.
    pub inline: Vec<InlineNode>,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub enum InlineNode {
    Text { text: String, span: Span },
    Interpolation(Interp),
    Modifier(InlineModifier),
}

#[derive(Clone, Debug)]
pub struct InlineModifier {
    pub name: String,
    pub attrs: Vec<InlineAttr>,
    pub children: Vec<InlineNode>,
    pub span: Span,
    pub content_span: Option<Span>,
}

#[derive(Clone, Debug)]
pub struct InlineAttr {
    pub key: String,
    pub value: String,
    pub span: Span,
    pub value_span: Span,
}

impl Line {
    /// The line's IR text ([`inline_plain_text`]): inline delimiters and
    /// attributes removed, escapes decoded, in the IR encoding of `{{`.
    pub fn plain_text(&self) -> String {
        inline_plain_text(&self.inline)
    }

    /// The line's inline modifier multiset (dsl 0.37.0 §3.6): every
    /// modifier, nested ones included, as [`inline_modifier_multiset`]
    /// counts them.
    pub fn modifier_multiset(&self) -> std::collections::BTreeMap<String, usize> {
        inline_modifier_multiset(&self.inline)
    }
}

/// The modifier multiset of `nodes` (dsl 0.37.0 §3.6, §6, D11): each
/// modifier, nested ones included, keyed by its name, its form (`[]` for a
/// span) and its attributes in key order (`speed[]{rate=1.25}`,
/// `pause{s=0.5}`, `emphasis[]`), with its count. Two
/// texts carry the same modifiers exactly when their multisets are equal —
/// the localization check (`E-L10N-MODIFIERS`) compares a translation's with
/// its source line's.
pub fn inline_modifier_multiset(nodes: &[InlineNode]) -> std::collections::BTreeMap<String, usize> {
    fn walk(nodes: &[InlineNode], out: &mut std::collections::BTreeMap<String, usize>) {
        for node in nodes {
            if let InlineNode::Modifier(m) = node {
                // Normalized: a numeric value compares as its number
                // (`rate=1.50` and `rate=1.5` are one modifier).
                let mut attrs: Vec<String> = m
                    .attrs
                    .iter()
                    .map(|a| match a.value.parse::<f64>() {
                        Ok(n) if n.is_finite() => format!("{}={n}", a.key),
                        _ => format!("{}={}", a.key, a.value),
                    })
                    .collect();
                attrs.sort();
                let span = if m.content_span.is_some() || !m.children.is_empty() {
                    "[]"
                } else {
                    ""
                };
                let key = if attrs.is_empty() {
                    format!("{}{span}", m.name)
                } else {
                    format!("{}{span}{{{}}}", m.name, attrs.join(" "))
                };
                *out.entry(key).or_default() += 1;
                walk(&m.children, out);
            }
        }
    }
    let mut out = std::collections::BTreeMap::new();
    walk(nodes, &mut out);
    out
}

/// The plain-text derivation of inline `nodes` (dsl 0.37.0 §3.6) as the IR
/// writes it (lute 0.47.1 §3): modifier delimiters and attributes removed,
/// escapes decoded, `{{…}}` markers verbatim — and, so an engine can tell
/// them apart, a literal `{{` written `\{{` and each literal backslash
/// directly before a `{{` doubled ([`crate::line_text::IrText`]). A line's
/// `text`, a merged translation and the `sourceHash` `lute loc export`
/// writes all come from here.
pub fn inline_plain_text(nodes: &[InlineNode]) -> String {
    fn walk(nodes: &[InlineNode], out: &mut crate::line_text::IrText) {
        for node in nodes {
            match node {
                InlineNode::Text { text, .. } => out.push_literal(text),
                InlineNode::Interpolation(i) => out.push_marker(&format!("{{{{{}}}}}", i.source)),
                InlineNode::Modifier(m) => walk(&m.children, out),
            }
        }
    }
    let mut out = crate::line_text::IrText::new();
    walk(nodes, &mut out);
    out.finish()
}

#[derive(Clone, Debug)]
pub struct Directive {
    pub tag: String,
    pub attrs: Vec<Attr>,
    /// A directive's `when="COND"` guard — `::jump` (dsl 0.12.0) and, since
    /// dsl 0.26.0 §4, `::use`, `::accept` and plugin passthrough directives
    /// (skipped when false, like `::set{… when=}`). Extracted into a typed
    /// CEL slot the SAME way `Line.when`/`Choice.when` are (`take_cel`,
    /// parser.rs) for every tag, so it rides the same CEL walk / `StableId` /
    /// `check_cel_slot` path; the checker refuses it where no guard applies
    /// (a builtin-lowered directive, a `<track>` clip).
    pub when: Option<CelSlot>,
    pub span: Span,
}

/// The tag of the core `::accept{quest="<id>"}` directive (dsl 0.21.0 §7a.3):
/// the scene-side "accept quest" action. It is part of the language, not of
/// any capability snapshot, so it is recognized by tag (like `::assert` /
/// `::retract` are recognized by the parser) and never looked up as a plugin
/// directive. Shared by the checker, the compiler (→ `Command::Accept`), and
/// the trace walk.
pub const ACCEPT_DIRECTIVE: &str = "accept";

impl Directive {
    /// True when this is the core [`ACCEPT_DIRECTIVE`].
    pub fn is_accept(&self) -> bool {
        self.tag == ACCEPT_DIRECTIVE
    }

    /// The target of an `::accept{quest="<id>"}` directive: the quoted
    /// `quest` attribute's value and value span, or `None` when this is not
    /// an accept directive or `quest` is missing / not a quoted string. Shape
    /// validity (a plain identifier) is the checker's (`E-ACCEPT-TARGET`).
    pub fn accept_quest(&self) -> Option<(&str, Span)> {
        if !self.is_accept() {
            return None;
        }
        self.attrs
            .iter()
            .find(|a| a.key == "quest")
            .and_then(|a| match &a.value {
                AttrValue::Str(s) => Some((s.as_str(), a.value_span)),
                _ => None,
            })
    }

    /// dsl 0.24.0 §2: `::accept{… at="nextRun"}` — the `at` attribute's
    /// quoted value and value span; `None` when absent (accept now) or not
    /// a quoted string. Value validity is the checker's (`E-ACCEPT-TARGET`).
    pub fn accept_at(&self) -> Option<(&str, Span)> {
        if !self.is_accept() {
            return None;
        }
        self.attrs
            .iter()
            .find(|a| a.key == "at")
            .and_then(|a| match &a.value {
                AttrValue::Str(s) => Some((s.as_str(), a.value_span)),
                _ => None,
            })
    }
}

#[derive(Clone, Debug)]
pub struct Set {
    pub path: String,
    pub path_span: Span,
    pub op: String,
    pub expr: CelSlot,
    pub span: Span,
    /// dsl 0.24.0 §1: `::set{… when="…"}` — the write applies only when this
    /// condition holds. `None` when unguarded. Never set on a `<timeline>`
    /// clip (`E-TIMELINE-CONTENT`: a conditional write is logic).
    pub when: Option<CelSlot>,
}

/// `::assert{ rel(a, b) }` (dsl 0.3.0 §5) — a pure leaf; args are compile-time-ground
/// (no `{{…}}`, no CEL). `pattern.relation.is_empty()` is the parse-failed sentinel (D13).
#[derive(Clone, Debug)]
pub struct Assert {
    pub pattern: lute_manifest::fact::FactPattern,
    /// Byte offset of the payload interior start; pattern spans are relative to it.
    pub pattern_base: usize,
    pub raw: String,
    pub span: Span,
    /// dsl 0.26.0 §4: `::assert{ rel(a) when="…" }` — the write applies only
    /// when this condition holds (the meaning of `::set{… when=}`).
    pub when: Option<CelSlot>,
}

/// `::retract{ rel(a, _) }` (dsl 0.3.0 §5) — mirrors [`Assert`]; wildcard legality
/// is checked downstream (Task 10), not here.
#[derive(Clone, Debug)]
pub struct Retract {
    pub pattern: lute_manifest::fact::FactPattern,
    pub pattern_base: usize,
    pub raw: String,
    pub span: Span,
    /// dsl 0.26.0 §4: the retract's guard, as [`Assert::when`].
    pub when: Option<CelSlot>,
}

#[derive(Clone, Debug)]
pub struct Branch {
    pub id: String,
    /// Span of the `id=` value (the open tag's start when none is written).
    pub id_span: Span,
    pub attrs: Vec<Attr>,
    pub choices: Vec<Choice>,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct Choice {
    pub id: String,
    /// Span of the `id=` value (the open tag's start when none is written).
    pub id_span: Span,
    /// The displayed choice text (`text=`, dsl 0.37.0 §3.5).
    pub text: String,
    /// Span of the `text=` value (the `<choice` open tag's start when no
    /// text is written), where a finding about the choice text anchors.
    pub text_span: Span,
    pub when: Option<CelSlot>,
    pub attrs: Vec<Attr>,
    pub body: Vec<Node>,
    pub span: Span,
}

/// `<match subject> When+ Otherwise? "</match>"` (dsl §7.3, §11.2; 0.37.0
/// §3.5). `attrs` is the residual (post-`subject`-extraction) list, mirroring [`Branch`]/[`Hub`]. It is
/// retained rather than dropped so the checker's per-tag attribute closure
/// (dsl 0.10.0 §4, D-J) has something to close over: a rule about attributes
/// the checker never receives is not a rule. Normally empty.
#[derive(Clone, Debug)]
pub struct Match {
    pub subject: CelSlot,
    pub attrs: Vec<Attr>,
    pub arms: Vec<Arm>,
    pub span: Span,
}

/// `<hub id> HubReturn? HubChoice+ </hub>` (dsl §7.3.2). Choices reuse
/// [`Choice`]; the `once` / `exit` flags arrive as bare attrs on each choice.
/// `on_return` is the hub's `<return>` block (dsl 0.28.0 §5).
#[derive(Clone, Debug)]
pub struct Hub {
    pub attrs: Vec<Attr>,
    pub choices: Vec<Choice>,
    pub on_return: Option<HubReturn>,
    pub span: Span,
}

/// `<return> Node* </return>` (dsl 0.28.0 §5): the hub's revisit text. It
/// runs each time a non-`exit` option's arm hands control back to the hub,
/// before the menu is judged and presented again — never before the first
/// presentation, never after an `exit` option. Its body admits what a hub
/// option body admits. `attrs` is the residual list (the tag takes none —
/// the checker's attribute closure reports any).
#[derive(Clone, Debug)]
pub struct HubReturn {
    pub attrs: Vec<Attr>,
    pub body: Vec<Node>,
    pub span: Span,
}

impl Hub {
    /// Every node sequence the hub owns: each option body in order, then
    /// the `<return>` body. For walks that visit bodies without modelling
    /// the hub's control flow.
    pub fn bodies(&self) -> impl Iterator<Item = &Vec<Node>> {
        self.choices
            .iter()
            .map(|c| &c.body)
            .chain(self.on_return.iter().map(|r| &r.body))
    }

    /// [`Hub::bodies`], mutably.
    pub fn bodies_mut(&mut self) -> impl Iterator<Item = &mut Vec<Node>> {
        self.choices
            .iter_mut()
            .map(|c| &mut c.body)
            .chain(self.on_return.iter_mut().map(|r| &mut r.body))
    }
}

/// `<quest id …> QuestBody </quest>` (dsl 0.2.0 §6.3). A TOP-LEVEL declaration
/// (never a [`Node`]); `body` reuses the shared `Node` stream (only the arms
/// admitted by dsl 0.2.0 §6.7 are legal — enforced in lute-check, not here).
/// `start`/`fail` are optional CEL guards; `title` is a localizable String
/// captured raw (interps recovered on demand via `scan_label_interps`).
/// `rewards` collects every self-closing `<reward/>` (dsl 0.16.0 §2) that
/// appeared as a direct child of this quest — the parse loop intercepts the
/// element and folds it here instead of the shared `body` stream, so every
/// existing exhaustive `Node` match stays untouched.
#[derive(Clone, Debug)]
pub struct Quest {
    pub id: String,
    pub id_span: Span,
    pub title: Option<String>,
    pub start: Option<CelSlot>,
    pub fail: Option<CelSlot>,
    /// `follows=` — the quest-graph edge (connectivity layer): raw text
    /// validated under the restricted `prereq::parse_prereq` grammar (never
    /// the general CEL pipeline — mirrors `<when is="…">`'s
    /// `take_str_spanned` treatment). Graph metadata only: it never gates
    /// the quest (`start=` does). `follows_span` is meaningful only when
    /// `follows` is `Some`; it defaults to the quest's open-tag span otherwise.
    pub follows: Option<String>,
    pub follows_span: Span,
    /// dsl 0.22.0 §7: the quest's lifetime tier, raw text + value span
    /// (`"run"` resets at `newRun`; absent = `user`). The checker validates
    /// the value (`E-ATTR-TYPE`).
    pub tier: Option<(String, Span)>,
    /// dsl 0.24.0 §2: `activate="accept"` — a subquest child that does NOT
    /// activate with its parent but waits for `::accept`. Raw text + value
    /// span; the checker validates the value (`E-ATTR-TYPE`).
    pub activate: Option<(String, Span)>,
    /// dsl 0.24.0 §2: `complete="all" | "any"` — how a parent's derived
    /// completion reads its required objectives. Raw text + value span; the
    /// checker validates the value (`E-ATTR-TYPE`).
    pub complete: Option<(String, Span)>,
    /// dsl 0.25.0 §5: `accept="external"` — the quest is accepted outside
    /// the script (a quest board, a menu, a UI). Raw text + value span; the
    /// checker validates the value (`E-ATTR-TYPE`).
    pub accept: Option<(String, Span)>,
    /// dsl 0.27.0 §5: `rearm="<condition>"` — when the condition goes from
    /// false to true the quest returns to `unset` (objectives and `failedBy`
    /// cleared) and can be taken again.
    pub rearm: Option<CelSlot>,
    /// Residual (post-extraction) attrs, mirroring [`Branch`]; normally empty.
    pub attrs: Vec<Attr>,
    pub body: Vec<Node>,
    /// Self-closing `<reward/>` children in declaration order (dsl 0.16.0 §2).
    pub rewards: Vec<Reward>,
    pub span: Span,
}

impl Quest {
    /// dsl 0.24.0 §2: `activate="accept"` — the child waits for `::accept`
    /// instead of activating with its parent.
    pub fn activates_on_accept(&self) -> bool {
        self.activate.as_ref().is_some_and(|(v, _)| v == "accept")
    }

    /// dsl 0.24.0 §2: `complete="any"` — ANY required objective done
    /// completes the quest (the other open children fail `superseded`).
    pub fn completes_on_any(&self) -> bool {
        self.complete.as_ref().is_some_and(|(v, _)| v == "any")
    }

    /// dsl 0.25.0 §5: `accept="external"` — the engine accepts the quest
    /// outside any document, whenever the player chooses.
    pub fn accepted_externally(&self) -> bool {
        self.accept.as_ref().is_some_and(|(v, _)| v == "external")
    }
}

/// `<entry id …> EntryBody </entry>` (dsl 0.19.0 §3–§4). A TOP-LEVEL
/// declaration of a lore document (never a [`Node`]), mirroring [`Quest`]:
/// `body` reuses the shared `Node` stream (the admitted arms — lines,
/// `<match>`, `::set`/`::assert`/`::retract` — are enforced in lute-check,
/// not here). `id` is empty when the attribute is absent or not a quoted
/// string (checker: `E-ENTRY-ATTR`); `id_span` then falls back to the open
/// tag. The optional string attrs carry their value span so the checker can
/// anchor `E-ENTRY-ATTR` at the attribute; `order` stays raw text (the
/// checker validates the non-negative integer). `title` is a localizable
/// String captured raw, like [`Quest::title`].
#[derive(Clone, Debug)]
pub struct Entry {
    pub id: String,
    pub id_span: Span,
    pub target: Option<(String, Span)>,
    /// dsl 0.27.0 §3 (T2-10): `for="kind:<kind>"` — on an untargeted
    /// `select: sequence` occasion, the beat is presented once per member of
    /// the kind whose `when` holds, binding `occasion.target`. Raw text +
    /// value span; the checker validates it (`E-BEAT-ATTR`).
    pub for_kind: Option<(String, Span)>,
    pub category: Option<(String, Span)>,
    pub title: Option<(String, Span)>,
    pub series: Option<(String, Span)>,
    pub order: Option<(String, Span)>,
    /// The occasion this entry answers (dsl 0.21.0 §3.2), raw text + value
    /// span; the checker validates the identifier shape (`E-BEAT-ATTR`).
    pub on: Option<(String, Span)>,
    /// Beat priority (dsl 0.21.0 §3.2), raw text like `order`; the checker
    /// validates the integer and that `on` is present (`E-BEAT-ATTR`).
    pub priority: Option<(String, Span)>,
    /// dsl 0.22.0 §7: the entry beat's repetition policy, raw text + value
    /// span (`"run"` / `"user"`; absent = repeatable). The checker validates
    /// the value (`E-BEAT-ATTR`).
    pub once: Option<(String, Span)>,
    /// dsl 0.25.0 §2: the shared-spend key, raw text + value span — beats
    /// with one key are spent together. The checker validates the shape
    /// and that `once` is written (`E-BEAT-ATTR`).
    pub share: Option<(String, Span)>,
    /// Optional eligibility guard (dsl 0.19.0 §3), like [`Quest::start`].
    pub when: Option<CelSlot>,
    /// dsl 0.27.0 §5: `spentBy="<condition>"` — instead of `once`, the beat
    /// stays eligible until the condition holds.
    pub spent_by: Option<CelSlot>,
    /// dsl 0.31.0 §1: optional clock movement performed on presentation.
    pub advances: Option<(String, Span)>,
    /// Residual (post-extraction) attrs, mirroring [`Quest`]; normally empty.
    pub attrs: Vec<Attr>,
    pub body: Vec<Node>,
    pub span: Span,
}

/// `<beat id on …> SceneBody </beat>` (dsl 0.23.0 §4): a scene-like beat
/// declared inside a lore document — a beat bundle. A TOP-LEVEL declaration
/// (never a [`Node`]), mirroring [`Entry`]: `body` is the shared `Node`
/// stream, admitted as a scene shot body (lines, choices, hubs, matches,
/// directives — enforced in lute-check, not here). Its canonical id is
/// `<document id>.<id>`. `id` is empty when the attribute is absent or not a
/// quoted string (checker: `E-BEAT-ATTR`); `id_span` then falls back to the
/// open tag. The string attrs keep their value span so the checker can
/// anchor `E-BEAT-ATTR` at the value; `priority` / `once` stay raw text.
/// `also` is the flag read by [`AttrValue::flag`], with its span; any other
/// `also=` value stays residual in `attrs` (`E-FLAG-VALUE`).
#[derive(Clone, Debug)]
pub struct BundleBeat {
    pub id: String,
    pub id_span: Span,
    pub on: Option<(String, Span)>,
    pub target: Option<(String, Span)>,
    /// dsl 0.27.0 §3: `for="kind:<kind>"`, as [`Entry::for_kind`].
    pub for_kind: Option<(String, Span)>,
    /// A localizable label (a `select: all` menu names the beat by it),
    /// captured raw like [`Entry::title`].
    pub title: Option<(String, Span)>,
    pub priority: Option<(String, Span)>,
    /// `run` (the default) / `user` / `false`, like a scene's `once:`.
    pub once: Option<(String, Span)>,
    /// dsl 0.25.0 §2: the shared-spend key, like [`Entry::share`].
    pub share: Option<(String, Span)>,
    /// dsl 0.25.0 §3: the prerequisite, raw text + value span — a scene's
    /// `after:` on a bundle beat (an eligibility conjunct and a scenario
    /// edge), validated under the restricted `prereq::parse_prereq`
    /// grammar like [`Quest::follows`], never routed through general CEL.
    pub after: Option<(String, Span)>,
    pub also: Option<(bool, Span)>,
    pub when: Option<CelSlot>,
    /// dsl 0.27.0 §5: `spentBy="<condition>"`, as [`Entry::spent_by`].
    pub spent_by: Option<CelSlot>,
    /// dsl 0.31.0 §1: optional clock movement performed on presentation.
    pub advances: Option<(String, Span)>,
    /// Residual (post-extraction) attrs; normally empty. On a template use
    /// (`template` is `Some`), the template's arguments until expansion.
    pub attrs: Vec<Attr>,
    /// dsl 0.27.0 §6: `use="<component>"` — the beat's header and body come
    /// from that component's `beat:` template (`lute_check::templates`).
    pub template: Option<TemplateUse>,
    pub body: Vec<Node>,
    pub span: Span,
}

/// dsl 0.27.0 §6: a `<beat use="…">` template use. `span` is the `use=`
/// value; `expanded` is set once `lute_check::templates` has derived the
/// header and body, so the expansion runs exactly once per document.
/// `failed` marks a use whose template could not be applied whole (no such
/// component, no `beat:` header, or a faulty header, reported once at the
/// header): the checker then says nothing about what the template would
/// have supplied (a missing `on=`). `replaced_when` is the template's
/// `when:` as its header writes it, when the use's own `when=` replaces it
/// (`W-TEMPLATE-OVERRIDE`) — what `lute beats` notes beside the guard.
#[derive(Clone, Debug)]
pub struct TemplateUse {
    pub name: String,
    pub span: Span,
    pub expanded: bool,
    pub failed: bool,
    pub replaced_when: Option<String>,
}

/// `<objective id done …> Node* </objective>` or self-closing
/// `<objective … />` (dsl 0.2.0 §6.4). Exactly one of `done`/`quest` carries
/// the completion source: `done` is the authored completion predicate;
/// `quest` (subquest design, 2026-08-31) references a child quest whose
/// completion IS this objective's completion (the predicate is synthesized
/// downstream — `quest.<child>.state == 'complete'` — never authored).
/// `visible_when` (`visibleWhen=`) controls visibility only — it never gates
/// `done`; `optional` is a flag read by [`AttrValue::flag`] (a non-flag value
/// stays residual in `attrs`, `E-FLAG-VALUE`). `rewards`
/// collects every self-closing `<reward/>` (dsl 0.16.0 §2) child, folded
/// out of the shared `body` stream by the parse loop.
#[derive(Clone, Debug)]
pub struct Objective {
    pub id: String,
    pub id_span: Span,
    pub done: CelSlot,
    /// `quest=` child-quest reference (subquest); mutually exclusive with a
    /// non-empty `done` (`E-OBJECTIVE-QUEST-DONE`, checker-owned).
    pub quest: Option<String>,
    /// Span of the `quest=` attribute value; meaningful only when `quest` is
    /// `Some` (defaults to the open-tag span otherwise, mirroring
    /// [`Quest::follows_span`]).
    pub quest_span: Span,
    /// `visibleWhen=`: the objective is shown only while this holds. It
    /// never gates `done` (put the condition in `done=` for that).
    pub visible_when: Option<CelSlot>,
    /// `title=` and its value span (plain text, 0.52.0 §6.7).
    pub title: Option<(String, Span)>,
    pub optional: bool,
    /// The occasion at which this objective's `done`/`fail` is judged (dsl
    /// 0.21.0 §7a.2), raw text + value span like [`Entry::on`]; `None` →
    /// evaluated continuously. The checker validates the identifier shape
    /// (`E-BEAT-ATTR`) and the occasion vocabulary (`E-OCCASION-UNKNOWN`).
    pub on: Option<(String, Span)>,
    /// dsl 0.23.0 §2: `by="<condition>"` — while the objective is not done,
    /// the first time it becomes true the objective FAILS (a required
    /// objective fails its quest). A condition slot like `done`.
    pub by: Option<CelSlot>,
    /// dsl 0.23.0 §2: `target=` on an `on=` objective — judged only when the
    /// occasion is raised for that target (the beat target rule). Raw text +
    /// value span like [`Entry::target`].
    pub target: Option<(String, Span)>,
    /// dsl 0.24.0 §2.1: `until="<condition>"` — the place-bound deadline:
    /// judged only when the objective's `on` occasion (and `target`) is
    /// raised, after `done`. A condition slot like `by`.
    pub until: Option<CelSlot>,
    pub attrs: Vec<Attr>,
    pub body: Vec<Node>,
    /// Self-closing `<reward/>` children in declaration order (dsl 0.16.0 §2).
    pub rewards: Vec<Reward>,
    pub span: Span,
}

/// A `<reward kind= target= amount= when= outcome=/>` element (dsl 0.16.0 §2) —
/// an OWNER FIELD of the enclosing [`Quest`] / [`Objective`], NEVER a
/// [`Node`] variant. The parser accepts only the self-closing form
/// (`self_closing == true`); a body-form `<reward>…</reward>` draws a
/// parse-layer error. `kind` may be empty when the attribute is missing —
/// the checker owns `E-REWARD-ATTR`. A malformed `amount=` value keeps
/// `amount: None` and preserves the raw attribute inside `attrs` so the
/// checker can anchor its diagnostic at the original value span; a valid
/// literal is lifted into [`RewardAmount`] and removed from `attrs`.
#[derive(Clone, Debug)]
pub struct Reward {
    /// The optional `id=` (dsl 0.37.0 §3.5, D10) and its value span: the
    /// reward's stable identity within its owning quest. Token shape and
    /// uniqueness are the checker's (`E-REWARD-ATTR`, `E-REWARD-DUP`).
    pub id: Option<(String, Span)>,
    /// Value of `kind=`; the empty string when the attribute was absent
    /// (checker: `E-REWARD-ATTR`).
    pub kind: String,
    /// Span of `kind`'s value (or the open-tag span when absent).
    pub kind_span: Span,
    /// Value of `target=` when present.
    pub target: Option<String>,
    /// Span of `target`'s value when present (dsl 0.26.0 §2.5 `E-REWARD-TARGET`).
    pub target_span: Option<Span>,
    /// Parsed `amount=` literal; `None` when absent OR when the raw text
    /// failed to parse (the raw attr survives inside `attrs` in that case).
    pub amount: Option<RewardAmount>,
    /// Span of the `amount=` attribute value when the attribute was authored
    /// (whether or not it parsed); `None` when absent.
    pub amount_span: Option<Span>,
    /// Optional `when=` CEL guard (dsl 0.16.0 §2) — evaluated at the grant
    /// instant; joins the canonical [`CelSlot`] walk.
    pub when: Option<CelSlot>,
    /// Raw `outcome=` attribute value (only `"failed"` is legal, and only on a
    /// quest-level reward per dsl 0.16.0 §2); the checker validates the enum
    /// and the position.
    pub outcome: Option<String>,
    /// Span of `outcome`'s value when present.
    pub outcome_span: Option<Span>,
    /// Residual attrs (post-extraction) for the D-J per-tag attribute
    /// closure check. A malformed `amount=` is preserved here so the checker
    /// can anchor `E-REWARD-ATTR` at the original value span.
    pub attrs: Vec<Attr>,
    /// Span of the whole `<reward … />` element.
    pub span: Span,
    /// Parser recovery flag: `true` for the legal self-closing form; `false`
    /// when a body was written on this leaf (already reported by the parser).
    pub self_closing: bool,
}

impl Reward {
    /// The reward's identity segment under its owner (dsl 0.37.0 §3.7): its
    /// `id=` when authored, else its 0-based declaration `index` among the
    /// owner's rewards. An id starts with a letter, so the two never collide.
    pub fn key_segment(&self, index: usize) -> String {
        match &self.id {
            Some((id, _)) => id.clone(),
            None => index.to_string(),
        }
    }
}

/// `amount=` payload (dsl 0.16.0 §2): a scalar integer or an inclusive
/// `N..M` range (`N <= M`, both bounds may be negative). The parser rejects
/// `N > M`; a range is preserved verbatim through lowering and never
/// pre-rolled to a scalar (spec D-C).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RewardAmount {
    Scalar(i64),
    Range(i64, i64),
}

/// `<on event … [when …]> Node* </on>` (dsl 0.2.0 §4). The ECA trigger:
/// `event` names a built-in lifecycle or capability world event (a plain
/// String, NOT CEL); `when` is an optional CEL guard.
#[derive(Clone, Debug)]
pub struct On {
    pub event: String,
    pub event_span: Span,
    pub when: Option<CelSlot>,
    /// dsl 0.24.0 §2: `target=` — the handler fires only when the
    /// same-named occasion is raised for this target. Raw text + value span.
    pub target: Option<(String, Span)>,
    pub attrs: Vec<Attr>,
    pub body: Vec<Node>,
    pub span: Span,
}

/// One `{{…}}` interpolation inside content `Text` (dsl §7.6).
#[derive(Clone, Debug)]
pub struct Interp {
    pub kind: InterpKind,
    /// The referent, trimmed (e.g. `run.coins`, `@fond`, `userName`) — the
    /// interior text without any `:hint` suffix ([`Interp::format`]).
    pub raw: String,
    /// Exact interior source bytes between `{{` and `}}`, including whitespace.
    pub source: String,
    /// Span of the whole `{{…}}` in the original source.
    pub span: Span,
    /// dsl 0.24.0 §4: the format hint after the referent, trimmed —
    /// `ordinal` in `{{user.deaths:ordinal}}`, `plural` in
    /// `{{user.terms:plural(lantern|lanterns)}}`. The parser keeps any
    /// identifier here; the checker rejects one that is not a known hint
    /// ([`lute_manifest::text::INTERP_FORMATS`]).
    pub format: Option<String>,
    /// dsl 0.27.0 §7: the hint's `(…)` argument split on `|`, each form
    /// trimmed — `["lantern", "lanterns"]` for `plural(lantern|lanterns)`;
    /// `None` when the hint has no parentheses. The checker owns the shape
    /// (`plural` takes exactly a singular and a plural form; no other hint
    /// takes an argument).
    pub forms: Option<Vec<String>>,
}

impl Interp {
    /// The hint as it is written after the `:` — `ordinal`,
    /// `plural(lantern|lanterns)` — or `None` without one.
    pub fn hint_text(&self) -> Option<String> {
        let format = self.format.as_deref()?;
        Some(match &self.forms {
            Some(forms) => format!("{format}({})", forms.join("|")),
            None => format.to_string(),
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InterpKind {
    /// `scene.…` / `run.…` / `user.…` / `app.…` state path.
    Path,
    /// `@def` / `@fn(args)`.
    Ref,
    /// A host token (0.50.0 §4.2): a bare identifier the engine substitutes
    /// at render time (`userName`, or one a plugin's `hostTokens` declares).
    Reserved,
}

/// Classify a `{{…}}` interpolation's interior text (already trimmed) into its
/// [`InterpKind`] (dsl §7.6, 0.50.0 §4.2): a `@…` is a `Ref`; a bare
/// identifier ([`lute_manifest::ident::is_ident`]: no `.`, `[`, `(`, `-`, no
/// `$`, not starting with a digit) is `Reserved`, a host token — except a
/// state root or CEL literal ([`lute_manifest::reserved::HOST_TOKEN_RESERVED`]:
/// `{{run}}` reads as a state root); anything else is a `Path`. The checker
/// owns rejecting a referent that is not actually a bare state path /
/// well-formed `@ref` / declared host token (§7.6 grammar); this only picks
/// the syntactic bucket. Single source of truth shared by the content-line
/// scan (parser) and the `<choice label>` scan (checker).
pub fn classify_interp(inner: &str) -> InterpKind {
    if inner.starts_with('@') {
        InterpKind::Ref
    } else if lute_manifest::ident::is_ident(inner)
        && !lute_manifest::reserved::HOST_TOKEN_RESERVED.contains(&inner)
    {
        InterpKind::Reserved
    } else {
        InterpKind::Path
    }
}

/// Build the [`Interp`] for one `{{…}}` interior (untrimmed `inner`),
/// spanned at `span`: a trailing `:hint` is split off into
/// [`Interp::format`] (and a `hint(a|b)` argument into [`Interp::forms`])
/// and the referent before it classified ([`classify_interp`]). The hint is
/// the text after the LAST `:` that sits outside quotes and brackets, when
/// that text is an identifier, optionally followed by a parenthesized
/// argument — so a `@fn(a ? b : c)` argument never splits. Anything else
/// stays in `raw`, where the checker's grammar rule owns it. Shared by the
/// content-line scan (parser) and [`scan_label_interps`].
pub fn interp_from_inner(inner: &str, span: Span) -> Interp {
    let (referent, format, forms) = match top_level_colon(inner)
        .and_then(|at| Some((at, split_hint(inner[at + 1..].trim())?)))
    {
        Some((at, (name, forms))) => (inner[..at].trim(), Some(name.to_string()), forms),
        None => (inner.trim(), None, None),
    };
    Interp {
        kind: classify_interp(referent),
        raw: referent.to_string(),
        source: inner.to_string(),
        span,
        format,
        forms,
    }
}

/// A hint as written after the `:`: an identifier ([`is_hint_ident`]),
/// optionally followed by `(…)` whose text splits on `|` into trimmed forms.
fn split_hint(s: &str) -> Option<(&str, Option<Vec<String>>)> {
    let Some(body) = s.strip_suffix(')') else {
        return is_hint_ident(s).then_some((s, None));
    };
    let (name, args) = body.split_once('(')?;
    let name = name.trim_end();
    is_hint_ident(name).then(|| {
        (
            name,
            Some(args.split('|').map(|f| f.trim().to_string()).collect()),
        )
    })
}

/// Byte offset of the last `:` in `s` outside quotes and `()`/`[]`/`{}`.
fn top_level_colon(s: &str) -> Option<usize> {
    let (mut depth, mut quote, mut last) = (0usize, None::<u8>, None);
    let mut escaped = false;
    for (i, c) in s.bytes().enumerate() {
        if let Some(q) = quote {
            if escaped {
                escaped = false;
            } else if c == b'\\' {
                escaped = true;
            } else if c == q {
                quote = None;
            }
            continue;
        }
        match c {
            b'"' | b'\'' => quote = Some(c),
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => depth = depth.saturating_sub(1),
            b':' if depth == 0 => last = Some(i),
            _ => {}
        }
    }
    last
}

/// A format-hint name: an ASCII letter, then letters, digits, `_` or `-`.
fn is_hint_ident(s: &str) -> bool {
    let mut it = s.bytes();
    matches!(it.next(), Some(c) if c.is_ascii_alphabetic())
        && it.all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-')
}

/// Scan a `<choice label>` / `<hub label>` string for `{{…}}` interpolations
/// (dsl §7.6). Labels are String attrs, so — unlike content-line interps — their
/// `{{…}}` are NOT captured into the AST at parse time; this recovers them on
/// demand for the SAME classification model as content interps. The single
/// source of truth shared by the checker's label validation and the compiler's
/// option-label lowering. Classification reuses [`classify_interp`]. Every
/// recovered interp is spanned at the whole slot (`span`) — the label's own byte
/// offset is not retained on the AST — matching the resolver's whole-slot span
/// fallback. An unterminated `{{` in a label ends the scan (conservative,
/// never panics); a label never round-trips through the content-line parser, so
/// its `E-INTERP-UNTERMINATED` never applies here. An escaped `\{{` follows the
/// line-text rule ([`crate::line_text::interp_sites`]).
pub fn scan_label_interps(label: &str, span: Span) -> Vec<Interp> {
    crate::line_text::interp_markers(label)
        .map(|(start, end)| interp_from_inner(&label[start + 2..end - 2], span))
        .collect()
}

/// The literal pattern of a `<when is="…">` arm (dsl §7.3.1). Unlike `test`,
/// this is NOT a CEL expression: `raw` is the verbatim (trimmed) attribute
/// value (e.g. `"soft | curt"`), preserved for match-coverage checking and
/// lowering. Stored distinctly from [`CelSlot`] so no CEL parsing is attempted.
#[derive(Clone, Debug)]
pub struct IsPattern {
    /// The `is` attribute's string value, trimmed.
    pub raw: String,
    /// Span of the attribute's value in the original source.
    pub span: Span,
}

#[derive(Clone, Debug)]
pub enum Arm {
    When {
        /// Literal `is="…"` pattern (dsl §7.3.1), preserved verbatim; `None` when absent.
        is: Option<IsPattern>,
        test: CelSlot,
        /// Residual (post-`is`/`test`-extraction) attrs — see [`Match::attrs`].
        /// A `@ref`-valued entry here is NOT visited by
        /// [`crate::walk::for_each_cel_slot`] and therefore keeps
        /// `ast: None`/`id: StableId(0)`: every key that can reach this list is
        /// outside `<when>`'s permitted set and is already `E-UNKNOWN-ATTR`
        /// (dsl 0.10.0 §4), so parsing its value would stack a second
        /// diagnostic on an attribute that must not exist — and adding slots to
        /// the pre-order would renumber every `StableId` downstream of them.
        attrs: Vec<Attr>,
        body: Vec<Node>,
        span: Span,
    },
    Otherwise {
        /// Residual attrs — see [`Arm::When`]'s `attrs`. `<otherwise>` extracts
        /// nothing, so every authored key lands here. Its permitted set is
        /// EMPTY (dsl 0.10.0 §4), so any entry is `E-UNKNOWN-ATTR`.
        attrs: Vec<Attr>,
        body: Vec<Node>,
        span: Span,
    },
}

#[derive(Clone, Debug)]
pub struct Timeline {
    pub duration: Option<CelSlot>,
    pub tracks: Vec<Track>,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct Track {
    pub key: TrackKey,
    pub clips: Vec<Clip>,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub enum TrackKey {
    Subject(String),
    Channel(String),
    Property { subject: String, property: String },
}

/// A clip's authored `at="…"` (dsl §7.4, §11.4): the decimal text **verbatim**
/// plus the attribute value's own span.
///
/// dsl 0.10.0 §10.2: the text is deliberately NOT parsed here. Milliseconds are
/// obtained by shifting the authored decimal three places
/// (`lute_check::parse_time_ms`), never by multiplying a parsed `f64`, and a
/// value finer than a millisecond is `E-TIME-RESOLUTION` at this span. Keeping
/// the string is what lets the checker own both.
#[derive(Clone, Debug)]
pub struct ClipAt {
    pub raw: String,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct Clip {
    pub node: ClipNode,
    pub at: Option<ClipAt>,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub enum ClipNode {
    Directive(Directive),
    Set(Set),
}

#[derive(Clone, Debug)]
pub struct Attr {
    pub key: String,
    pub value: AttrValue,
    pub value_span: Span,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub enum AttrValue {
    Str(String),
    Ref(CelSlot),
    BoolTrue,
} // bare ident => true; @ref becomes a CelSlot

impl AttrValue {
    /// dsl 0.28.0 §1: the ONE reader of a flag attribute (`<choice once>`,
    /// `<choice exit>`, `<objective optional>`, `<beat also>`). A flag is bare
    /// (`once`, true), `="true"` or `="false"`; any other value — `once="run"`,
    /// `optional="yes"`, an `@ref` — is `None`, which the checker reports as
    /// `E-FLAG-VALUE` and no reader may take as `false`.
    pub fn flag(&self) -> Option<bool> {
        match self {
            AttrValue::BoolTrue => Some(true),
            AttrValue::Str(s) if s == "true" => Some(true),
            AttrValue::Str(s) if s == "false" => Some(false),
            AttrValue::Str(_) | AttrValue::Ref(_) => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CelKind {
    Condition,
    AttrValue,
    SetExpr,
    MatchSubject,
}

#[derive(Clone, Debug)]
pub struct CelSlot {
    pub kind: CelKind,
    pub raw: String,
    pub ast: Option<crate::cel_ast::CelAstHandle>, // filled by lute-cel
    pub span: Span,
    pub id: StableId,
    /// The author's text before `@def`/`$` expansion rewrote `raw` (dsl
    /// 0.24.0 T3-12) — `None` until an expansion changed it. Tools show this
    /// by default and the expansion on request.
    pub authored: Option<String>,
}

impl CelSlot {
    pub fn raw(kind: CelKind, raw: String, span: Span) -> Self {
        Self {
            kind,
            raw,
            ast: None,
            span,
            id: StableId(0),
            authored: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn celslot_defaults_to_unparsed() {
        let s = CelSlot::raw(CelKind::Condition, "$ == 'gold'".into(), test_span());
        assert!(s.ast.is_none());
        assert_eq!(s.raw, "$ == 'gold'");
        assert_eq!(s.kind, CelKind::Condition);
    }

    fn test_span() -> lute_core_span::Span {
        lute_core_span::Span {
            byte_start: 0,
            byte_end: 0,
            line: 1,
            column: 1,
            utf16_range: (0, 0),
        }
    }
}
