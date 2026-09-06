# ymlio check

Check that a file and its parts match.

```text
ymlio check FILE [DIR] [OPTIONS]
```

Compares the parts in `DIR` with the ones that `ymlio split` would write. Use the same `--at`, `--by`, `--name` and `--json` as for the split. Without `DIR` it is this folder.

```text
~ the value in FILE -> the value in the part
+ only in the part    - only in FILE    > at another place
```

With `--no-values`, only the paths are shown, as for the public log of a build server.

YAML and JSON are compared by meaning, so a changed comment is no difference. `ymlio combine` with `--into` and `--dry-run` shows it. Other texts have to be the same. Nothing is written.

The exit code is 1 if a part is missing or different, or if a file in `DIR` has no entry in `FILE`. `ymlio combine DIR --into FILE` brings `FILE` to the state of `DIR`, `ymlio split FILE -o DIR --force` does the opposite.

## Examples

<!-- file: compose.yml -->
```yaml
services:
  web:
    image: nginx:1.27   # the page
    ports: ["80:80"]
    environment: {DEBUG: no}
  db:
    image: postgres:17
```

```console
$ ymlio split compose.yml --at services -o services
created services/web.yml
created services/db.yml
the way back: ymlio combine services --into compose.yml --at services
$ ymlio check compose.yml services --at services
compose.yml fits, 2 parts checked
$ ymlio set services/web.yml image nginx:1.29
changed services/web.yml (1 line changed, 2 stay exactly as they are)
$ ymlio check compose.yml services --at services
services/web.yml: ~ image: nginx:1.27 -> nginx:1.29
compose.yml: 1 of 2 parts is missing or different
  tip: ymlio combine services --into compose.yml --at services puts the parts into compose.yml
  tip: ymlio split compose.yml -o services --force --at services writes the parts again
```

The parts of a file with several documents need no `--at`:

<!-- run
printf 'apiVersion: apps/v1\nkind: Deployment\nmetadata: {name: web}\n---\napiVersion: v1\nkind: Service\nmetadata: {name: web}\n' > k8s.yml
ymlio split k8s.yml -o k8s 2> /dev/null
-->
```console
$ ymlio check k8s.yml k8s
k8s.yml fits, 2 parts checked
```

To run it on every push or before every commit, see [Check YAML files in GitHub Actions and pre-commit](../github-actions.md).

## Flags

### `--at`

`--at <PATH>`

Take apart the map or the list at this path, such as services.

### `--by`

`--by <key|document>`

What becomes a file, default: document if there are several, key if there is one.

### `--name`

`--name <PATTERN>`

The names of the files, such as `{namespace}/{kind}-{name}.yml`.

### `--json`

The parts of a JSON file are `.json` files, with `//` too.

### `--allow-outside`

Let `__IMPORT` read files outside the folder of `FILE`.

### `--no-values`

Show only the paths and no value.

### `--format`

`--format <text|json>`

How to show the answer.

### `--language`

`--language <NAME>`

What standard input is, such as toml or env.
