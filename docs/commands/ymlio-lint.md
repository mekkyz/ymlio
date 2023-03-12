# ymlio lint

Find values that programs read in another way than people.

```text
ymlio lint FILE... [OPTIONS]
```

## Description

```text
Finds traps: words such as no and on without quotes, versions such as 1.10 that
become 1.1, numbers with a zero at the start, times that become numbers, keys
that are there twice, aliases without an anchor and invisible characters.

Each finding has its line and column, says what happens and how to fix it.
Nothing is changed. A folder stands for all .yml and .yaml files in it. The exit
code is 1 if there is a finding.

  # ymlio: ignore boolean-word        beside a line or above it: allowed there
  # ymlio: ignore file boolean-word   anywhere: allowed in the whole file

Templates (Helm, Jinja) are no YAML before the template has run, so they are
named and not checked.

If a file cannot be read, a possible repair is shown, as in every other command.
It is never written by itself: in real questions from the web it was at the right
place in about 8 of 10 cases, and exactly what was meant in about 6 of 10.
```

## Examples

```sh
ymlio lint compose.yml
ymlio lint conf k8s
ymlio lint --format github .        notes at the lines of a pull request
ymlio lint --format sarif . > lint.sarif || true
ymlio lint --ignore boolean-word,lost-zero conf
ymlio lint --exclude vendor,node_modules .
helm template . | ymlio lint -
```

## Flags

```text
      --format <FORMAT>     text, json, github or sarif
      --ignore <RULE,...>   Leave out the findings of these rules
      --exclude <NAME,...>  Leave out files and folders with these names,
                            also patterns and paths such as charts/*/templates
  -h, --help                Show this help
```
