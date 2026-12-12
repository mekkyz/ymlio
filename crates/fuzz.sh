#!/usr/bin/env bash
# Runs the fuzz targets, four at the same time. Usage: crates/fuzz.sh SECONDS_FOR_EACH
# Needs cargo-fuzz. A text that breaks something is in the folder artifacts beside the targets, and what it said in target/fuzz.
set -euo pipefail
cd "$(dirname "$0")/.."
export SECONDS_FOR_EACH=$1 LOGS=$PWD/target/fuzz
mkdir -p "$LOGS"

run() { # FOLDER TARGET
  local log=$LOGS/$2.txt corpus=$1/corpus/$2 code=0
  local texts=("$corpus")
  mkdir -p "$corpus"
  # what was found before is a good start
  [ ! -d "crates/confq-core/tests/found/$2" ] || texts+=("crates/confq-core/tests/found/$2")
  # nothing here is unsafe but libyaml, and without the sanitizer the usual Rust is enough and twice as fast
  cargo fuzz run --sanitizer none --fuzz-dir "$1" "$2" "${texts[@]}" -- \
    -max_total_time="$SECONDS_FOR_EACH" -timeout=30 -dict=crates/confq-core/fuzz/yaml.dict -print_final_stats=1 \
    > "$log" 2>&1 || code=$?
  echo "$2: $(sed -n 's/^stat::number_of_executed_units: *//p' "$log") texts, exit code $code"
  [ "$code" = 0 ] || grep -vE '^#[0-9]+' "$log" | tail -n 60
  return "$code"
}
export -f run

for folder in crates/confq-core/fuzz crates/confq/fuzz; do
  cargo fuzz build --sanitizer none --fuzz-dir "$folder"
done
for folder in crates/confq-core/fuzz crates/confq/fuzz; do
  cargo fuzz list --fuzz-dir "$folder" | sed "s|^|$folder |"
  # set is left out for now: libyaml cannot read `[a, ? : {b: 1}]`, which is right in YAML 1.2
done | grep -v ' set$' | xargs -P 4 -L 1 bash -c 'run "$@"' _
