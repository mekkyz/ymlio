#!/bin/sh
# cargo for a release. The program remembers the names and versions of its crates, so that "cargo audit bin",
# syft and trivy can check the finished program. It holds no folder name of the computer that built it, and
# two builds of one commit give the same bytes.
set -eu
flags="--remap-path-prefix=${CARGO_HOME:-$HOME/.cargo}=/cargo --remap-path-prefix=$PWD=/ymlio"
case "$*" in
  # Stripping after linking would keep an id in the Mac program that is different each time.
  *apple-darwin*) flags="$flags -Cstrip=none -Clink-arg=-Wl,-s" ;;
esac
RUSTFLAGS="$flags ${RUSTFLAGS:-}"
export RUSTFLAGS
exec cargo auditable "$@"
