<!-- Generated from rust-coding-rules.json by scripts/render-docs-tables.py. Do not edit by hand; regenerate with `python3 scripts/render-docs-tables.py`. -->

# Rust coding rules data

## Decisions

| Topic | Decision |
| --- | --- |
| <a id="decision-lints"></a>Lints | Lints are declared once in `[workspace.lints]`, and every crate sets `lints.workspace = true`. `clippy.toml` holds the lint configuration. The pedantic group is not enabled as a whole; the lints listed in §1 are. CI keeps `-D warnings`. |
| <a id="decision-module-files"></a>Module files | `foo/mod.rs` is used for every module that has submodules. `foo.rs` next to `foo/` is not. |
| <a id="decision-visibility"></a>Visibility | Three levels: private, `pub(crate)`, `pub`. `pub(super)` and `pub(in …)` are not used. |
| <a id="decision-error-types"></a>Error types | Author mistakes are `Diagnostic`s. Rust error types are typed, per failure domain, and implement `std::error::Error`. A `pub fn` does not return `Result<_, String>`. No `anyhow` or `thiserror`. |
| <a id="decision-panics"></a>Panics | A panic means a bug. Code outside tests does not call `unwrap()`. `expect` and `unreachable!` say why the failure cannot happen. No new `catch_unwind`. |
| <a id="decision-newtypes"></a>Newtypes | A newtype is required when values can be confused, when a value carries an invariant, or when a value carries a unit. Wire bytes do not change. |
| <a id="decision-hir-fold"></a>HIR / Fold | There is no HIR and no Fold pass in 0.49.1. AST passes keep rewriting the tree in place. A traversal of every slot goes through `lute_syntax::walk`. |

## Measured lint cost

| Lint | Source | src | tests | Autofix |
| --- | --- | --- | --- | --- |
| <a id="enabled-lint-semicolon-if-nothing-returned"></a>`semicolon_if_nothing_returned` | pedantic | 109 | 2 | yes |
| <a id="enabled-lint-wildcard-imports"></a>`wildcard_imports` | Google, MS M-NO-GLOB-REEXPORTS | 107 | 0 | yes |
| <a id="enabled-lint-cast-possible-truncation"></a>`cast_possible_truncation` | §5 panic policy | 97 | 12 |  |
| <a id="enabled-lint-map-unwrap-or"></a>`map_unwrap_or` | pedantic | 84 | 17 | 97 of 101 |
| <a id="enabled-lint-missing-debug-implementations"></a>`missing_debug_implementations` | MS M-PUBLIC-DEBUG | 82 | 0 |  |
| <a id="enabled-lint-disallowed-methods-for-each"></a>`disallowed_methods` (`for_each`) | Google, Ed Page F-COMBINATOR | 80 | 16 |  |
| <a id="enabled-lint-redundant-closure-for-method-calls"></a>`redundant_closure_for_method_calls` | pedantic | 77 | 30 | yes |
| <a id="enabled-lint-clone-on-ref-ptr"></a>`clone_on_ref_ptr` | MS M-AVOID-WRAPPERS | 42 | 0 |  |
| <a id="enabled-lint-allow-attributes-without-reason"></a>`allow_attributes_without_reason` | MS M-LINT-OVERRIDE-EXPECT | 34 | 2 |  |
| <a id="enabled-lint-allow-attributes"></a>`allow_attributes` | MS M-LINT-OVERRIDE-EXPECT | 33 | 1 | yes |
| <a id="enabled-lint-redundant-imports"></a>`redundant_imports` | MS | 31 | 4 |  |
| <a id="enabled-lint-cast-lossless"></a>`cast_lossless` | pedantic | 27 | 4 | yes |
| <a id="enabled-lint-cast-possible-wrap"></a>`cast_possible_wrap` | §5 panic policy | 27 | 1 |  |
| <a id="enabled-lint-renamed-function-params"></a>`renamed_function_params` | MS | 27 | 0 |  |
| <a id="enabled-lint-assertions-on-result-states"></a>`assertions_on_result_states` | MS | 23 | 5 | yes |
| <a id="enabled-lint-cast-sign-loss"></a>`cast_sign_loss` | §5 panic policy | 21 | 0 |  |
| <a id="enabled-lint-unnested-or-patterns"></a>`unnested_or_patterns` | pedantic | 20 | 4 | yes |
| <a id="enabled-lint-deref-by-slicing"></a>`deref_by_slicing` | MS | 16 | 0 | yes |
| <a id="enabled-lint-manual-let-else"></a>`manual_let_else` | pedantic | 16 | 1 |  |
| <a id="enabled-lint-unneeded-field-pattern"></a>`unneeded_field_pattern` | MS | 14 | 0 |  |
| <a id="enabled-lint-map-err-ignore"></a>`map_err_ignore` | MS M-FROM-ERROR | 12 | 3 |  |
| <a id="enabled-lint-implicit-clone"></a>`implicit_clone` | pedantic | 10 | 2 | yes |
| <a id="enabled-lint-unwrap-used-production-job"></a>`unwrap_used` (production job) | Google, MS M-PANIC-ON-BUG | 9 | — |  |
| <a id="enabled-lint-explicit-iter-loop"></a>`explicit_iter_loop` | pedantic | 8 | 0 | yes |
| <a id="enabled-lint-self-named-module-files"></a>`self_named_module_files` | Ed Page P-MOD | 8 | 0 |  |
| <a id="enabled-lint-if-then-some-else-none"></a>`if_then_some_else_none` | MS | 7 | 0 | yes |
| <a id="enabled-lint-uninlined-format-args"></a>`uninlined_format_args` | pedantic | 7 | 7 | yes |
| <a id="enabled-lint-enum-glob-use"></a>`enum_glob_use` | Google | 3 | 0 | yes |
| <a id="enabled-lint-needless-for-each"></a>`needless_for_each` | Google | 3 | 0 |  |
| <a id="enabled-lint-redundant-type-annotations"></a>`redundant_type_annotations` | MS | 2 | 2 |  |
| <a id="enabled-lint-cloned-instead-of-copied"></a>`cloned_instead_of_copied` | pedantic | 1 | 0 | yes |
| <a id="enabled-lint-unnecessary-safety-comment"></a>`unnecessary_safety_comment` | MS M-UNSAFE | 1 | 0 |  |
| <a id="enabled-lint-unused-result-ok"></a>`unused_result_ok` | MS | 0 | 16 |  |
| <a id="enabled-lint-redundant-clone"></a>`redundant_clone` | shared Rust guide (nursery) | 58 | 45 | yes |
| <a id="enabled-lint-unsafe-code-and-the-remaining-lints-in-the-block"></a>`unsafe_code` and the remaining lints in the block | MS M-UNSAFE | 0 | 0 |  |

## Not enabled, and why

| Lint or group | Sites | Reason |
| --- | --- | --- |
| <a id="declined-lint-pedantic"></a>`clippy::pedantic` as a group | 4,632 production, all candidate lints | Most of the count is the lints below. The useful pedantic lints are enabled one by one above. |
| <a id="declined-lint-indexing-slicing"></a>`indexing_slicing` | 1,070 production | Compiler code indexes vectors whose bounds the code itself establishes. Replacing those indexes with `get(..).expect(..)` adds noise without finding bugs. |
| <a id="declined-lint-must-use-candidate"></a>`must_use_candidate` | 855 | The crates have no external consumers (§4). The cost does not pay. |
| <a id="declined-lint-too_long_first_doc_paragraph"></a>`too_long_first_doc_paragraph` | 702 | Rustdoc is not published, and the long crate docs are deliberate. |
| <a id="declined-lint-format-push-string"></a>`format_push_string` | 196 | The fix, `write!` into a `String`, returns a `Result` that §5 would then require an `expect` for. Hot spots are handled by profiling, not by a lint. |
| <a id="declined-lint-expect-used-panic-unreachable"></a>`expect_used`, `panic`, `unreachable` | 65 / 3 / 30 production | These are the sanctioned panic forms (§5). |
| <a id="declined-lint-cast-precision-loss"></a>`cast_precision_loss` | 50 production | Integer-to-float conversions feed metrics and numeric values. The dangerous directions, float-to-int and narrowing, are already covered by `cast_possible_truncation`, `cast_possible_wrap` and `cast_sign_loss`. |
| <a id="declined-lint-missing-errors-doc-missing-panics-doc"></a>`missing_errors_doc`, `missing_panics_doc` | 98 / 13 | The crates are internal. Error and panic conditions are documented where they are not obvious. |
| <a id="declined-lint-cargo"></a>`clippy::cargo` | 309 | Crates are not published to crates.io (§4); the lints are about crates.io metadata. |
| <a id="declined-lint-mod-module-files"></a>`mod_module_files` | — | The opposite of §2. |

## Panics, expect, and unwrap policy

| Situation | Response |
| --- | --- |
| <a id="panic-rule-author-input-source-project-declarations-plugin"></a>Author input: source, project declarations, plugin manifests, bridge YAML | A `Diagnostic`. Never a panic. D11's "parser never panics on arbitrary input" property test stays the guard. |
| <a id="panic-rule-input-from-outside-the-toolchain-an-ir-artifact"></a>Input from outside the toolchain: an IR artifact read by `lute-runtime`, a host or bridge message, a file system error | An `Err` of a typed error (§4). |
| <a id="panic-rule-a-broken-internal-invariant-that-is-a-bug"></a>A broken internal invariant, that is, a bug | A panic with a message that states the invariant. |
| <a id="panic-rule-tests"></a>Tests | `unwrap()` is fine. |
