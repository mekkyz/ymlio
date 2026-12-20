#!/usr/bin/env bash
# Tells mekkyz/homebrew-tap or mekkyz/apt about a new version.
# Usage: other-repository.sh REPOSITORY VERSION FOLDER_WITH_FILES CHECKOUT
set -euo pipefail

repository=$1 version=$2 files=$3 checkout=$4

case $repository in
  homebrew-tap)
    work=$(mktemp -d)
    python3 "$(dirname "$0")/store-files.py" "$version" "$files/checksums.txt" "$work"
    mkdir -p "$checkout/Formula" "$checkout/bucket"
    cp "$work/Formula/ymlio.rb" "$checkout/Formula/"
    cp "$work/bucket/ymlio.json" "$checkout/bucket/"
    ;;
  apt)
    mkdir -p "$checkout/tools"
    echo "$version" > "$checkout/tools/ymlio"
    ;;
  *) echo "unknown repository $repository" >&2; exit 2 ;;
esac

cd "$checkout"
git add -A
if git diff --cached --quiet; then echo "nothing new"; exit 0; fi
git -c user.name="github-actions[bot]" -c user.email="41898282+github-actions[bot]@users.noreply.github.com" commit -m "ymlio $version"
git push
