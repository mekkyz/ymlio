# confq delete

Remove keys or items, every other line stays the same.

```text
confq delete FILE PATH... [OPTIONS]
confq delete FILE:LINE [OPTIONS]
confq delete FILE --document NUMBER|NAME --whole [OPTIONS]
```

All entries are removed or none. If nothing is left in a map or a list, it becomes `{}` or `[]`. A `.toml` file is read and written as TOML, `.env` and `.ini` work too.

Comments above, beside and directly below an entry go with it, and a note names the ones below. If the next entry follows them without a blank line, the ones in its column belong to it and stay. Comments after a blank line stay, but a blank line at the end of a text behind `|+` or `>+` is a part of the text.

A merge key (`<<`) can bring the same key from another map, then a note says so.

All paths refer to the file as it is now, so `a[0]` `a[1]` are the first two items, and `a[*]` is every item. `FILE` can be a folder or a pattern in quotes, then the entries are removed in all files that have them, or in none.

`--where` and `--without` choose documents. If they start with the same `[*]` as `PATH`, they choose entries: with the path `services[*].ports`, `--without` `services[*].restart` is about the services that have no restart.

`--whole` removes the document of `--document` with its comments. `FILE:LINE` is the value on this line, also one of two equal keys. `-` as `FILE` prints the text.

## Examples

<!-- file: compose.yml -->
```yaml
services:
  web:
    image: nginx:1.27   # the page
    ports: ["80:80"]
    environment: {DEBUG: no}
    privileged: true
  db:
    image: postgres:17
    privileged: true
```

```console
$ confq delete compose.yml 'services[*].privileged'
compose.yml:6  services.web.privileged  removed
compose.yml:9  services.db.privileged   removed
changed compose.yml (2 lines removed, 7 stay exactly as they are)
$ confq delete compose.yml services.db --dry-run
--- compose.yml
+++ compose.yml (changed)
@@ -3,5 +3,3 @@
     image: nginx:1.27   # the page
     ports: ["80:80"]
     environment: {DEBUG: no}
-  db:
-    image: postgres:17
dry run, nothing was written (2 lines removed, 5 stay exactly as they are)
$ confq delete compose.yml services.db
changed compose.yml (2 lines removed, 5 stay exactly as they are)
$ confq delete compose.yml 'services.web.ports[0]' services.web.environment
changed compose.yml (1 line changed, 1 removed, 3 stay exactly as they are)
$ cat compose.yml
services:
  web:
    image: nginx:1.27   # the page
    ports: []
```

With a folder, the entry is removed in all files that have it:

<!-- run
mkdir k8s
printf 'kind: Deployment\nmetadata: {name: web}\nspec:\n  replicas: 1 # enough for now\n  paused: true\n' > k8s/web.yml
printf 'kind: Deployment\nmetadata: {name: cart}\nspec:\n  replicas: 1\n  paused: true\n' > k8s/cart.yml
-->
```console
$ confq delete k8s spec.replicas --where kind=Deployment
k8s/cart.yml:4  spec.replicas  removed
k8s/web.yml:4   spec.replicas  removed
2 values in 2 files changed
```

Without a path, `--document` removes a whole object with its comments, one object at a time. The licence or another comment at the top of
the file stays:

<!-- run
printf '# The shop\n\nkind: Service\nmetadata: {name: web}\n---\nkind: Deployment\nmetadata: {name: web}\n' > k8s.yml
-->
```console
$ confq delete k8s.yml --document Service/web --whole
note: k8s.yml: document 1, Service/web, is deleted
changed k8s.yml (2 lines removed, 5 stay exactly as they are)
$ cat k8s.yml
# The shop

---
kind: Deployment
metadata: {name: web}
```

With `-`, the changed text is printed and no file is written:

<!-- not run: needs a cluster -->
```sh
kubectl get service web -o yaml | confq delete - status metadata.uid
```

The guide shows this together with `set`: [Change a YAML value and keep comments and blank lines](../changing-values.md).

## Flags

### `--whole`

Remove the whole document of `--document`.

### `--dry-run`

`-n`, `--dry-run`

Show the changed lines, write nothing.

### `--format`

`--format <text|json>`

How to show what changed.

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

### `--all-documents`

Every document that has the path.
