#!/bin/sh
# Loads the .deb files of the newest releases of every tool in the folder "tools".
# Each file must have been made by the release workflow of its own repository.
# Usage: load.sh FOLDER
set -eu

folder=$1
keep=5
mkdir -p "$folder"
for file in tools/*; do
  tool=${file#tools/}
  newest=$(cat "$file")
  versions=$(gh release list --repo "mekkyz/$tool" --exclude-drafts --exclude-pre-releases --limit "$keep" --json tagName --jq '.[].tagName')
  echo "$versions" | grep -qx "v$newest" || { echo "$tool v$newest is not released" >&2; exit 1; }
  for version in $versions; do
    gh release download "$version" --repo "mekkyz/$tool" --pattern '*.deb' --dir "$folder"
  done
  for package in "$folder/${tool}_"*.deb; do
    gh attestation verify "$package" --repo "mekkyz/$tool" --signer-workflow "mekkyz/$tool/.github/workflows/release.yml"
  done
done
