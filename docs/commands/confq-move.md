# confq move

Move an entry to another map of the same file.

```text
confq move FILE PATH NEW-PATH [OPTIONS]
```

The entry goes with its lines and its comments, and becomes the last one of the other map. Only its indentation changes, and its key if `NEW-PATH` ends with another name.

`PATH` and `NEW-PATH` are both complete. The map around `NEW-PATH` has to be there, and nothing may be at `NEW-PATH` yet. If both paths have the same map around them, only the key changes, as with rename. Items of a list cannot be moved.

`services[*].old` is the entry old in every service, and a `[*]` in `NEW-PATH` is the same service: `services[*].deploy.old`. `FILE` can be a folder or a pattern in quotes. Then the entries move in all files, or in none, and a list shows them.

A comment at the top, a heading above several entries and a comment below the last entry stay where they are, and a note says so. An alias has to stay below its anchor, otherwise confq stops and names both lines. If another map takes in the old or the new one with an alias or a merge key (`<<`), a note says what it loses or gets.

In a file with several documents, `--document`, `--where` and `--without` choose the ones that change. The entry stays in its document.

## Examples

<!-- file: compose.yml -->
```yaml
services:
  web:
    image: nginx:1.27   # the page
    # DEBUG only on the test server
    environment:
      DEBUG: "0"
    ports: ["80:80"]
  db:
    image: postgres:17
    privileged: true
    # ports: ["5432:5432"]
```

```console
$ confq move compose.yml services.web.environment services.db.environment -n
--- compose.yml
+++ compose.yml (changed)
@@ -1,11 +1,12 @@
 services:
   web:
     image: nginx:1.27   # the page
-    # DEBUG only on the test server
-    environment:
-      DEBUG: "0"
     ports: ["80:80"]
   db:
     image: postgres:17
     privileged: true
     # ports: ["5432:5432"]
+
+    # DEBUG only on the test server
+    environment:
+      DEBUG: "0"
dry run, nothing was written (4 lines added, 3 removed, 8 stay exactly as they are)
$ confq move compose.yml services.db.privileged services.web.privileged
note: compose.yml: line 11: "# ports: ..." stays at the end, it was below "privileged" and is now below "image"
changed compose.yml (1 line added, 1 removed, 10 stay exactly as they are)
$ confq move compose.yml services.web.environment x-shared
changed compose.yml (3 lines added, 3 removed, 8 stay exactly as they are)
$ cat compose.yml
services:
  web:
    image: nginx:1.27   # the page
    ports: ["80:80"]
    privileged: true
  db:
    image: postgres:17
    # ports: ["5432:5432"]
# DEBUG only on the test server
x-shared:
  DEBUG: "0"
```

With `--where`, the entry moves in each document that fits:

<!-- file: k8s.yml -->
```yaml
kind: Deployment
metadata: {name: web, labels: {}}
---
kind: Service
metadata: {name: web, labels: {}}
```

```console
$ confq move k8s.yml metadata.name metadata.labels.name --where kind=Service
k8s.yml:5  metadata.name  moved to metadata.labels.name
changed k8s.yml (1 line changed, 4 stay exactly as they are)
```

If something is there already, or if an anchor would come after its alias, nothing is written:

<!-- file: anchor.yml -->
```yaml
web:
  labels: &labels {app: shop}
  image: nginx:1.27
db:
  labels: *labels
  image: postgres:17
shared: {}
```

```console
$ confq move anchor.yml web.image db.image
error: anchor.yml: web.image cannot be moved to db.image: db.image is there already, on line 6

  tip: delete that one first, or choose another name
$ confq move anchor.yml web.labels shared.labels
error: anchor.yml: web.labels cannot be moved to shared.labels: line 5 uses the anchor &labels of line 2, which would come after it

  tip: write the value in place of the alias first
```

The guide shows this too: [Change a YAML value and keep comments and blank lines](../changing-values.md#move-an-entry-to-another-map).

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
