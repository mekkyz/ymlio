#!/bin/sh
# cargo for a release: two builds give the same bytes, and no path of this computer gets into the program.
set -eu
flags="--remap-path-prefix=${CARGO_HOME:-$HOME/.cargo}=/cargo --remap-path-prefix=$PWD=/confq"
case "$*" in
  # Stripping after linking would keep an id in the Mac program that is different each time.
  *apple-darwin*) flags="$flags -Cstrip=none -Clink-arg=-Wl,-s" ;;
esac
RUSTFLAGS="$flags ${RUSTFLAGS:-}"
export RUSTFLAGS
exec cargo auditable "$@"
