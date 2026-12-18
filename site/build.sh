#!/bin/sh
# Builds the website into dist/.
set -eu
cd "$(dirname "$0")/.."
rm -rf dist
cargo build --locked -p murulang-web --profile web --target wasm32-unknown-unknown "$@"
cargo run --locked -p murulang-site "$@"
cp target/wasm32-unknown-unknown/web/murulang_web.wasm dist/compiler.wasm
