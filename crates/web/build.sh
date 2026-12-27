#!/bin/sh
# Build the page into target/web. Needs the Rust target wasm32-unknown-unknown
# and wasm-bindgen, whose version has to be the one in Cargo.toml:
#   cargo install wasm-bindgen-cli --version 0.2.131 --locked --root target/tools
set -e
cd "$(dirname "$0")/../.."
cargo build --locked --profile web -p tribes-web --lib --target wasm32-unknown-unknown
rm -rf target/web
mkdir -p target/web
cp crates/web/www/* target/web/
PATH="$PWD/target/tools/bin:$PATH" wasm-bindgen --target web --out-dir target/web \
    target/wasm32-unknown-unknown/web/tribes_web.wasm
