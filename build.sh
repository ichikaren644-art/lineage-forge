#!/usr/bin/env bash
set -euo pipefail

# Build the Rust engine to WebAssembly and assemble the dist/ folder.
# Requirements: rust toolchain + wasm32-unknown-unknown target + wasm-bindgen-cli

ROOT="$(cd "$(dirname "$0")" && pwd)"
cd "$ROOT"

echo "==> Building Rust engine (wasm32-unknown-unknown, release)"
cargo build --manifest-path engine/Cargo.toml --target wasm32-unknown-unknown --release

echo "==> Generating JS bindings with wasm-bindgen"
mkdir -p web/pkg
${WASM_BINDGEN:-wasm-bindgen} \
  --target web \
  --out-dir web/pkg \
  --out-name lineage_engine \
  engine/target/wasm32-unknown-unknown/release/lineage_engine.wasm

echo "==> Assembling dist/"
rm -rf dist
mkdir -p dist
cp -r web/* dist/

echo "==> Done. dist/ is ready (serve with any static file server)."
