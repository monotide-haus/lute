//! Typed JSON IR (spec §4): tagged records with camelCase fields; only
//! relevant fields present (D3). Field DECLARATION ORDER is the serialized
//! order — part of the byte-stability contract; never reorder.

mod cel_env;
mod cel_pair;
mod command;
mod control;
mod envelope;
mod line;
mod lore;
mod meta;
mod plugin;
mod quest;
mod reward;
mod staging;
mod stamp;
mod state_ops;
mod state_table;
mod target;

pub(crate) use cel_env::CelNames;
pub use cel_env::{CelEnv, CelFunction, CelOverload, CelVariable};
pub use cel_pair::*;
pub use command::*;
pub use control::*;
pub use envelope::*;
pub(crate) use line::placeholder_from_interp;
pub use line::*;
pub use lore::*;
pub use meta::*;
pub use plugin::*;
pub use quest::*;
pub use reward::*;
pub use staging::*;
pub use stamp::*;
pub use state_ops::*;
pub use state_table::*;
pub use target::*;
