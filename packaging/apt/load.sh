#!/bin/sh
# Downloads the .deb files of the newest releases of every tool in "tools". Usage: load.sh FOLDER
set -eu

folder=$1
keep=5
mkdir -p "$folder"
for file in tools/*; do
  tool=${file#tools/}
  newest=$(cat "$file")
  versions=$(gh release list --repo "mekkyz/$tool" --exclude-drafts --exclude-pre-releases --limit "$keep" --json tagName --jq '.[].tagName')
  echo "$versions" | grep -qx "v$newest" || { echo "$tool v$newest is not released" >&2; exit 1; }
  # version 1.3 and older are packages of ymlio
  [ "$tool" != confq ] || versions=$(echo "$versions" | awk -F '[v.]' '$2 > 1 || $3 >= 4')
  for version in $versions; do
    gh release download "$version" --repo "mekkyz/$tool" --pattern "${tool}_*.deb" --dir "$folder"
  done
  for package in "$folder/${tool}_"*.deb; do
    gh attestation verify "$package" --repo "mekkyz/$tool" --signer-workflow "mekkyz/$tool/.github/workflows/release.yml"
  done
done
