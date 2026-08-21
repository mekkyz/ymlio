# confq for scripts and AI agents

Each command changes only the lines that it has to, so comments stay, and nobody has to read the whole file first or check it again
afterwards. The examples below use this file:

<!-- file: compose.yml -->
```yaml
services:
  web:
    image: ghcr.io/shop/web:1.9 # set by the release
    ports: ["8080:80"]
  db:
    image: postgres:17
```

| To | Command |
|---|---|
| list every value with its path | `confq paths compose.yml` |
| read a value | `confq get compose.yml services.web.image` |
| change or add values | `confq set compose.yml services.web.image nginx:1.29 services.web.tty true` |
| add an item at the end of a list | `confq set compose.yml 'services.web.ports[+]' 8443:443` |
| put an item in front of another one | `echo '[{op: add, path: /services/web/ports/0, value: "81:81"}]' \| confq patch compose.yml -` |
| remove an entry with its comments | `confq delete compose.yml services.db` |
| rename a key | `confq rename compose.yml services.db data`, a note names other places with the old name, such as in `depends_on` |
| find out who changed a value, when and why | `confq log compose.yml services.web.image` |
| find out why a file does not load | `confq lint compose.yml`, and `--repair` writes the possible repair that it shows |
| find keys that Compose, Kubernetes, GitHub or GitLab does not know | `confq validate compose.yml` |

`FILE` can also be a folder, which means its `.yml` and `.yaml` files. JSON and TOML files need a pattern such as
`'packages/**/package.json'`. `--where kind=Deployment` chooses every object that fits, and `--document Service/web` a single one in one
file:

| To | Command |
|---|---|
| change one kind of object | `confq set k8s spec.replicas 3 --where kind=Deployment` |
| remove one object of a file | `confq delete k8s/shop.yml --document Service/web --whole` |
| change a value only where it is still the old one | `confq set ci.yml '[**].uses' actions/checkout@v5 --where '[**].uses=actions/checkout@v4'` |
| add a key where it is missing | `confq set k8s '[**].containers[*].tty' true --without '[**].containers[*].tty' --create` |
| give images a new tag | `confq set k8s '[**].image' 'ghcr.io/shop/*:2.0' --tag` |

In a path, `[*]` is every entry and `[**]` any depth, `containers[name=web]` is the item with this name, and a key with a dot or a star is in
double quotes: `'paths."@app/*"'`. [All about paths](path-syntax.md)

For a large file, start with an outline. `--depth 2` opens two steps, and shows how much is below:

```console
$ confq paths compose.yml --depth 2
services.web	{2 keys}
services.db	{1 key}
```

The same commands work in [JSON files](json.md) such as `tsconfig.json`, also with comments, and what they write there is always JSON.
In [TOML files](toml.md) such as `Cargo.toml`, `get`, `paths`, `set`, `delete`, `rename`, `sort`, `lint`, `diff` and `log` work.

## Try it first

With `--dry-run`, nothing is written. `--format json` prints the change with its path and line:

```console
$ confq set compose.yml services.web.image ghcr.io/shop/web:2.0 --dry-run --format json
{
  "written": false,
  "changes": [
    {"file": "compose.yml", "document": null, "path": "services.web.image", "change": "changed", "old": "ghcr.io/shop/web:1.9", "old_line": 3, "new": "ghcr.io/shop/web:2.0", "new_line": 3}
  ],
  "skipped": []
}
```

Without `--dry-run`, `old` and `new` are missing, because a value could be a password in a public log.

If nothing would change, `changes` is `[]`, and without JSON the standard output is empty.

To change a value only if it is still the old one, name that with `--where`:

```console
$ confq set compose.yml services.db.image postgres:18 --where services.db.image=postgres:16 --format json 2> /dev/null
{
  "errors": [
    {"message": "compose.yml: services.db.image has another value than postgres:16", "code": "other-value", "tips": ["confq get compose.yml services.db.image shows the values"], "command": null}
  ]
}
```

`code` is `other-value` then, and the exit code is 2.

## Several changes at once

`set` takes more than one pair of a path and a value, `delete` more than one path, and `patch` a list of operations. All of it is written or
nothing.

## Read the answer

The exit code is 0 if all went well, 1 for a finding or a difference, and 2 for an error. After an error nothing was written, also in a
folder, unless only the answer could not be printed.

A script can run `set`, `rename`, `move` and `sort` again: the second time, nothing changes and the exit code is 0. Only `[+]` adds one more
item each time. `delete` gives 2 if the entry is gone already, but not for a path with a star, and `set` gives 2 if it looks for the old
value, such as with `--where`.

If confq knows the right key, the field `command` has your command corrected:

```console
$ confq set compose.yml services.wbe.image nginx:1.29 --format json 2> /dev/null
{
  "errors": [
    {"message": "compose.yml: there is nothing at services.wbe: the keys are web, db. The rest of the path is missing too, --create adds all of it", "code": null, "tips": ["did you mean confq set compose.yml services.web.image nginx:1.29 --format json"], "command": "confq set compose.yml services.web.image nginx:1.29 --format json"}
  ]
}
```

The findings of `validate` and `lint` have this field too, if there is only one good repair. `meant` is the right name:

<!-- file: new/compose.yml -->
```yaml
services:
  web:
    imgae: nginx:1.29
```

```console
$ confq validate new/compose.yml --format json 2> /dev/null
[
  {
    "file": "new/compose.yml",
    "line": 3,
    "column": 5,
    "rule": "unknown-key",
    "message": "imgae is no key of services.web.",
    "fix": "Did you mean image?",
    "document": null,
    "path": "services.web.imgae",
    "meant": "image",
    "missing": [],
    "changes": [
      {"path": "services.web.imgae", "change": "removed", "old_line": 3},
      {"path": "services.web.image", "change": "added", "new_line": 3}
    ],
    "command": "confq rename new/compose.yml services.web.imgae image"
  }
]
```

Values are on standard output and messages on standard error. Without a terminal, only `confq edit` can ask something. The fields and the
exit codes [stay the same](stability.md) in every version 1.x. [Every field](programs.md#json)

## Undo

confq makes no backup file. In a git repository, `git diff` shows the change and `git restore` takes it back. It also takes back everything
else in the file that is not committed, so commit your own changes first:

<!-- run
git init -q . && git add . && git -c user.name=a -c user.email=a@example.com commit -qm start
-->
```console
$ confq set compose.yml services.db.image postgres:18
changed compose.yml (1 line changed, 5 stay exactly as they are)
$ git restore compose.yml
$ confq get compose.yml services.db.image
postgres:17
```

## Tell an agent about it

[SKILL.md](../skills/confq/SKILL.md) has the usual commands in the open form that many AI agents find by themselves. To use it, copy the
folder `skills/confq` to the place where your agent looks for skills. Without it, two lines in AGENTS.md are enough, because the first page
of the help has the rest:

```text
Change YAML, JSON and TOML files with confq, not with sed or by writing the file again. Comments and all other lines stay.
`confq --help` shows the usual commands. It says what it changed, so there is no need to read the file again.
```
