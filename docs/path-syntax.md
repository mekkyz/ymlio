# How to write a path

To tell ymlio which value you mean, write the keys that lead to it, with a dot between them.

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
$ ymlio get shop.yml web.image
nginx:1.27
$ ymlio get shop.yml 'containers[name=log].image'
fluent-bit:3.1
```

All commands take the same forms:

| Form | What it finds | In this file |
|---|---|---|
| `name` | a key at the top | `shop` |
| `web.image` | a key inside of `web` | `nginx:1.27` |
| `web.ports[0]` | the first item of a list | `8080:80` |
| `web.ports.0` | the same, and the shell leaves it alone | `8080:80` |
| `containers[name=log].image` | a key in the item with this `name` | `fluent-bit:3.1` |
| `web.env[PORT=]` | the item that starts with `PORT=` | `PORT=80` |
| `containers[+]` | a new item at the end, only for `set` | |
| `''` | the whole document | |

Any key can stand in front of the `=`, but only one item may have this value. If two have it, ymlio stops and names the position of the
first one.

Put a path with brackets in single quotes, because shells such as zsh give `[ ]` a meaning of their own. In `cmd.exe`, use double quotes.

If a file has several documents, `--document` says in which one the path is:
[Change one document](documents.md#change-one-document).

## Keys with dots and slashes

`database.yml` is one key here and not two. Double quotes around the key say so, and the single quotes around everything keep the shell
from removing them:

```console
$ ymlio get shop.yml '"database.yml".production.host'
db.example.org
$ ymlio get shop.yml /database.yml/production/host
db.example.org
```

The second form needs no quotes. It starts with a `/`, has a `/` between the keys, and a dot is a letter like any other. In `cmd.exe` and
PowerShell it is the easier one, because quotes inside of quotes are hard to write there.

This form is a [JSON Pointer](https://www.rfc-editor.org/rfc/rfc6901). If a key has a `/` in it, write `~1` for it, and `~0` for a `~`.
OpenAPI files are full of such keys:

<!-- file: openapi.yml -->
```yaml
paths:
  /users:
    get: {summary: List all users}
```

```console
$ ymlio get openapi.yml /paths/~1users/get/summary
List all users
$ ymlio get openapi.yml paths./users.get.summary
List all users
```

## A line instead of a path

Other programs name the place of a mistake as `compose.yml:14`. You can give ymlio the same instead of a file and a path. `get --path`
shows which path leads there:

```console
$ ymlio get shop.yml:5
nginx:1.27
$ ymlio get --path shop.yml:5
web.image
```

If a line has two values, add the column:

```console
$ ymlio get shop.yml:6
error: shop.yml: line 6 has 2 values: web.ports[0] (column 11), web.ports[1] (column 22)

  tip: ymlio get shop.yml:6:11 takes the first one
$ ymlio get shop.yml:6:23
8443:443
```

For standard input it is `-:5`.

## Find a path

`ymlio paths` lists every value with its path, so you can search in it:

```console
$ ymlio paths shop.yml | grep nginx
web.image	nginx:1.27
containers[0].image	nginx:1.27
```

In the [interactive view](view.md), `y` copies the path of the line you are on. With [tab completion](installation.md#tab-completion), the
tab key completes the keys of the file while you type.

## If you know yq

| In yq | In ymlio |
|---|---|
| `.spec.replicas` | `spec.replicas` |
| `.ports[0]` | `ports[0]` |
| `.containers[] \| select(.name == "web") \| .image` | `containers[name=web].image` |
| `.["database.yml"].production` | `'"database.yml".production'` or `/database.yml/production` |
| `strenv(TAG)` | `"$TAG"`, the shell puts the value in |

A path in ymlio leads to one value, so there is no `*`, no `..` and nothing that computes. `[-1]` for the last item does not exist either.
One call cannot list all images of a folder. Take [yq](https://github.com/mikefarah/yq) for that, or `ymlio paths` for each file.
