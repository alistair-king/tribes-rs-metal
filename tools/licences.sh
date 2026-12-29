#!/bin/sh
# licences.sh PACKAGE TARGET: our licence, and those of all libraries that a
# program contains. They want to go along with it.
set -e
cd "$(dirname "$0")/.."
cat LICENSE THIRD-PARTY.md
cargo tree --locked -p "$1" -e normal --target "$2" --prefix none -f '{p}|{l}' |
    sed 's/ (\*)$//' | sort -u | grep -v '(/' | while IFS='|' read -r name licence; do
    folder=$(echo "$name" | sed 's/ (proc-macro)//; s/ v/-/')
    printf '\n==== %s: %s\n\n' "$name" "$licence"
    found=0
    for text in "${CARGO_HOME:-$HOME/.cargo}"/registry/src/*/"$folder"/LICEN[CS]E*; do
        [ -f "$text" ] && cat "$text" && found=1
    done
    [ $found = 1 ] || echo "No licence text for $name" >&2
done
