pub mod assemble;
pub mod asset;
pub mod bindings;
mod bridges;
pub mod clock;
pub mod constraints;
pub mod core;
pub mod deps;
pub mod diagnostic_levels;
pub mod entities;
pub mod fact;
pub mod glob;
pub mod ident;
pub mod lint;
pub mod loader;
pub mod permissions;
pub mod project;
pub mod provider;
pub mod raises;
pub mod relations;
pub mod reserved;
pub mod resolve;
pub mod schema;
pub mod season;
pub mod semantics;
pub mod snapshot;
pub mod stamps;
pub mod suggest;
pub mod text;
pub mod types;
pub mod validate;
pub mod yaml_text;
pub use permissions::{PermissionSet, Permissions};
pub use types::*;

/// An I/O failure in the words of a sentence that already names the path —
/// `no such file or directory` — without the platform's ` (os error 2)`.
pub fn io_reason(e: &std::io::Error) -> String {
    let text = e.to_string();
    let text = match text.rfind(" (os error ") {
        Some(at) if text.ends_with(')') => &text[..at],
        _ => &text,
    };
    let mut chars = text.chars();
    chars
        .next()
        .map_or_else(String::new, |c| c.to_lowercase().chain(chars).collect())
}

/// `base` joined with `rel`, a path as a manifest writes it (with `/`), in the
/// platform's separator only: Windows opens a path that mixes `\` and `/`, but
/// every diagnostic naming the file would print both.
pub fn join_authored(base: &std::path::Path, rel: &str) -> std::path::PathBuf {
    if cfg!(windows) {
        base.join(rel.replace('/', "\\"))
    } else {
        base.join(rel)
    }
}

#[cfg(test)]
mod tests {
    #[test]
    #[expect(
        clippy::disallowed_methods,
        reason = "reads a missing path for its I/O error"
    )]
    fn io_reason_drops_the_os_error_number() {
        let e = std::fs::read("/definitely/not/here/lute").unwrap_err();
        let reason = if cfg!(windows) {
            "the system cannot find the path specified."
        } else {
            "no such file or directory"
        };
        assert_eq!(super::io_reason(&e), reason);
    }
}
