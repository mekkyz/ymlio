#!/usr/bin/env bash
# Tries the archive, install.sh, the wheel and the npm package for this system. Usage: start-test.sh FOLDER_WITH_FILES VERSION
set -euo pipefail

files=$(cd "$1" && pwd) version=$2
root=$(cd "$(dirname "$0")/.." && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
cd "$work"

case $(uname -s) in
  Linux) system=linux node=linux ending=tar.gz program=confq ;;
  Darwin) system=darwin node=darwin ending=tar.gz program=confq ;;
  *) system=windows node=win32 ending=zip program=confq.exe ;;
esac
# On Windows for ARM, uname in Git Bash says x86_64.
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
  [ "$found" = "confq version $version" ] || { echo "$text: it says \"$found\""; exit 1; }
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

old_name() { # TEXT PROGRAM...
  local text=$1 found
  shift
  found=$("$@" --version | tr -d '\r')
  [ "$found" = "ymlio version $version" ] || { echo "$text: the old name says \"$found\""; exit 1; }
  echo "$text: ymlio works too"
}

licences() { # TEXT FOLDER PROGRAM
  grep -q "Apache License" "$2/schemas/LICENSE" || { echo "$1: the licence of the schemas is missing"; exit 1; }
  for project in Kubernetes Kustomize Compose GitHub GitLab "JSON Schema Store"; do
    grep -q "$project" "$2/schemas/NOTICE" || { echo "$1: $project is not in the NOTICE of the schemas"; exit 1; }
  done
  "$python" "$root/packaging/licences.py" --check "$3" "$2/THIRD-PARTY-LICENSES"
}

# Windows has no unzip.
python=$(command -v python3 || command -v python)
name=confq-$version-$system-$processor
if [ "$ending" = zip ]; then "$python" -m zipfile -e "$files/$name.zip" .; else tar -xzf "$files/$name.tar.gz"; fi
check archive "./$name/$program"
old_name archive "./$name/${program/confq/ymlio}"
licences archive "$name" "$name/$program"

# a small server with the files of the release
port=$("$python" -c 'import socket; s = socket.socket(); s.bind(("127.0.0.1", 0)); print(s.getsockname()[1])' | tr -d '\r')
mkdir -p site/latest
cp -R "$files" site/latest/download
"$python" -m http.server --bind 127.0.0.1 --directory site "$port" >/dev/null 2>&1 &
trap 'kill "$!" || true; rm -rf "$work"' EXIT
curl --silent --retry 20 --retry-connrefused --retry-delay 1 -o answer "http://127.0.0.1:$port/latest/download/checksums.txt"
CONFQ_RELEASES=http://127.0.0.1:$port CONFQ_FOLDER=$work/installed sh "$root/install.sh"
check install.sh "./installed/$program"
old_name install.sh "./installed/${program/confq/ymlio}"

tar -xf "$files/registries.tar"
# packed as for npm, so that a file missing in the list "files" is noticed
for name in cli "$node-$chip"; do
  packed=$(cd "registries/npm/$name" && npm pack --silent | tr -d '\r')
  mkdir -p "node_modules/@confq/$name"
  tar -xzf "registries/npm/$name/$packed" --strip-components 1 -C "node_modules/@confq/$name"
done
check npm node node_modules/@confq/cli/bin/confq.js
mkdir -p node_modules/@ymlio
cp -R registries/npm/old-cli node_modules/@ymlio/cli
old_name npm node node_modules/@ymlio/cli/bin/ymlio.js
licences npm "node_modules/@confq/$node-$chip" "node_modules/@confq/$node-$chip/$program"

printf 'a: x # one\r\nb: 2\r\n' > module.yml
node - <<'EOF'
const confq = require("@confq/cli");
const doc = confq.open("module.yml");
doc.set("a", "no");
doc.save();
EOF
printf 'a: "no" # one\r\nb: 2\r\n' | cmp - module.yml
echo "JavaScript module: fine"

"$python" -m venv environment
bin=environment/bin
[ -d "$bin" ] || bin=environment/Scripts
"$bin/python" -m pip install --quiet --no-index --find-links registries/pypi confq-cli
check wheel "$bin/$program"
old_name wheel "$bin/${program/confq/ymlio}"
"$python" -m venv older
"older/${bin#*/}/python" -m pip install --quiet --no-index --find-links registries/pypi ymlio
old_name "wheel ymlio" "older/${bin#*/}/${program/confq/ymlio}"
check "wheel ymlio" "older/${bin#*/}/$program"
folder=$("$bin/python" -c 'import sysconfig; print(sysconfig.get_path("purelib"))' | tr -d '\r')
licences wheel "$folder/confq_cli-$version.dist-info/licenses" "$bin/$program"

printf 'a: x # one\r\nb: 2\r\n' > module.yml
"$bin/python" - <<'EOF'
import confq

doc = confq.open("module.yml")
doc.set("a", "no")
doc.save()
EOF
printf 'a: "no" # one\r\nb: 2\r\n' | cmp - module.yml
echo "Python module: fine"
