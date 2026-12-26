# How to write a path

To tell confq which value you mean, write the keys that lead to it, with a dot between them.

<!-- file: shop.yml -->
```yaml
name: shop
database.yml:
  production: {host: db.example.org}
web:
  image: nginx:1.27
  ports: ["8080:80", "8443:443"]
  env:
    - PORT=80
    - DEBUG
containers:
  - name: web
    image: nginx:1.27
  - name: log
    image: fluent-bit:3.1
```

```console
$ confq get shop.yml web.image
nginx:1.27
$ confq get shop.yml 'containers[name=log].image'
fluent-bit:3.1
```

All commands take the same forms. Only `why`, `edit`, `log` and the `--at` of `split`, `check` and `combine` need one value, so they refuse
`[*]` and `[**]`, and `move` takes no `[**]`:

| Form | What it finds |
|---|---|
| `name` | a key at the top, here `shop` |
| `web.image` | a key inside of `web` |
| `web.ports[0]` | the first item of a list, here `8080:80` |
| `web.ports.0` | the same, and the shell leaves it alone |
| `containers[name=log]` | the item with this `name` |
| `web.env[PORT=]` | the item that starts with `PORT=`, here `PORT=80` |
| `services[*].image` | the image of every service, [several values at once](#several-values-at-once) |
| `[**].image` | every image, however deep |
| `services[**].image` | every image below `services`, however deep |
| `containers[+]` | a new item at the end, only for `set` |
| `''` | the whole document |

You can use any key in front of the `=`, but only one item may have this value. If two have it, confq stops and names the position of the
first one.

Put a path with brackets in single quotes, because shells such as zsh give `[ ]` a meaning of their own. In `cmd.exe`, use double quotes.

If a file has several documents, `--document` says in which one the path is:
[Change one document](documents.md#change-one-document).

## Several values at once

`[*]` is every entry of a map or a list. `[**]` is any depth, and a key has to follow it:

```console
$ confq get shop.yml 'containers[*].name'
web
log
$ confq paths shop.yml '[**].image'
web.image	nginx:1.27
containers[0].image	nginx:1.27
containers[1].image	fluent-bit:3.1
```

`get`, `paths`, `set`, `delete`, `rename` and `sort` take such a path, for a file, a folder or a pattern such as `'k8s/*.yml'`, and `move`
takes one with `[*]`. If a file has several documents, it is about all of them. `--where` keeps the entries in which a condition is true,
and `--without` the others:

```console
$ confq get --path shop.yml 'containers[*]' --where 'containers[*].image=nginx:1.27'
containers[0]
$ confq get --path shop.yml 'containers[*]' --without 'containers[*].image=nginx:1.27'
containers[1]
```

With no value after it, `--where 'containers[*].image'` finds the containers that have an `image`, and `--without 'containers[*].image'`
those that have none. A key with `null` or nothing behind it is there too, and a note says how many of these a `--without` leaves out.
`get` and `paths` also note how many entries fit, but do not have the path that you ask for.

`=` is the only comparison, so take `--without` in place of `!=`. If the value after a `--without` is nowhere, it would leave out nothing.
Then `set` and `delete` stop, and `get` and `paths` say so in a note. `delete` also stops if the key is nowhere.

What a condition is about depends on how it starts:

- With the same `[*]` as the path, it is about the same entry, as in the examples above.
- With the same `[**]`, it is about the map in which the key was found. So `'[**].image' --without '[**].restart'` finds each image that has
  no `restart` next to it.
- With anything else, it is about the whole document, and one place that fits is enough: `'[**].image' --where kind=Deployment`.

If you give several conditions, all of them must be true. If the key of a condition with `[**]` is only deeper in the file, `get` and
`paths` name the whole path to it in a note. `set` stops then, and `delete` stops if the condition is a `--without`.

`get` prints one line for each single value. Maps and lists between them are left out, and a note says how many. In a folder with Helm
charts, for example, some `image` keys have a map with `repository` and `tag`. `confq paths` lists what is in them. A text over several
lines stops `get`, because you could not tell the values apart. `confq paths` shows it in one line, with `\n` for each line break.

In a path that starts with a `/`, a `*` is always a normal key.

## Keys with dots and slashes

`database.yml` is one key here and not two. Double quotes around the key say so, and the single quotes around everything keep the shell
from removing them:

```console
$ confq get shop.yml '"database.yml".production.host'
db.example.org
$ confq get shop.yml /database.yml/production/host
db.example.org
```

The second form needs no quotes. It starts with a `/`, has a `/` between the keys, and a dot is a letter like any other. In `cmd.exe` and
PowerShell it is the easier one, because quotes inside of quotes are hard to write there.

Git Bash on Windows takes such a path for a folder and changes `/web/image` before confq sees it. There, use the form with dots, or write
`MSYS_NO_PATHCONV=1` before the command.

This form is a [JSON Pointer](https://www.rfc-editor.org/rfc/rfc6901). If a key has a `/` in it, write `~1` for it, and `~0` for a `~`.
OpenAPI files are full of such keys:

<!-- file: openapi.yml -->
```yaml
paths:
  /users:
    get: {summary: List all users}
```

```console
$ confq get openapi.yml /paths/~1users/get/summary
List all users
$ confq get openapi.yml paths./users.get.summary
List all users
```

## A line instead of a path

Other programs name the place of a mistake as `compose.yml:14`. You can give confq the same instead of a file and a path. `get --path`
shows which path leads there:

```console
$ confq get shop.yml:5
nginx:1.27
$ confq get --path shop.yml:5
web.image
```

If a line has two values, add the column:

```console
$ confq get shop.yml:6
error: shop.yml: line 6 has 2 values: web.ports[0] (column 11), web.ports[1] (column 22)

  tip: confq get shop.yml:6:11 takes the first one
$ confq get shop.yml:6:23
8443:443
```

`get --path` and the lists of `set`, `delete`, `rename` and `sort` name a value in a folder in the same way. For a map or a list, this is
the line of its key or its dash. If a value stands on this line, as in `- name: web`, the column is there too. For a key, as in
`web: {image: nginx:1.27}`, and for one of several values in brackets, as in `[80, 443]`, only `get --path` has it.

For standard input it is `-:5`.

## Find a path

`confq paths` lists every value with its path, so you can search in it:

```console
$ confq paths shop.yml | grep nginx
web.image	nginx:1.27
containers[0].image	nginx:1.27
```

In the [interactive view](view.md), `y` copies the path of the line you are on. With [tab completion](installation.md#tab-completion), the
tab key completes the keys of the file while you type.

## If you know yq

| In yq | In confq |
|---|---|
| `.spec.replicas` | `spec.replicas` |
| `.ports[0]` | `ports[0]` |
| `.containers[] \| select(.name == "web") \| .image` | `containers[name=web].image` |
| `.ports[].name` | `ports[*].name` |
| `.. \| select(has("image")) \| .image` | `[**].image` |
| `.services[] \| select(has("restart") \| not) \| path` | `get --path FILE 'services[*]' --without 'services[*].restart'` |
| `.["database.yml"].production` | `'"database.yml".production'` or `/database.yml/production` |
| `strenv(TAG)` | `"$TAG"`, the shell puts the value in |

confq has paths and conditions, and no language. A second `--where` means "and". For "or", larger and smaller, parts of a text, a new value
made from the old one, or two values side by side, use [yq](https://github.com/mikefarah/yq). `[-1]` for the last item does not exist
either.

Conditions compare texts, so `privileged=true` does not find `yes`. `confq lint` finds [such words](lint.md#boolean-word).
