#!/usr/bin/env bash
# Bygger salmestar-wasm til crates/salmestar-wasm/pkg/ (target «web»: brukes av nettleser og, via initSync, av Node-testen).
# Krever målet wasm32-unknown-unknown og wasm-bindgen-cli i samme versjon som workspacen (se rot-Cargo.toml).
set -euo pipefail
cd "$(dirname "$0")/../.."
cargo build --target wasm32-unknown-unknown --release -p salmestar-wasm
wasm-bindgen --target web --out-dir crates/salmestar-wasm/pkg --out-name salmestar_wasm \
  target/wasm32-unknown-unknown/release/salmestar_wasm.wasm
ls -l crates/salmestar-wasm/pkg/salmestar_wasm_bg.wasm
