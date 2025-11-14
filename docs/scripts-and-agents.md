# ymlio for scripts and AI agents

Five commands are enough for most changes. Each one changes only the lines that it has to, so comments stay, and nobody has to read the whole
file first or check it again afterwards.

<!-- file: compose.yml -->
```yaml
services:
  web:
    image: ghcr.io/shop/web:1.9 # set by the release
    ports: ["8080:80"]
  db:
    image: postgres:17
```

| Command | What it does |
|---|---|
| `ymlio paths FILE` | lists every value with its path and line, `grep` finds one of them |
| `ymlio get FILE PATH` | prints a value |
| `ymlio set FILE PATH VALUE` | changes a value, or adds it if only the last key is missing |
| `ymlio delete FILE PATH` | removes an entry with its comments |
| `ymlio lint FILE` | says why a file does not load, and which values surprise |

`ymlio rename FILE PATH NEW-KEY`, `ymlio move FILE PATH NEW-PATH` and `ymlio sort FILE PATH` change the name of a key, its place or the
order, and the comments go with their entries.

`FILE` can be a folder. `--where kind=Deployment` chooses one of several objects there, and in one file also
`--document Deployment/web`. [All about paths](path-syntax.md)

| Path | What it is |
|---|---|
| `spec.containers[name=web].image` | the image of the item with this name |
| `'services[*].image'`, `'[**].image'` | the image of every service, and every image at any depth |
| `'services.web.ports[+]'` | a new item at the end of the list |
| `'metadata.labels."app.io/name"'` | a key with a dot, in double quotes |

For a large file, start with an outline. `--depth 2` opens two steps, and shows how much is below:

```console
$ ymlio paths compose.yml --depth 2
services.web	{2 keys}
services.db	{1 key}
```

The same commands work in [JSON files](json.md) such as `tsconfig.json`, also with comments, and what they write there is always JSON.

## Try it first

With `--dry-run`, nothing is written. `--format json` prints the change with its path and line:

```console
$ ymlio set compose.yml services.web.image ghcr.io/shop/web:2.0 --dry-run --format json
{
  "written": false,
  "changes": [
    {"file": "compose.yml", "document": null, "path": "services.web.image", "change": "changed", "old": "ghcr.io/shop/web:1.9", "old_line": 3, "new": "ghcr.io/shop/web:2.0", "new_line": 3}
  ],
  "skipped": []
}
```

If nothing would change, `changes` is `[]`, and without JSON the standard output is empty.

To change a value only if it is still the old one, name that with `--where`:

```console
$ ymlio set compose.yml services.db.image postgres:18 --where services.db.image=postgres:16 --format json 2> /dev/null
{
  "errors": [
    {"message": "compose.yml: services.db.image has another value than postgres:16", "code": "other-value", "tips": ["ymlio get compose.yml services.db.image shows the values"], "command": null}
  ]
}
```

`code` is `other-value` then, and the exit code is 2. For every place at once, both paths have the same stars:
`ymlio set ci.yml '[**].uses' actions/checkout@v5 --where '[**].uses=actions/checkout@v4'`.

## Several changes at once

`set` takes more than one pair of a path and a value, and `delete` more than one path. `patch` takes a list of operations, which can also put
an item in front of the first one. All of it is written or nothing:

```console
$ echo '[{op: add, path: /services/web/ports/0, value: "443:443"}]' | ymlio patch compose.yml -
changed compose.yml (1 line changed, 5 stay exactly as they are)
```

## Read the answer

The exit code is 0 if all went well, 1 for a finding or a difference, and 2 for an error. After an error nothing was written, also in a
folder, unless only the answer could not be printed.

A script can run `set`, `rename`, `move` and `sort` again: the second time, nothing changes and the exit code is 0. Only `[+]` adds one more
item each time. `delete` gives 2 if the entry is gone already, but not for a path with a star, and `set` gives 2 if it looks for the old
value, such as with `--where`.

If ymlio knows the right key, the field `command` has your command corrected:

```console
$ ymlio set compose.yml services.wbe.image nginx:1.29 --format json 2> /dev/null
{
  "errors": [
    {"message": "compose.yml: there is nothing at services.wbe: the keys are web, db. The rest of the path is missing too, --create adds all of it", "code": null, "tips": ["did you mean ymlio set compose.yml services.web.image nginx:1.29 --format json"], "command": "ymlio set compose.yml services.web.image nginx:1.29 --format json"}
  ]
}
```

Values are on standard output and messages on standard error. Without a terminal, ymlio asks nothing. The fields and the exit codes
[stay the same](stability.md) in every version 1.x. [Every field](programs.md#json)

## Undo

ymlio makes no backup file. In a git repository, `git diff` shows the change and `git restore` takes it back:

<!-- run
git init -q . && git add . && git -c user.name=a -c user.email=a@example.com commit -qm start
-->
```console
$ ymlio set compose.yml services.db.image postgres:18
changed compose.yml (1 line changed, 5 stay exactly as they are)
$ git restore compose.yml
$ ymlio get compose.yml services.db.image
postgres:17
```

## Tell an agent about it

Two lines in its instruction file are enough, because the first page of the help has the rest:

```text
Change YAML and JSON files with ymlio, not with sed or by writing the file again. Comments and all other lines stay.
`ymlio --help` shows the usual commands. It says what it changed, so there is no need to read the file again.
```
