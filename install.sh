#!/bin/sh
# Installs ymlio into ~/.local/bin, without sudo. For Linux, macOS and Git Bash on Windows.
#
#   curl --proto '=https' -fsSL https://raw.githubusercontent.com/mekkyz/ymlio/main/install.sh | sh
#
# YMLIO_VERSION=1.2.3 takes a certain version, YMLIO_FOLDER=/some/folder another folder.
set -eu

releases=${YMLIO_RELEASES:-https://github.com/mekkyz/ymlio/releases}

fail() {
  echo "install.sh: $*" >&2
  exit 1
}

# An address with https never leads to one without it.
load() { # ADDRESS FILE
  protocols='=http,https'
  case $1 in https://*) protocols='=https' ;; esac
  if command -v curl >/dev/null 2>&1; then
    curl --proto "$protocols" -fsSL --retry 3 -o "$2" "$1" || fail "could not load $1"
  elif command -v wget >/dev/null 2>&1; then
    wget -S -O "$2" "$1" 2>"$2.answer" || fail "could not load $1"
    if [ "$protocols" = =https ] && grep -qi '^ *location: *http:' "$2.answer"; then
      fail "could not load $1, it leads to an address without https"
    fi
  else
    fail "curl or wget is needed"
  fi
}

checksum() { # FILE
  if command -v sha256sum >/dev/null 2>&1; then
    sha256sum "$1" | cut -d ' ' -f 1
  elif command -v shasum >/dev/null 2>&1; then
    shasum -a 256 "$1" | cut -d ' ' -f 1
  else
    fail "sha256sum or shasum is needed"
  fi
}

# Everything stands in functions and starts in the last line,
# so that a script that arrives only in part does nothing.
main() {
  folder=${YMLIO_FOLDER:-${HOME:?}/.local/bin}

  ending=tar.gz program=ymlio
  case $(uname -s) in
    Linux) system=linux ;;
    Darwin) system=darwin ;;
    MINGW* | MSYS*) system=windows ending=zip program=ymlio.exe ;;
    *) fail "there is no program for $(uname -s), see https://github.com/mekkyz/ymlio#install" ;;
  esac
  case $(uname -m) in
    x86_64 | amd64) processor=x86_64 ;;
    aarch64 | arm64) processor=aarch64 ;;
    *) fail "there is no program for $(uname -m), try: cargo install ymlio" ;;
  esac
  # A shell that runs through Rosetta says x86_64 on a Mac with an Apple processor.
  if [ "$system" = darwin ] && [ "$(sysctl -n hw.optional.arm64 2>/dev/null || true)" = 1 ]; then
    processor=aarch64
  fi

  [ ! -d "$folder/$program" ] || fail "$folder/$program is a folder, remove it or choose another place with YMLIO_FOLDER"

  temporary=$(mktemp -d)
  trap 'rm -rf "$temporary"' EXIT
  trap 'exit 1' HUP INT TERM

  if [ -n "${YMLIO_VERSION:-}" ]; then
    address=$releases/download/v${YMLIO_VERSION#v}
  else
    address=$releases/latest/download
  fi
  load "$address/checksums.txt" "$temporary/checksums.txt"
  line=$(grep -- "-$system-$processor\.$ending\$" "$temporary/checksums.txt") || fail "the release has no program for $system-$processor"
  expected=${line%% *}
  archive=${line##* }
  version=${archive#ymlio-}
  version=${version%%-*}

  echo "Loading $archive"
  load "$address/$archive" "$temporary/$archive"
  [ "$(checksum "$temporary/$archive")" = "$expected" ] || fail "the checksum of $archive is wrong, nothing was installed"

  case $ending in
    zip) unzip -q "$temporary/$archive" -d "$temporary" ;;
    *) tar -xzmf "$temporary/$archive" -C "$temporary" ;;
  esac
  mkdir -p "$folder"
  # Copy next to the old program first, then swap in one step.
  cp "$temporary/${archive%".$ending"}/$program" "$folder/.ymlio.new"
  chmod 755 "$folder/.ymlio.new"
  mv -f "$folder/.ymlio.new" "$folder/$program"
  echo "ymlio $version is now in $folder/$program"

  case :$PATH: in
    *":$folder:"*) ;;
    *) echo "Your shell does not look there yet. Add this to its settings: export PATH=\"$folder:\$PATH\"" ;;
  esac
}

main
