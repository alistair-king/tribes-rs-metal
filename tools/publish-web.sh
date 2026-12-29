#!/bin/sh
# Build the page for browsers and put it on GitHub Pages. The branch gh-pages
# only holds the finished page, without earlier ones.
set -e
cd "$(dirname "$0")/.."
if [ -n "$(git status --porcelain)" ]; then
    echo "Commit your changes first, so that everyone can see what the page is made from." >&2
    exit 1
fi
crates/web/build.sh
page=target/pages
rm -rf $page
cp -R target/web $page
# These are for tests.
rm -f $page/probe.html $page/*/probe*.js $page/*/*.d.ts
# Otherwise GitHub leaves out some names.
touch $page/.nojekyll
if grep -raq "$HOME" $page; then
    echo "The page contains names of folders on this computer." >&2
    exit 1
fi
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
export GIT_INDEX_FILE="$PWD/target/pages.index"
rm -f "$GIT_INDEX_FILE"
git --work-tree=$page add --all --force .
commit=$(git commit-tree "$(git write-tree)" -m "Page of version $version, made from $(git rev-parse --short HEAD)")
git push --force origin "$commit:refs/heads/gh-pages"
