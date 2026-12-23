# ymlio paths

List every value with its path, made for grep and fzf.

```text
ymlio paths FILE [PATH] [OPTIONS]
```

Each line has the path, a tab and the value. A line break in a value is shown as `\n`. With several documents (`---`), a third column names the document for `--document`. With `PATH`, only the values below it are listed.

In a terminal, the line number comes first. `ymlio FILE` does the same in a pipe.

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
$ ymlio paths compose.yml | grep image
services.web.image	nginx:1.27
services.db.image	postgres:17
$ ymlio paths compose.yml services.web
services.web.image	nginx:1.27
services.web.ports[0]	80:80
services.web.environment.DEBUG	no
$ ymlio paths compose.yml | cut -f 1
services.web.image
services.web.ports[0]
services.web.environment.DEBUG
services.db.image
```

With [fzf](https://github.com/junegunn/fzf) you choose a line from the list and get its value:

<!-- not run: needs fzf and a person who chooses -->
```sh
ymlio get compose.yml "$(ymlio paths compose.yml | fzf | cut -f 1)"
```

What the paths mean is in [How to write a path](../path-syntax.md).

## Flags

### `--document`

`--document <NUMBER|NAME>`

One of several documents: a number, or a name such as `Deployment/web`.
