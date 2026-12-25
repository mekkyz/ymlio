# confq paths

List every value with its path, made for grep and fzf.

```text
confq paths FILE [PATH] [OPTIONS]
```

Each line has the path, a tab and the value. A line break in a value is shown as `\n`. With several documents (`---`), a third column names the document for `--document`. With `PATH`, only the values below it are listed.

`--depth 2` is an outline of a large file: a map or a list that is two steps deep is one line, with the number of its entries.

For a folder or a pattern in quotes, FILE:LINE and a tab come first. In a terminal, the line number comes first. `confq FILE` does the same in a pipe.

`--format json` prints a list with one entry for each value: its file, document, path, line and type, its text and its data. An alias has the value behind it.

`--where` and `--without` choose documents. If they start with the same `[*]` as `PATH`, they choose entries: with the path `services[*].image`, `--without` `services[*].restart` leaves the services that have no restart.

TOML, INI and HCL files work too, with the same paths. Of files that often have passwords, such as `.env` and `.npmrc`, only the names are listed.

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
$ confq paths compose.yml | grep image
services.web.image	nginx:1.27
services.db.image	postgres:17
$ confq paths compose.yml services.web
services.web.image	nginx:1.27
services.web.ports[0]	80:80
services.web.environment.DEBUG	no
$ confq paths compose.yml 'services[*].image'
services.web.image	nginx:1.27
services.db.image	postgres:17
$ confq paths compose.yml | cut -f 1
services.web.image
services.web.ports[0]
services.web.environment.DEBUG
services.db.image
```

`--depth` makes an outline of a large file. It opens only so many steps, and says how much is below:

```console
$ confq paths compose.yml --depth 2
services.web	{3 keys}
services.db	{1 key}
```

For a folder, each line starts with the file and the line:

<!-- file: k8s/shop.yml -->
```yaml
kind: Deployment
metadata: {name: web}
spec:
  template:
    spec:
      containers:
        - {name: web, image: nginx:1.27}
        - {name: log, image: fluent-bit:3.1}
```

```console
$ confq paths k8s '[**].image'
k8s/shop.yml:7	spec.template.spec.containers[0].image	nginx:1.27
k8s/shop.yml:8	spec.template.spec.containers[1].image	fluent-bit:3.1
```

`--format json` is for scripts. [Each field](../programs.md#json) has the same meaning in every 1.x:

```console
$ confq paths compose.yml services.web --format json
[
  {"file": "compose.yml", "document": null, "path": "services.web.image", "line": 3, "type": "str", "value": "nginx:1.27", "comments": [{"line": 3, "text": "# the page"}], "data": "nginx:1.27"},
  {"file": "compose.yml", "document": null, "path": "services.web.ports[0]", "line": 4, "type": "str", "value": "80:80", "data": "80:80"},
  {"file": "compose.yml", "document": null, "path": "services.web.environment.DEBUG", "line": 5, "type": "str", "value": "no", "data": "no"}
]
```

With [fzf](https://github.com/junegunn/fzf) you choose a line from the list and get its value:

<!-- not run: needs fzf and a person who chooses -->
```sh
confq get compose.yml "$(confq paths compose.yml | fzf | cut -f 1)"
```

What the paths mean is in [How to write a path](../path-syntax.md).

## Flags

### `--depth`

`--depth <NUMBER>`

Only so many steps deep, with the number of entries of each map and list there.

### `--comments`

Show the comments at a value as the last column, also for a map or a list that has some.

### `--format`

`--format <text|json>`

How to show the values.

### `--language`

`--language <NAME>`

What standard input is, such as toml or env.

### `--document`

`--document <NUMBER|NAME>`

One of several documents: a number, or a name such as `Deployment/web`.

### `--where`

`--where <PATH[=VALUE]>`

Only where this key or value is, such as `kind=Deployment`. Several must all be true.

### `--without`

`--without <PATH[=VALUE]>`

Only where it is not. A key with null is there.
