use std::fmt;

/// Structured error from a manifest schema conversion.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SchemaError {
    Enum(String),
    Fact(String),
    Write(String),
    Lowering(String),
    RewardTarget(String),
    RewardEffects(String),
    OccasionTarget(String),
    HostToken(String),
    /// 0.51.0 §4.1: a malformed `effects.raises` entry.
    Raise(String),
}
impl fmt::Display for SchemaError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let message = match self {
            Self::Enum(message)
            | Self::Fact(message)
            | Self::Write(message)
            | Self::Lowering(message)
            | Self::RewardTarget(message)
            | Self::RewardEffects(message)
            | Self::OccasionTarget(message)
            | Self::HostToken(message)
            | Self::Raise(message) => message,
        };
        f.write_str(message)
    }
}

impl std::error::Error for SchemaError {}

mod directives;
mod files;
mod host_tokens;
mod manifest;
mod occasions;
#[cfg(test)]
mod tests;
mod vocabulary;

pub use directives::{
    AttrDecl, BridgeRef, ComponentDecl, DirectiveDecl, DirectiveEffects, DirectiveState,
    FactEffect, FactEffectArg, FunctionDecl, FunctionReturn, Lowering, OpBy, RaiseDecl,
    RaiseTargetDecl, SlotDecl, WriteDecl, WriteValue, BUILTIN_LOWERING_HOOKS,
    DIRECTIVE_TEXT_CODE_ATTR, WRITE_OPS,
};
pub use files::{
    BridgeFile, DefsFile, DirectivesFile, EnumDecl, EnumsFile, EventsFile, FrontmatterDecl,
    FrontmatterFile, FunctionsFile, LintsFile, ProvidersFile, StampAttrEntry, StampAttrsFile,
    StateFile,
};
pub use host_tokens::{HostTokenBody, HostTokenDecl, HostTokenType, HostTokensFile, CORE_PLUGIN};
pub use manifest::{
    AssetKindDecl, AssetKindsFile, AssetMatch, AssetResolve, AssetSegment, Depends, OptionDecl,
    PluginManifest,
};
pub use occasions::{
    OccasionBody, OccasionDecl, OccasionJudge, OccasionSelect, OccasionTarget, OccasionsFile,
    RaisedBy,
};
pub use vocabulary::{
    AcceptEffect, BridgeCapability, CastBody, CastFile, CastMember, DefDecl, DefParam, EventDecl,
    ProviderDecl, RewardEffects, RewardKindBody, RewardKindDecl, RewardKindsFile, RewardTarget,
    StateShape, StateTemplate, REWARD_TARGET_ATTR,
};
