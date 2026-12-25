# confq patch

Apply a JSON Patch (RFC 6902), all of it or nothing.

```text
confq patch FILE PATCH [OPTIONS]
```

`PATCH` is a list of operations as JSON or YAML. Every line of `FILE` that no operation touches stays the same, comments too.

A number at the end of an add, as in `/services/web/ports/0`, puts the new item in front of the one with this number, so also in the middle of a list.

If a test in the patch fails, nothing is changed and the exit code is 1.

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

<!-- file: patch.yml -->
```yaml
- {op: test, path: /services/web/image, value: nginx:1.27}
- {op: replace, path: /services/web/image, value: nginx:1.29}
- {op: remove, path: /services/web/environment}
```

```console
$ confq patch compose.yml patch.yml --dry-run
--- compose.yml
+++ compose.yml (changed)
@@ -1,7 +1,6 @@
 services:
   web:
-    image: nginx:1.27   # the page
+    image: nginx:1.29   # the page
     ports: ["80:80"]
-    environment: {DEBUG: no}
   db:
     image: postgres:17
dry run, nothing was written (1 line changed, 1 removed, 5 stay exactly as they are)
$ confq patch compose.yml patch.yml
changed compose.yml (1 line changed, 1 removed, 5 stay exactly as they are)
$ echo '[{op: remove, path: /services/db}]' | confq patch compose.yml -
changed compose.yml (2 lines removed, 4 stay exactly as they are)
```

A new port in front of the first one:

```console
$ echo '[{op: add, path: /services/web/ports/0, value: "81:81"}]' | confq patch compose.yml -
changed compose.yml (1 line changed, 3 stay exactly as they are)
```

A second run stops at the test, because the image has changed:

```console
$ confq patch compose.yml patch.yml
error: compose.yml: operation 1 of the patch: /services/web/image has another value than the test wants (line 3)

  tip: nothing was changed
  tip: confq get compose.yml /services/web/image shows the value
```

The exit codes and the limits are in [Exit codes, JSON and JSON Patch for scripts](../programs.md#json-patch).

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
