#!/usr/bin/env bash
# Bygger pitch-wasm til `pkg/`:
#   pkg/pitch_wasm_bg.wasm   – WASM-modulen (lastes av hovedtråden og sendes til workleten)
#   pkg/pitch-worklet.js     – prelude + wasm-bindgen-glue (no-modules) + prosessor, én fil
# Krever: rustup-målet wasm32-unknown-unknown og wasm-bindgen-cli 0.2.130 (lik `wasm-bindgen` i Cargo.lock).
set -euo pipefail
cd "$(dirname "$0")"
ROOT="$(cd ../.. && pwd)"

cargo build --release --target wasm32-unknown-unknown -p pitch-wasm --manifest-path "$ROOT/Cargo.toml"
rm -rf pkg
wasm-bindgen --target no-modules --no-typescript --out-dir pkg --out-name pitch_wasm \
  "$ROOT/target/wasm32-unknown-unknown/release/pitch_wasm.wasm"
if command -v wasm-opt >/dev/null 2>&1; then
  wasm-opt -Oz --enable-bulk-memory --enable-sign-ext --enable-mutable-globals --enable-nontrapping-float-to-int \
    pkg/pitch_wasm_bg.wasm -o pkg/pitch_wasm_bg.wasm
fi
cat worklet/prelude.js pkg/pitch_wasm.js worklet/processor.js > pkg/pitch-worklet.js
rm pkg/pitch_wasm.js
ls -l pkg
