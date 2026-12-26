#!/usr/bin/env bash
# Pushes a new version to mekkyz/apt. Usage: other-repository.sh VERSION CHECKOUT
set -euo pipefail

version=$1 checkout=$2

cd "$checkout"
mkdir -p tools
echo "$version" > tools/confq
git add -A
if git diff --cached --quiet; then echo "nothing new"; exit 0; fi
git -c user.name="github-actions[bot]" -c user.email="41898282+github-actions[bot]@users.noreply.github.com" commit -m "confq $version"
git push
