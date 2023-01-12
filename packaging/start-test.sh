#!/usr/bin/env bash
# Starts the program of this system from the archive, the wheel and the npm package.
# Usage: start-test.sh FOLDER_WITH_FILES VERSION
set -euo pipefail

files=$(cd "$1" && pwd) version=$2
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
cd "$work"

case $(uname -s) in
  Linux) system=linux node=linux ending=tar.gz program=ymlio ;;
  Darwin) system=darwin node=darwin ending=tar.gz program=ymlio ;;
  *) system=windows node=win32 ending=zip program=ymlio.exe ;;
esac
# A 64-bit program asks the system, because Git Bash on Windows for ARM says x86_64.
case ${PROCESSOR_IDENTIFIER:-$(uname -m)} in
  ARM* | arm64 | aarch64) processor=aarch64 chip=arm64 ;;
  *) processor=x86_64 chip=x64 ;;
esac

check() { # TEXT PROGRAM...
  local text=$1
  shift
  printf 'text: no\n' > small.yml
  local found code=0
  found=$("$@" --version | tr -d '\r')
  [ "$found" = "ymlio version $version" ] || { echo "$text: it says \"$found\""; exit 1; }
  "$@" lint small.yml > /dev/null || code=$?
  [ "$code" = 1 ] || { echo "$text: exit code $code instead of 1"; exit 1; }
  rm -rf parts
  printf '# all\na: 1 # one\nb:\n  c: [x, y]\n' > all.yml
  cp all.yml before.yml
  "$@" split all.yml -o parts 2> /dev/null
  "$@" set parts/b.yml c '[z]' --yaml 2> /dev/null
  "$@" combine parts --into all.yml 2> /dev/null
  "$@" check all.yml parts 2> /dev/null
  [ "$(diff before.yml all.yml | tr -d '\r' | grep '^[<>]')" = "<   c: [x, y]
>   c: [z]" ] || { echo "$text: the way back changed something else"; diff before.yml all.yml; exit 1; }
  echo "$text: fine"
}

name=ymlio-$version-$system-$processor
if [ "$ending" = zip ]; then unzip -q "$files/$name.zip"; else tar -xzf "$files/$name.tar.gz"; fi
check archive "./$name/$program"

tar -xf "$files/registries.tar"
mkdir -p "node_modules/@ymlio"
cp -R registries/npm/ymlio node_modules/ymlio
cp -R "registries/npm/$node-$chip" node_modules/@ymlio/
check npm node node_modules/ymlio/bin/ymlio.js

python=$(command -v python3 || command -v python)
"$python" -m venv environment
bin=environment/bin
[ -d "$bin" ] || bin=environment/Scripts
"$bin/python" -m pip install --quiet --no-index --find-links registries/pypi ymlio
check wheel "$bin/$program"
