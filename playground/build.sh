#!/bin/bash
# Builds the page into a folder. Usage: playground/build.sh [FOLDER]
set -euo pipefail
here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
folder=${1:-$here/dist}
cd "$here/.." || exit 1
if ! [ -x "$here/node_modules/.bin/tsc" ]; then
  echo "TypeScript is missing. Run this first: npm ci --prefix playground --ignore-scripts" >&2
  exit 1
fi
cargo build --locked --profile playground -p confq-wasm --target wasm32-unknown-unknown
built=$(cargo metadata --format-version 1 --no-deps | sed 's/.*"target_directory":"\([^"]*\)".*/\1/')
mkdir -p "$folder/examples"
"$here/node_modules/.bin/tsc" --project "$here" --outDir "$folder"
cp "$here"/{index.html,page.css,icon.svg} "$folder/"
cp "$here"/examples/*.yml "$folder/examples/"
cp "$built/wasm32-unknown-unknown/playground/confq_wasm.wasm" "$folder/confq.wasm"
echo "the page is in $folder"
