//! The record union: its kinds, families, and per-record accessors.

use serde::Serialize;

use super::{
    AcceptCmd, ActorCmd, AssertCmd, BarrierCmd, BeatCmd, BgCmd, CameraCmd, CgCmd, ChoiceCmd,
    EndCmd, EntryCmd, HubCmd, JumpCmd, LineCmd, MatchCmd, MusicCmd, OnCmd, PluginCmd, QuestCmd,
    RetractCmd, SequenceCmd, SetCmd, SfxCmd, Stamp, VfxCmd, VideoCmd,
};

/// One record (dsl 0.37.0 §5.3). Serialized as `kind`, then `family`
/// ([`Family`]), then the record's own fields — see the `Serialize` impl.
/// Each kind is named after the authored directive that produces it;
/// `Plugin` is the plugin-directive passthrough (`kind: "plugin"`).
#[derive(Clone, Debug)]
pub enum Command {
    Line(LineCmd),
    Bg(BgCmd),
    Music(MusicCmd),
    Sfx(SfxCmd),
    Vfx(VfxCmd),
    Actor(ActorCmd),
    Camera(CameraCmd),
    Cg(CgCmd),
    Video(VideoCmd),
    Sequence(SequenceCmd),
    Set(SetCmd),
    Assert(AssertCmd),
    Retract(RetractCmd),
    Choice(ChoiceCmd),
    Match(MatchCmd),
    Hub(HubCmd),
    Jump(JumpCmd),
    End(EndCmd),
    Barrier(BarrierCmd),
    Quest(QuestCmd),
    On(OnCmd),
    Plugin(PluginCmd),
    /// dsl 0.19.0 §7: `<entry>` declaration head.
    Entry(EntryCmd),
    /// dsl 0.21.0 §7a.3: `::accept{quest}`.
    Accept(AcceptCmd),
    /// dsl 0.23.0 §4: a bundle `<beat>` declaration head in a lore artifact.
    Beat(BeatCmd),
}

/// A record's `family` (dsl 0.37.0 §5.1) — the normative kind grouping a
/// runtime dispatches on before `kind`. Named `family`, not `category`, so it
/// never collides with a lore `<entry category=…>` record field.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Family {
    Content,
    Staging,
    State,
    Control,
    Declaration,
    Plugin,
}

impl Family {
    pub fn as_str(self) -> &'static str {
        match self {
            Family::Content => "content",
            Family::Staging => "staging",
            Family::State => "state",
            Family::Control => "control",
            Family::Declaration => "declaration",
            Family::Plugin => "plugin",
        }
    }
}

/// `kind`, `family`, then the record's own (flattened) fields.
#[derive(Serialize)]
struct TaggedRecord<'a, T: Serialize> {
    kind: &'static str,
    family: Family,
    #[serde(flatten)]
    record: &'a T,
}

impl Serialize for Command {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        fn tagged<S: serde::Serializer, T: Serialize>(
            cmd: &Command,
            record: &T,
            serializer: S,
        ) -> Result<S::Ok, S::Error> {
            TaggedRecord {
                kind: cmd.kind(),
                family: cmd.family(),
                record,
            }
            .serialize(serializer)
        }
        match self {
            Command::Line(c) => tagged(self, c, serializer),
            Command::Bg(c) => tagged(self, c, serializer),
            Command::Music(c) => tagged(self, c, serializer),
            Command::Sfx(c) => tagged(self, c, serializer),
            Command::Vfx(c) => tagged(self, c, serializer),
            Command::Actor(c) => tagged(self, c, serializer),
            Command::Camera(c) => tagged(self, c, serializer),
            Command::Cg(c) => tagged(self, c, serializer),
            Command::Video(c) => tagged(self, c, serializer),
            Command::Sequence(c) => tagged(self, c, serializer),
            Command::Set(c) => tagged(self, c, serializer),
            Command::Assert(c) => tagged(self, c, serializer),
            Command::Retract(c) => tagged(self, c, serializer),
            Command::Choice(c) => tagged(self, c, serializer),
            Command::Match(c) => tagged(self, c, serializer),
            Command::Hub(c) => tagged(self, c, serializer),
            Command::Jump(c) => tagged(self, c, serializer),
            Command::End(c) => tagged(self, c, serializer),
            Command::Barrier(c) => tagged(self, c, serializer),
            Command::Quest(c) => tagged(self, c, serializer),
            Command::On(c) => tagged(self, c, serializer),
            Command::Plugin(c) => tagged(self, c, serializer),
            Command::Entry(c) => tagged(self, c, serializer),
            Command::Accept(c) => tagged(self, c, serializer),
            Command::Beat(c) => tagged(self, c, serializer),
        }
    }
}

impl Command {
    /// The serialized `kind` — the name of the authored directive or tag that
    /// produces the record (dsl 0.37.0 §5.3).
    pub fn kind(&self) -> &'static str {
        match self {
            Command::Line(_) => "line",
            Command::Bg(_) => "bg",
            Command::Music(_) => "music",
            Command::Sfx(_) => "sfx",
            Command::Vfx(_) => "vfx",
            Command::Actor(_) => "actor",
            Command::Camera(_) => "camera",
            Command::Cg(_) => "cg",
            Command::Video(_) => "video",
            Command::Sequence(_) => "sequence",
            Command::Set(_) => "set",
            Command::Assert(_) => "assert",
            Command::Retract(_) => "retract",
            Command::Choice(_) => "choice",
            Command::Match(_) => "match",
            Command::Hub(_) => "hub",
            Command::Jump(_) => "jump",
            Command::End(_) => "end",
            Command::Barrier(_) => "barrier",
            Command::Quest(_) => "quest",
            Command::On(_) => "on",
            Command::Plugin(_) => "plugin",
            Command::Entry(_) => "entry",
            Command::Accept(_) => "accept",
            Command::Beat(_) => "beat",
        }
    }

    /// The normative `family` of the record's kind (dsl 0.37.0 §5.1).
    pub fn family(&self) -> Family {
        match self {
            Command::Line(_) => Family::Content,
            Command::Bg(_)
            | Command::Music(_)
            | Command::Sfx(_)
            | Command::Vfx(_)
            | Command::Actor(_)
            | Command::Camera(_)
            | Command::Cg(_)
            | Command::Video(_)
            | Command::Sequence(_) => Family::Staging,
            Command::Set(_) | Command::Assert(_) | Command::Retract(_) => Family::State,
            Command::Choice(_)
            | Command::Match(_)
            | Command::Hub(_)
            | Command::Jump(_)
            | Command::End(_)
            | Command::Barrier(_) => Family::Control,
            Command::Quest(_)
            | Command::On(_)
            | Command::Entry(_)
            | Command::Accept(_)
            | Command::Beat(_) => Family::Declaration,
            Command::Plugin(_) => Family::Plugin,
        }
    }

    /// The record's `position` slot (filled by the addressing pass).
    pub fn position_mut(&mut self) -> &mut String {
        match self {
            Command::Line(c) => &mut c.position,
            Command::Bg(c) => &mut c.position,
            Command::Music(c) => &mut c.position,
            Command::Sfx(c) => &mut c.position,
            Command::Vfx(c) => &mut c.position,
            Command::Actor(c) => &mut c.position,
            Command::Camera(c) => &mut c.position,
            Command::Cg(c) => &mut c.position,
            Command::Video(c) => &mut c.position,
            Command::Sequence(c) => &mut c.position,
            Command::Set(c) => &mut c.position,
            Command::Assert(c) => &mut c.position,
            Command::Retract(c) => &mut c.position,
            Command::Choice(c) => &mut c.position,
            Command::Match(c) => &mut c.position,
            Command::Hub(c) => &mut c.position,
            Command::Jump(c) => &mut c.position,
            Command::Barrier(c) => &mut c.position,
            Command::End(c) => &mut c.position,
            Command::Plugin(c) => &mut c.position,
            Command::Quest(c) => &mut c.position,
            Command::On(c) => &mut c.position,
            Command::Entry(c) => &mut c.position,
            Command::Accept(c) => &mut c.position,
            Command::Beat(c) => &mut c.position,
        }
    }

    /// Visit every control-flow target field (option/arm `target`s,
    /// `otherwise`, `converge`, jump `target`) — the addressing pass rewrites
    /// symbolic labels to concrete positions through this single seam.
    pub fn for_each_target(&mut self, f: &mut impl FnMut(&mut String)) {
        match self {
            Command::Jump(j) => f(&mut j.target),
            Command::Choice(c) => {
                for o in &mut c.options {
                    f(&mut o.target);
                }
                f(&mut c.converge);
            }
            Command::Match(m) => {
                for a in &mut m.arms {
                    f(&mut a.target);
                }
                if let Some(o) = &mut m.otherwise {
                    f(o);
                }
                f(&mut m.converge);
            }
            Command::Hub(c) => {
                for o in &mut c.options {
                    f(&mut o.target);
                }
                if let Some(r) = &mut c.on_return {
                    f(r);
                }
                f(&mut c.converge);
            }
            // Quest/On carry symbolic `body`/objective-`body` targets that
            // MUST be rewritten to concrete addrs (IR addendum §5) — kept
            // EXPLICIT rather than folding into the `_` wildcard below.
            Command::Quest(q) => {
                for o in &mut q.objectives {
                    if let Some(b) = &mut o.body {
                        f(b);
                    }
                }
            }
            Command::On(o) => f(&mut o.body),
            Command::Entry(e) => f(&mut e.body),
            Command::Beat(b) => f(&mut b.body),
            Command::Line(_)
            | Command::Bg(_)
            | Command::Music(_)
            | Command::Sfx(_)
            | Command::Vfx(_)
            | Command::Actor(_)
            | Command::Camera(_)
            | Command::Cg(_)
            | Command::Video(_)
            | Command::Sequence(_)
            | Command::Set(_)
            | Command::Assert(_)
            | Command::Retract(_)
            | Command::Barrier(_)
            | Command::End(_)
            | Command::Plugin(_)
            | Command::Accept(_) => {}
        }
    }

    /// The record's stamp, when it has one (`jump`/`barrier` do not).
    pub fn stamp_mut(&mut self) -> Option<&mut Stamp> {
        match self {
            Command::Line(c) => Some(&mut c.stamp),
            Command::Bg(c) => Some(&mut c.stamp),
            Command::Music(c) => Some(&mut c.stamp),
            Command::Sfx(c) => Some(&mut c.stamp),
            Command::Vfx(c) => Some(&mut c.stamp),
            Command::Actor(c) => Some(&mut c.stamp),
            Command::Camera(c) => Some(&mut c.stamp),
            Command::Cg(c) => Some(&mut c.stamp),
            Command::Video(c) => Some(&mut c.stamp),
            Command::Sequence(c) => Some(&mut c.stamp),
            Command::Set(c) => Some(&mut c.stamp),
            Command::Assert(c) => Some(&mut c.stamp),
            Command::Retract(c) => Some(&mut c.stamp),
            Command::Choice(c) => Some(&mut c.stamp),
            Command::Match(c) => Some(&mut c.stamp),
            Command::Hub(c) => Some(&mut c.stamp),
            Command::Plugin(c) => Some(&mut c.stamp),
            Command::Quest(c) => Some(&mut c.stamp),
            Command::On(c) => Some(&mut c.stamp),
            Command::Entry(c) => Some(&mut c.stamp),
            Command::Accept(c) => Some(&mut c.stamp),
            Command::Beat(c) => Some(&mut c.stamp),
            Command::End(c) => Some(&mut c.stamp),
            Command::Jump(_) | Command::Barrier(_) => None,
        }
    }

    /// `(position, authored directive)` of a record a directive lowered to —
    /// staging, `::end`, a plugin passthrough ([`Stamp::authored`]) — and
    /// of the match a guarded `::use` compiled to (dsl 0.26.0 §4).
    pub fn authored(&self) -> Option<(&str, &str)> {
        let (position, stamp) = match self {
            Command::Bg(c) => (&c.position, &c.stamp),
            Command::Music(c) => (&c.position, &c.stamp),
            Command::Sfx(c) => (&c.position, &c.stamp),
            Command::Vfx(c) => (&c.position, &c.stamp),
            Command::Actor(c) => (&c.position, &c.stamp),
            Command::Camera(c) => (&c.position, &c.stamp),
            Command::Cg(c) => (&c.position, &c.stamp),
            Command::Video(c) => (&c.position, &c.stamp),
            Command::Sequence(c) => (&c.position, &c.stamp),
            Command::End(c) => (&c.position, &c.stamp),
            Command::Plugin(c) => (&c.position, &c.stamp),
            Command::Match(c) => (&c.position, &c.stamp),
            _ => return None,
        };
        Some((position, stamp.authored.as_deref()?))
    }
}
