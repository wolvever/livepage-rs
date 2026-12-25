#!/bin/sh
set -eu
cargo build --lib --release --target wasm32-unknown-unknown
wasm-bindgen --target web --out-dir web/pkg --out-name livepage \
    "${CARGO_TARGET_DIR:-target}/wasm32-unknown-unknown/release/livepage_rs.wasm"
node_modules/.bin/esbuild web/sfc.mjs --bundle --minify --format=esm --outfile=web/pkg/sfc.js
