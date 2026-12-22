//! Screen documents (`kind: screen`): the check of a component tree and the
//! typed tree it resolves to.
//!
//! [`resolve_screen`] is the one reader of a screen body. It judges every
//! node, attribute, row, action and condition against the active plugins'
//! components and the declared `data.*`, reports every fault it finds, and
//! returns a [`ScreenTree`] only when there is none. Nothing after it looks at
//! attribute text again.
//!
//! - `nodes`: the walk over children, `<match>` and the root;
//! - `component`: one component or row, its attributes, slots and rows;
//! - `value`: attribute values, `{{…}}` and data paths;
//! - `action`: `action` calls and `::check`;
//! - `condition`: `when`, `<match subject>` and `@def` expansion.

mod action;
mod component;
mod condition;
mod nodes;
mod tree;
mod value;

pub use tree::{
    DataPath, FormatPart, ScreenAction, ScreenArm, ScreenCall, ScreenCheck, ScreenComponent,
    ScreenNode, ScreenTree, ScreenValue,
};

use std::collections::BTreeMap;

use lute_core_span::{Diagnostic, Layer, Severity, Span};
use lute_manifest::provider::ProviderSet;
use lute_manifest::snapshot::CapabilitySnapshot;
use lute_manifest::types::Type;
use lute_syntax::ast::Document;

use crate::cel_expand::DefTable;
use crate::check::{CheckInput, FoldedEnv};
use crate::Ctx;

/// `E-SCREEN-ROOT`: a screen document that does not always show exactly one
/// root component.
pub const E_SCREEN_ROOT: &str = "E-SCREEN-ROOT";
/// `E-UNKNOWN-COMPONENT`: a tag no active plugin declares as a component.
pub const E_UNKNOWN_COMPONENT: &str = "E-UNKNOWN-COMPONENT";
/// `E-SCREEN-CHILD`: children a component cannot hold as written.
pub const E_SCREEN_CHILD: &str = "E-SCREEN-CHILD";
/// `E-SCREEN-CONTENT`: a story construct in a screen document.
pub const E_SCREEN_CONTENT: &str = "E-SCREEN-CONTENT";
/// `E-ACTION-SHAPE`: an `action` (or a check's `call`) that is not one call of
/// an admitted form.
pub const E_ACTION_SHAPE: &str = "E-ACTION-SHAPE";
/// `E-SCREEN-ID-DUP`: one `id` on two components that can be shown together.
pub const E_SCREEN_ID_DUP: &str = "E-SCREEN-ID-DUP";

/// The catalog function that joins text and bindings into one string. Text
/// around a `{{path}}` needs it, so a catalog without it takes none.
pub const FORMAT_FUNCTION: &str = "formatString";

const E_ATTR_TYPE: &str = "E-ATTR-TYPE";
const E_MISSING_ATTR: &str = "E-MISSING-ATTR";
const E_UNDECLARED: &str = "E-UNDECLARED";
const E_UNKNOWN_ATTR: &str = "E-UNKNOWN-ATTR";

/// Check the body of a screen document and resolve it. The tree is `Some` only
/// when no error was found. CEL that does not parse in a `when`, a
/// `<match subject>` or an `@def` attribute is `check`'s `E-CEL-PARSE`: here it
/// only withholds the tree.
pub fn resolve_screen(
    doc: &Document,
    folded: &FoldedEnv,
    input: &CheckInput,
) -> (Option<ScreenTree>, Vec<Diagnostic>) {
    let mut resolver = Resolver {
        snapshot: input.snapshot(),
        providers: input.providers(),
        folded,
        item: Item::Outside,
        ids: BTreeMap::new(),
        diags: Vec::new(),
        incomplete: false,
    };
    let root = resolver.root(doc);
    let whole =
        !resolver.incomplete && !resolver.diags.iter().any(|d| d.severity == Severity::Error);
    (
        root.filter(|_| whole).map(|root| ScreenTree { root }),
        resolver.diags,
    )
}

/// What `item` reads at the current position.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Item<'a> {
    /// Not under `each`.
    Outside,
    /// The row type of the list the enclosing `each` names.
    Row(&'a Type),
    /// Under an `each` whose list is itself at fault, so its rows are not
    /// judged.
    Unknown,
}

/// The state of one [`resolve_screen`] walk.
pub(crate) struct Resolver<'a> {
    snapshot: &'a CapabilitySnapshot,
    providers: &'a ProviderSet,
    folded: &'a FoldedEnv,
    item: Item<'a>,
    /// Every authored id that can be shown together with the current node,
    /// with its line.
    ids: BTreeMap<String, u32>,
    diags: Vec<Diagnostic>,
    /// Something could not be resolved for a fault another pass reports.
    incomplete: bool,
}

impl<'a> Resolver<'a> {
    fn report(&mut self, code: &str, message: String, span: Span) {
        self.diags.push(Diagnostic {
            code: code.to_string(),
            severity: Severity::Error,
            message,
            evidence: None,
            span,
            layer: Layer::Staging,
            fixits: Vec::new(),
            provenance: None,
            covered: Vec::new(),
            related: Vec::new(),
        });
    }

    /// Take over what another check found; whether an error is among it.
    fn take(&mut self, found: Vec<Diagnostic>) -> bool {
        let error = found.iter().any(|d| d.severity == Severity::Error);
        self.diags.extend(found);
        error
    }

    /// The context of a slot outside any `$` scope: a screen has none.
    fn ctx(&self) -> Ctx<'a> {
        Ctx {
            env: &self.folded.env,
            in_match: false,
            match_subject: None,
        }
    }

    fn defs(&self) -> DefTable<'a> {
        DefTable {
            bodies: &self.folded.def_bodies,
            params: &self.folded.env.def_params,
        }
    }
}
