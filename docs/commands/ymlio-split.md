# ymlio split

Take a YAML file apart into one file for each key or document.

```text
ymlio split FILE [OPTIONS]
```

One document gives one file for each key, and `--at services` gives one for each key below services. The file gets the name of the key, with `.yml` added if it is not there yet. A key with `/` at its end is a folder, with the keys below it as files.

With `--at`, only what is below that path goes into the new files. A note names a comment that has no place in them. So keep `FILE` in both cases.

Several documents (`---`) give one file for each of them, and Kubernetes objects are called `kind-name.yml`. A file with only one object needs `--by document` for this.

`--name` chooses other names, with `{key}`, `{index}`, `{kind}`, `{name}`, `{namespace}` or the path of any value, and with their ending: `{metadata.labels.app}.yml`.

A value with `__RAW` or `__IMPORT` is written in another way:

```text
key: {__RAW: text}     writes the text as it is
key: {__IMPORT: name}  copies this file, which has to be below the folder
                       of FILE
```

Everything is checked before the first file is written. Files with other content are only overwritten with `--force`, and no file is ever deleted. With `-o`, a note names the old parts that have no entry any more. With one name after `--only`, the part is also printed.

`ymlio combine DIR --into FILE` puts changed parts back, `ymlio check FILE DIR` tells whether both still fit. Both need the same `--at`, `--by` and `--name`.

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
$ ymlio split compose.yml --at services -o services --dry-run
create     services/web.yml
create     services/db.yml
$ ymlio split compose.yml --at services -o services
created services/web.yml
created services/db.yml
the way back: ymlio combine services --into compose.yml --at services
$ cat services/web.yml
image: nginx:1.27   # the page
ports: ["80:80"]
environment: {DEBUG: no}
```

If you name one part, it is printed too:

```console
$ ymlio split compose.yml --at services --only db
created db.yml
image: postgres:17
```

A Kubernetes manifest becomes one file for each object:

<!-- file: k8s.yml -->
```yaml
apiVersion: apps/v1
kind: Deployment
metadata: {name: web, namespace: shop}
spec:
  replicas: 1 # enough for now
---
apiVersion: v1
kind: Service
metadata: {name: web, namespace: shop}
spec:
  ports: [{port: 80}]
```

```console
$ ymlio split k8s.yml -o k8s
created k8s/deployment-web.yml
created k8s/service-web.yml
the way back: ymlio combine k8s --into k8s.yml
$ ymlio split k8s.yml -o manifests --name '{namespace}/{kind}-{name}.yml'
created manifests/shop/deployment-web.yml
created manifests/shop/service-web.yml
the way back: ymlio combine manifests --into k8s.yml --name '{namespace}/{kind}-{name}.yml'
```

`kubectl` prints one document with a list below `items`:

<!-- not run: needs a cluster -->
```sh
kubectl get deployments -o yaml | ymlio split - --at items --name '{name}.yml'
```

Without `--at`, each key at the top becomes a file:

<!-- file: config.yml -->
```yaml
app.yml:
  port: 80
database.yml:
  port: 5432
notes.txt:
  __RAW: |
    call the bakery
```

```console
$ ymlio split config.yml -o config
created config/app.yml
created config/database.yml
created config/notes.txt
the way back: ymlio combine config --into config.yml
$ cat config/notes.txt
call the bakery
```

The guides show the whole way there and back, for [a Compose file](../way-back.md) and for [a Kubernetes manifest](../documents.md).

## Flags

### `--output`

`-o`, `--output <DIR>`

The folder for the new files, default: this one.

### `--only`

`--only <NAME...>`

Take only the parts with these names.

### `--at`

`--at <PATH>`

Take apart the map or the list at this path, such as services.

### `--by`

`--by <key|document>`

What becomes a file, default: document if there are several, key if there is one.

### `--name`

`--name <PATTERN>`

The names of the files, such as `{namespace}/{kind}-{name}.yml`.

### `--allow-outside`

Let `__IMPORT` read files outside the folder of `FILE`.

### `--dry-run`

`-n`, `--dry-run`

Show what would be written, write nothing.

### `--force`

`-f`, `--force`

Overwrite files that have other content.

### `--stdout`

Print the parts, write nothing.

### `--format`

`--format <text|json>`

How `--dry-run` shows its answer.
