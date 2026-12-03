#!/usr/bin/env bash
# Build the browser package: crates/silbot-wasm -> web/pkg/ (silbot_wasm.js + silbot_wasm_bg.wasm).
# Needs: rustup target add wasm32-unknown-unknown
#        cargo install wasm-bindgen-cli --version 0.2.100 --locked
set -euo pipefail
repo="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$repo"
# simd128: WebAssembly SIMD (Chrome 91+, Firefox 89+, Safari 16.4+).
# remap: keep the build machine's paths out of the shipped binary.
export RUSTFLAGS="${RUSTFLAGS:-} -C target-feature=+simd128 --remap-path-prefix=$repo=/silbot --remap-path-prefix=${CARGO_HOME:-$HOME/.cargo}=/cargo"
# --remove-name-section drops ~150 KB of function names that only a debugger reads. opt-level "s"
# would save another 20% but is kept off: in CCM it ran some algorithms 2.5-3x slower (3 Dec 2026).
cargo build -p silbot-wasm --target wasm32-unknown-unknown --release
mkdir -p web/pkg
wasm-bindgen "${CARGO_TARGET_DIR:-target}/wasm32-unknown-unknown/release/silbot_wasm.wasm" \
  --target web --out-dir web/pkg --no-typescript --remove-name-section
# Build id from the package's contents. The page loads the package with ?v=<id>,
# so a browser can never pair new page code with a cached old WASM binary.
id=$( (cat web/pkg/silbot_wasm_bg.wasm web/pkg/silbot_wasm.js) | { sha256sum 2>/dev/null || shasum -a 256; } | cut -c1-16)
printf '{"id":"%s"}\n' "$id" > web/pkg/build.json
# index.html preloads the package under its build id.
node scripts/preload.mjs
ls -lh web/pkg
