# ymlio patch

Apply a JSON Patch (RFC 6902), all of it or nothing.

```text
ymlio patch FILE PATCH [OPTIONS]
```

## Description

```text
PATCH is a list of operations as JSON or YAML. Every line of FILE that no
operation touches stays the same, comments too.

If a test in the patch fails, nothing is changed and the exit code is 1.
```

## Examples

```sh
ymlio patch compose.yml patch.json --dry-run
echo '[{op: remove, path: /services/db}]' | ymlio patch compose.yml -
```

## Flags

```text
  -n, --dry-run                 Show the changed lines, write nothing
      --document <NUMBER|NAME>  One of several documents: a number, or a
                                name such as Deployment/web
  -h, --help                    Show this help
```
