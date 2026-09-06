# ymlio rename

Rename keys, every other character stays the same.

```text
ymlio rename FILE PATH NEW-KEY [OPTIONS]
ymlio rename FILE:LINE[:COLUMN] NEW-KEY [OPTIONS]
```

Only the characters of the key change. Its value, its comments, its anchor and its place in the map stay. All keys are renamed or none. In a `.toml` file, a table changes its name in all its headers, such as `[old]`, `[old.part]` and `[[old]]`. In a `.env` or `.ini` file, a note names the values that use the old name, such as `${OLD}`.

`NEW-KEY` is only the new name and not a path. A dot in it is part of the name. It gets quotes if other programs would read a number or something else, and a key in quotes keeps them. If the map has a key with this name already, ymlio stops.

A note names the other places of the file with the old name, such as in `depends_on`. They stay as they are.

`services[*].old` is the key old in every service. `FILE` can be a folder or a pattern in quotes, then the key is renamed in all files that have it, or in none.

`--where` and `--without` choose documents. If they start with the same `[*]` as `PATH`, they choose entries, such as single services.

`FILE:LINE` is the key on this line, also if its map has the same key twice. If the line has several keys, `FILE:LINE:COLUMN` is one of them. With `-` as `FILE`, the changed text is printed.

## Examples

<!-- file: compose.yml -->
```yaml
services:
  web:   # the page
    images: nginx:1.27
    container-name: shop-web
    depends_on: [db]
  db:
    image: postgres:17
    container-name: shop-db
```

```console
$ ymlio rename compose.yml services.db database --dry-run
note: compose.yml: line 5: db is also at services.web.depends_on[0], nothing changes there
--- compose.yml
+++ compose.yml (changed)
@@ -3,6 +3,6 @@
     images: nginx:1.27
     container-name: shop-web
     depends_on: [db]
-  db:
+  database:
     image: postgres:17
     container-name: shop-db
dry run, nothing was written (1 line changed, 7 stay exactly as they are)
$ ymlio rename compose.yml services.web frontend
changed compose.yml (1 line changed, 7 stay exactly as they are)
$ ymlio rename compose.yml 'services[*].container-name' container_name
compose.yml:4  services.frontend.container-name  renamed to container_name
compose.yml:8  services.db.container-name        renamed to container_name
changed compose.yml (2 lines changed, 6 stay exactly as they are)
$ ymlio rename compose.yml:3 image
compose.yml:3  services.frontend.images  renamed to image
changed compose.yml (1 line changed, 7 stay exactly as they are)
$ cat compose.yml
services:
  frontend:   # the page
    image: nginx:1.27
    container_name: shop-web
    depends_on: [db]
  db:
    image: postgres:17
    container_name: shop-db
```

With a folder, the key is renamed in all files that have it:

<!-- run
mkdir k8s
printf 'kind: Service\nmetadata:\n  labels: {app: web}\n' > k8s/web.yml
printf 'kind: Deployment\nmetadata:\n  labels: {app: web}\n' > k8s/app.yml
-->
```console
$ ymlio rename k8s metadata.labels.app name --where kind=Service
k8s/web.yml:3  metadata.labels.app  renamed to name
1 value in 1 file changed, 1 file has no document with kind=Service
```

If the map has this name already, nothing is written:

```console
$ ymlio rename compose.yml services.db frontend
error: compose.yml: services.db cannot be renamed: the key frontend is there already, on line 2

  tip: delete that one first, or choose another name
```

The guide shows this too: [Change a YAML value and keep comments and blank lines](../changing-values.md#rename-a-key).

## Flags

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
