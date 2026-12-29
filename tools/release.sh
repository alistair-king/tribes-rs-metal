#!/bin/sh
# Pack the program as target/app/Tribes.app and a ZIP file next to it, for
# players without Rust. Publishes nothing. Apple Silicon only.
set -e
cd "$(dirname "$0")/.."
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
out=target/app
app=$out/Tribes.app
zip=$out/Tribes-$version-apple-silicon.zip
# The window needs macOS 14.
export MACOSX_DEPLOYMENT_TARGET=14.0
# The names of folders on this computer are nobody's business.
export RUSTFLAGS="--remap-path-prefix=$PWD=tribes2-rs --remap-path-prefix=$HOME=home"
cargo build --locked --release --target aarch64-apple-darwin --target-dir $out/build -p tribes
rm -rf "$app" "$zip"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp $out/build/aarch64-apple-darwin/release/tribes "$app/Contents/MacOS/tribes"
strip -x "$app/Contents/MacOS/tribes"
if grep -aq "$HOME" "$app/Contents/MacOS/tribes"; then
    echo "The program contains names of folders on this computer." >&2
    exit 1
fi
cp LICENSE THIRD-PARTY.md "$app/Contents/Resources/"
# The licences of the libraries want to go along with the program.
cargo tree --locked -p tribes -e normal --target aarch64-apple-darwin --prefix none -f '{p}|{l}' |
    sed 's/ (\*)$//' | sort -u | grep -v '(/' | while IFS='|' read -r name licence; do
    folder=$(echo "$name" | sed 's/ (proc-macro)//; s/ v/-/')
    printf '\n==== %s: %s\n\n' "$name" "$licence"
    found=0
    for text in "${CARGO_HOME:-$HOME/.cargo}"/registry/src/*/"$folder"/LICEN[CS]E*; do
        [ -f "$text" ] && cat "$text" && found=1
    done
    [ $found = 1 ] || echo "No licence text for $name" >&2
done >"$app/Contents/Resources/LIBRARIES.txt"
cat >"$app/Contents/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleName</key><string>Tribes</string>
<key>CFBundleIdentifier</key><string>io.github.alistair-king.tribes2-rs</string>
<key>CFBundleExecutable</key><string>tribes</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleShortVersionString</key><string>$version</string>
<key>CFBundleVersion</key><string>$version</string>
<key>LSMinimumSystemVersion</key><string>14.0</string>
<key>LSApplicationCategoryType</key><string>public.app-category.games</string>
<key>NSHighResolutionCapable</key><true/>
<key>NSLocalNetworkUsageDescription</key><string>To find and join games in your local network.</string>
</dict></plist>
EOF
# Without an account at Apple. macOS wants at least this.
codesign --force --sign - "$app"
codesign --verify --strict "$app"
ditto -c -k --keepParent "$app" "$zip"
ls -lh "$zip"
shasum -a 256 "$zip"
