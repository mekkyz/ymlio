#!/usr/bin/env bash
# Builds both images for this computer and starts them. Usage: test-image.sh FOLDER, with the program in FOLDER/linux/amd64
set -euo pipefail

folder=$(cd "$1" && pwd)
dockerfile=$(cd "$(dirname "$0")/.." && pwd)/Dockerfile
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
printf 'text: no\n' > "$work/small.yml"

docker build --quiet --file "$dockerfile" --tag ymlio-test "$folder" > /dev/null
docker build --quiet --file "$dockerfile" --target alpine --tag ymlio-test:alpine "$folder" > /dev/null
start=(docker run --rm --network none --volume "$work:/work")

check() { # TEXT FOUND WANTED
  [ "$2" = "$3" ] || { echo "$1: it says \"$2\" and not \"$3\""; exit 1; }
  echo "$1: fine"
}

version=$("${start[@]}" ymlio-test --version 2> /dev/null)
check "the image with only the program" "$("${start[@]}" ymlio-test get small.yml text)" no
# GitLab gives the name of a shell as the command and sends it the lines of the job. The shell has to find grep too.
job='set -e; command -v grep > /dev/null; ymlio --version; ymlio get small.yml text'
check "the image with a shell" "$(echo "$job" | "${start[@]}" --interactive ymlio-test:alpine sh 2> /dev/null)" "$version
no"

licences() { # IMAGE
  container=$(docker create "$1" sh)
  docker cp "$container:/licenses" "$work/licenses" > /dev/null
  docker rm "$container" > /dev/null
  for file in LICENSE THIRD-PARTY-LICENSES schemas/LICENSE schemas/NOTICE; do
    [ -s "$work/licenses/$file" ] || { echo "$1: $file is missing"; exit 1; }
    rm "$work/licenses/$file"
  done
  rmdir "$work/licenses/schemas" "$work/licenses"
  echo "$1: its licences are there"
}
licences ymlio-test
licences ymlio-test:alpine
docker image inspect --format '{{index .RepoTags 0}}: {{.Size}} bytes' ymlio-test ymlio-test:alpine
