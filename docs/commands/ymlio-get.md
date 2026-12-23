# ymlio get

Print one value.

```text
ymlio get FILE PATH [OPTIONS]
ymlio get FILE:LINE[:COLUMN] [OPTIONS]
```

A single value is printed without its quotes, a map or a list as it is in the file. Values that come from aliases and merge keys (`<<`) are found too. If an alias in a map leads out of it, its value is written out in full.

Keys are separated by dots, and items of a list are counted from `[0]`: `ports[0]` or `ports.0`, or `containers[name=web]` for the item with this name. Keys with dots need double quotes. A path that starts with `/` is a JSON Pointer.

`FILE:LINE` is the value on this line, and `--path` prints the path that leads there. If several documents (`---`) have the path, `--document` chooses one. In a template (Helm, Jinja), only values without a template action can be printed.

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
$ ymlio get compose.yml services.web.image
nginx:1.27
$ ymlio get compose.yml services.web
image: nginx:1.27   # the page
ports: ["80:80"]
environment: {DEBUG: no}
$ ymlio get compose.yml 'services.web.ports[0]'
80:80
$ ymlio get --path compose.yml:7
services.db.image
```

In a file with several documents, a number or a name chooses one:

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
$ ymlio get k8s.yml metadata.name --document 2
web
$ ymlio get k8s.yml spec --document Service/web
ports: [{port: 80}]
```

A key with a dot needs double quotes, and single quotes around them for the shell:

<!-- file: config.yml -->
```yaml
database.yml:
  port: 5432
```

```console
$ ymlio get config.yml '"database.yml".port'
5432
```

`-` reads what another program prints:

<!-- not run: needs a cluster -->
```sh
kubectl get service web -o yaml | ymlio get - spec.clusterIP
```

All forms of a path are in [How to write a path](../path-syntax.md).

## Flags

### `--path`

Print the path and not the value.

### `--document`

`--document <NUMBER|NAME>`

One of several documents: a number, or a name such as `Deployment/web`.
