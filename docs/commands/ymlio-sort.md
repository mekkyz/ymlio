# ymlio sort

Sort the keys of a map or the items of a list.

```text
ymlio sort FILE PATH... [OPTIONS]
ymlio sort FILE:LINE [OPTIONS]
```

Each entry moves with its lines and its comments, and not one character in them changes. Only the map or the list at `PATH` is sorted, not the ones inside of it. `''` is the whole file, and `services[*]` is every service. `FILE` can be a folder or a pattern in quotes, then all files change or none.

The order is the one of the characters, as in yamllint: capital letters come first, and web10 comes before web2. Numbers have the order of numbers.

A list of maps needs `--by`, the key that decides, such as name. A list of single values is only sorted with `--values`, because its order can have a meaning, as in `command: [serve, --port, "80"]`. `[**].labels` leaves out lists without a flag.

Some lines stay where they are, and a note says so: a comment that stands alone, a comment above several entries, which is their heading, the comment at the top or at the end, and a merge key (`<<`). Nothing goes past them. An entry with an anchor stays above the ones that use it. In TOML, a blank line is a border too.

`--where` and `--without` choose documents. If they start with the same `[*]` as `PATH`, they choose entries. `FILE:LINE` is the map or the list that starts on this line.

## Examples

<!-- file: compose.yml -->
```yaml
services:
  web:
    image: nginx:1.27   # the page
    environment:
      TZ: UTC
      DEBUG: "0"
    ports: ["8443:443", "8080:80"]
  # the data
  db:
    image: postgres:17
name: shop
```

```console
$ ymlio sort compose.yml services --dry-run
--- compose.yml
+++ compose.yml (changed)
@@ -1,11 +1,11 @@
 services:
+  # the data
+  db:
+    image: postgres:17
   web:
     image: nginx:1.27   # the page
     environment:
       TZ: UTC
       DEBUG: "0"
     ports: ["8443:443", "8080:80"]
-  # the data
-  db:
-    image: postgres:17
 name: shop
dry run, nothing was written (3 lines added, 3 removed, 8 stay exactly as they are)
$ ymlio sort compose.yml ''
changed compose.yml (1 line added, 1 removed, 10 stay exactly as they are)
$ ymlio sort compose.yml 'services[*]'
compose.yml:3  services.web  sorted
changed compose.yml (1 line added, 1 removed, 10 stay exactly as they are)
$ ymlio sort compose.yml services 'services[*].environment'
compose.yml:2  services                  sorted
compose.yml:7  services.web.environment  sorted
changed compose.yml (4 lines added, 4 removed, 7 stay exactly as they are)
$ cat compose.yml
name: shop
services:
  # the data
  db:
    image: postgres:17
  web:
    environment:
      DEBUG: "0"
      TZ: UTC
    image: nginx:1.27   # the page
    ports: ["8443:443", "8080:80"]
```

A list of single values needs `--values`, and a list of maps the key that decides:

<!-- file: app.yml -->
```yaml
containers:
  - name: web
    image: nginx:1.27
  # writes the log
  - name: log
    image: fluent-bit:3.1
```

```console
$ ymlio sort compose.yml services.web.ports
error: compose.yml: services.web.ports is a list of single values, and their order can have a meaning (line 11)

  tip: ymlio sort compose.yml services.web.ports --values sorts it
$ ymlio sort compose.yml services.web.ports --values
changed compose.yml (1 line changed, 10 stay exactly as they are)
$ ymlio sort app.yml containers
error: app.yml: containers is a list of maps, and a key has to decide: all of them have name, image

  tip: ymlio sort app.yml containers --by name
$ ymlio sort app.yml containers --by name
changed app.yml (2 lines added, 2 removed, 4 stay exactly as they are)
$ cat app.yml
containers:
  # writes the log
  - name: log
    image: fluent-bit:3.1
  - name: web
    image: nginx:1.27
```

With a folder, all files are sorted or none:

<!-- run
mkdir k8s
printf 'kind: Pod\nspec:\n  containers: [{name: web}, {name: log}]\n' > k8s/web.yml
printf 'kind: Pod\nspec:\n  containers: [{name: app}, {name: log}]\n' > k8s/app.yml
-->
```console
$ ymlio sort k8s '[**].containers' --by name
k8s/web.yml:3  spec.containers  sorted
1 value in 1 file changed
```

In TOML files, a blank line ends a part, and each part is sorted on its own:

<!-- file: Cargo.toml -->
```toml
[dependencies]
serde = "1.0"
# only for the errors
anyhow = "1.0"

shop-types = { path = "types" }
```

```console
$ ymlio sort Cargo.toml dependencies
changed Cargo.toml (1 line added, 1 removed, 5 stay exactly as they are)
$ cat Cargo.toml
[dependencies]
# only for the errors
anyhow = "1.0"
serde = "1.0"

shop-types = { path = "types" }
```

## Flags

### `--by`

`--by <KEY>`

Sort a list of maps by this key, such as name or `metadata.name`.

### `--values`

Also sort a list of single values.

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
