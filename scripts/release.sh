#!/bin/sh
# Prepares a release: bumps the version, writes CHANGELOG.md, commits and tags.
# Pushing the tag (the last thing it prints) is what starts the release workflow.
#
#   scripts/release.sh 0.2.0
set -eu
cd "$(dirname "$0")/.."

version=${1:?usage: scripts/release.sh <version>, e.g. 0.2.0}
case $version in v*) echo "Give the version without a leading v" >&2; exit 1 ;; esac
command -v git-cliff >/dev/null || { echo "Install git-cliff first: brew install git-cliff" >&2; exit 1; }
[ -z "$(git status --porcelain)" ] || { echo "Commit or stash your changes first" >&2; exit 1; }
[ "$(git branch --show-current)" = main ] || { echo "Release from main" >&2; exit 1; }

sed -i '' "s/^version = \".*\"/version = \"$version\"/" Cargo.toml
cargo check --quiet
git-cliff --tag "v$version" --output CHANGELOG.md
git add Cargo.toml Cargo.lock CHANGELOG.md
git commit -m "Release v$version"
git tag -a "v$version" -m "Nagi $version"

echo "Tagged v$version. Review it, then publish with:"
echo "  git push --atomic origin main v$version"
