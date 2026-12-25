# confq combine

Put parts back into their file, or files together into one YAML file.

```text
confq combine DIR --into FILE [OPTIONS]
confq combine FILE... -o OUTPUT [OPTIONS]
```

`--into` puts the parts of `confq split` back into the file they come from, with the same `--at`, `--by`, `--name` and `--json`. The order, the keys and every line that is the same in a part stay as they are. New files in `DIR` are added at the end.

What is in `DIR` counts, even if `FILE` has changed since the split. Every replaced part is named. `--dry-run` shows the lines, also comments that `check` leaves out.

Without `--into`, the new file has one key for each file, and the key is its name. Comments stay. Files that do not end with `.yml` or `.yaml` are kept as a text below `__RAW`, and `confq split` gives them back byte for byte. A folder means all files in it, sorted by name, and its own name is not part of the keys. With a pattern such as `config/*.yml` it is part of them.

Without `-o` and `--stdout`, the last of three or more names is the file to write. An older result is overwritten. If something in it would be lost, such as an entry without a file, or if it is not from confq, this needs `--force`.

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

Split it, change a part and look at what goes back:

```console
$ confq split compose.yml --at services -o services
created services/web.yml
created services/db.yml
the way back: confq combine services --into compose.yml --at services
$ confq set services/web.yml image nginx:1.29
changed services/web.yml (1 line changed, 2 stay exactly as they are)
$ confq combine services --into compose.yml --at services --dry-run
replaced: services.web (line 3) with services/web.yml
--- compose.yml
+++ compose.yml (changed)
@@ -1,6 +1,6 @@
 services:
   web:
-    image: nginx:1.27   # the page
+    image: nginx:1.29   # the page
     ports: ["80:80"]
     environment: {DEBUG: no}
   db:
dry run, nothing was written (1 line changed, 6 stay exactly as they are)
$ confq combine services --into compose.yml --at services
replaced: services.web (line 3) with services/web.yml
changed compose.yml (1 line changed, 6 stay exactly as they are)
```

The parts of a Kubernetes manifest go back in the same way:

<!-- run
printf 'apiVersion: apps/v1\nkind: Deployment\nmetadata: {name: web}\nspec:\n  replicas: 1 # enough for now\n---\napiVersion: v1\nkind: Service\nmetadata: {name: web}\nspec:\n  ports: [{port: 80}]\n' > k8s.yml
confq split k8s.yml -o k8s 2> /dev/null
-->
```console
$ confq set k8s/deployment-web.yml spec.replicas 3
changed k8s/deployment-web.yml (1 line changed, 4 stay exactly as they are)
$ confq combine k8s --into k8s.yml
replaced: document 1 (line 1) with k8s/deployment-web.yml
changed k8s.yml (1 line changed, 10 stay exactly as they are)
```

`combine` also makes one new file of several others:

<!-- run
printf 'port: 80 # the page\n' > app.yml
printf 'port: 5432\n' > database.yml
printf 'port: 6379\n' > cache.yml
printf 'call the bakery\n' > notes.txt
mkdir config && cp app.yml database.yml cache.yml notes.txt config
-->
```console
$ confq combine app.yml database.yml config.yml
created config.yml
$ confq combine app.yml database.yml notes.txt -o config.yml
changed config.yml (3 lines added, 4 stay exactly as they are)
$ confq combine cache.yml -o config.yml --extend
changed config.yml (2 lines added, 7 stay exactly as they are)
$ cat config.yml
app.yml:
  port: 80 # the page
database.yml:
  port: 5432
notes.txt:
  __RAW: |
    call the bakery
cache.yml:
  port: 6379
```

In a folder, all files are taken in the order of their names:

```console
$ confq combine config -o config.yml
changed config.yml (2 lines added, 2 removed, 7 stay exactly as they are)
$ confq combine config --stdout --short-keys
app:
  port: 80 # the page
cache:
  port: 6379
database:
  port: 5432
notes.txt:
  __RAW: |
    call the bakery
```

`--documents` puts the files one after the other into a file with `---` between them, as `kubectl` wants it:

```console
$ confq combine k8s --documents -o manifests.yml
created manifests.yml
```

<!-- not run: needs a cluster -->
```sh
confq combine k8s --documents --stdout | kubectl apply -f -
```

If somebody else changed `compose.yml` in the meantime, read [the parts win](../way-back.md#the-parts-win) first.

## Flags

### `--into`

`--into <FILE>`

Put the parts in `DIR` back into this file.

### `--output`

`-o`, `--output <FILE>`

The file to write, `-` is standard output.

### `--stdout`

Print the result, write nothing.

### `--extend`

`-e`, `--extend`

Add the files at the end of the output.

### `--documents`

Write a stream with `---` between the files, without their names.

### `--short-keys`

Leave `.yml` out of the keys.

### `--force`

`-f`, `--force`

Overwrite the file, whatever is in it.

### `--delete`

With `--into`: remove the entries whose file is gone.

### `--dry-run`

`-n`, `--dry-run`

Show the changed lines, write nothing.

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
