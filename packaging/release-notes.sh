#!/bin/sh
# Prints the part of CHANGELOG.md for one version: release-notes.sh 1.2.3
set -eu
notes=$(awk -v start="## $1," '/^## /{on = index($0, start) == 1; next} on' "$(dirname "$0")/../CHANGELOG.md")
[ -n "$notes" ] || { echo "CHANGELOG.md has nothing about $1" >&2; exit 1; }
printf '%s\n' "$notes" | sed "s|](docs/|](https://github.com/mekkyz/confq/blob/v$1/docs/|g"
