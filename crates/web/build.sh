#!/bin/sh
# Build the page into target/web. Needs the Rust target wasm32-unknown-unknown
# and wasm-bindgen, whose version has to be the one in Cargo.toml:
#   cargo install wasm-bindgen-cli --version 0.2.131 --locked --root target/tools
set -e
cd "$(dirname "$0")/../.."
# The names of folders on this computer are nobody's business.
export RUSTFLAGS="--remap-path-prefix=$PWD=tribes2-rs --remap-path-prefix=$HOME=home"
cargo build --locked --profile web -p tribes-web --lib --target wasm32-unknown-unknown
rm -rf target/web
mkdir -p target/web/new
cp crates/web/www/*.js crates/web/www/*.css target/web/new/
PATH="$PWD/target/tools/bin:$PATH" wasm-bindgen --target web --out-dir target/web/new \
    target/wasm32-unknown-unknown/web/tribes_web.wasm
# Browsers keep old files even when a page is loaded again, so what changes gets
# another address.
version=$(cat target/web/new/* | shasum | cut -c1-12)
mv target/web/new "target/web/$version"
tools/licences.sh tribes-web wasm32-unknown-unknown >target/web/licences.txt
for page in crates/web/www/*.html; do
    sed "s|src=\"|src=\"$version/|; s|\(rel=\"stylesheet\" href=\"\)|\1$version/|" "$page" >"target/web/$(basename "$page")"
done
