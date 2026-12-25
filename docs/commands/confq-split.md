# confq split

Take a YAML or JSON file apart into one file for each key or document.

```text
confq split FILE [OPTIONS]
```

One document gives one file for each key, and `--at services` gives one for each key below services. The file gets the name of the key, with `.yml` added if it is not there yet. A key with `/` at its end is a folder for the keys below it.

With `--at`, only what is below that path goes into the new files. A note names a comment that has no place in them. So keep `FILE` in both cases.

Several documents (`---`) give one file for each of them, and Kubernetes objects are called `kind-name.yml`. A file with only one object needs `--by document` for this.

`--name` chooses other names, with `{key}`, `{index}`, `{kind}`, `{name}`, `{namespace}` or the path of any value, and with their ending: `{metadata.labels.app}.yml`.

A value with `__RAW` or `__IMPORT` is written in another way:

```text
key: {__RAW: text}     writes the text as it is
key: {__IMPORT: name}  copies this file, which has to be below the folder
                       of FILE
```

Everything is checked before the first file is written. Files with other content are only overwritten with `--force`, and no file is ever deleted. With `-o`, a note names old parts without an entry. With `--only` `NAME`, the part is also printed.

`confq combine DIR --into FILE` puts changed parts back, `confq check FILE DIR` tells whether both still fit. Both need the same `--at`, `--by`, `--name` and `--json`.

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
$ confq split compose.yml --at services -o services --dry-run
create     services/web.yml
create     services/db.yml
$ confq split compose.yml --at services -o services
created services/web.yml
created services/db.yml
the way back: confq combine services --into compose.yml --at services
$ cat services/web.yml
image: nginx:1.27   # the page
ports: ["80:80"]
environment: {DEBUG: no}
```

If you name one part, it is printed too:

```console
$ confq split compose.yml --at services --only db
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
$ confq split k8s.yml -o k8s
created k8s/deployment-web.yml
created k8s/service-web.yml
the way back: confq combine k8s --into k8s.yml
$ confq split k8s.yml -o manifests --name '{namespace}/{kind}-{name}.yml'
created manifests/shop/deployment-web.yml
created manifests/shop/service-web.yml
the way back: confq combine manifests --into k8s.yml --name '{namespace}/{kind}-{name}.yml'
```

`kubectl` prints one document with a list below `items`:

<!-- not run: needs a cluster -->
```sh
kubectl get deployments -o yaml | confq split - --at items --name '{name}.yml'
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
$ confq split config.yml -o config
created config/app.yml
created config/database.yml
created config/notes.txt
the way back: confq combine config --into config.yml
$ cat config/notes.txt
call the bakery
```

A JSON file gives `.json` files with `--json`, and each of them has the comments of its key:

<!-- file: tsconfig.json -->
```json
{
  // what the browsers get
  "compilerOptions": {
    "target": "es5", // old browsers
    "strict": true
  },
  "include": ["src/**/*"]
}
```

```console
$ confq split tsconfig.json -o parts --json
created parts/compilerOptions.json
created parts/include.json
the way back: confq combine parts --into tsconfig.json --json
$ cat parts/compilerOptions.json
// what the browsers get
{
  "target": "es5", // old browsers
  "strict": true
}
```

The guides show the whole way there and back, for [a Compose file](../way-back.md), [a Kubernetes manifest](../documents.md) and [a JSON file](../json.md#one-file-for-each-key).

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

### `--json`

The parts of a JSON file are `.json` files, with `//` too.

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

### `--language`

`--language <NAME>`

What standard input is, such as toml or env.
