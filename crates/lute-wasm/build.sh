#!/usr/bin/env bash
# Rebuild the playground's WebAssembly, packages/website/public/playground/pkg.
# Run it when the version or the checker changes; smoke.mjs fails while the
# committed files are of another version. Needs the wasm32-unknown-unknown
# target and the wasm-bindgen CLI of the version Cargo.lock pins.
set -euo pipefail
cd "$(dirname "$0")/../.."
target=${CARGO_TARGET_DIR:-target}
out=packages/website/public/playground/pkg
# Stripping drops the section that names the features wasm-bindgen reads, so the
# function names, half of the file, are removed by wasm-bindgen instead. Built for
# size, since every visitor of the page downloads it.
CARGO_PROFILE_RELEASE_STRIP=none CARGO_PROFILE_RELEASE_OPT_LEVEL=s \
  cargo build --locked --release -p lute-wasm --target wasm32-unknown-unknown
rm -rf "$out"
wasm-bindgen "$target/wasm32-unknown-unknown/release/lute_wasm.wasm" --target web --remove-name-section \
  --out-dir "$out"
bun crates/lute-wasm/smoke.mjs
