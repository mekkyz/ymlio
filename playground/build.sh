#!/bin/bash
# Builds the page into a folder. Usage: playground/build.sh [FOLDER]
set -euo pipefail
here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
folder=${1:-$here/dist}
cd "$here/.." || exit 1
cargo build --locked --profile playground -p ymlio-wasm --target wasm32-unknown-unknown
built=$(cargo metadata --format-version 1 --no-deps | sed 's/.*"target_directory":"\([^"]*\)".*/\1/')
mkdir -p "$folder/examples"
cp "$here"/{*.js,index.html,page.css,icon.svg} "$folder/"
cp "$here"/examples/*.yml "$folder/examples/"
cp "$built/wasm32-unknown-unknown/playground/ymlio_wasm.wasm" "$folder/ymlio.wasm"
cp crates/ymlio-wasm/THIRD-PARTY.txt "$folder/"
echo "the page is in $folder"
