# Change a YAML value and keep comments and blank lines

`ymlio set` changes a value in a YAML file and leaves every other line alone, with its comments, quotes and blank lines.

<!-- file: compose.yml -->
```yaml
# The shop
services:
  web:
    image: 'python:3.9' # the slim one is too small
    ports:
      - 80
      # - 443
    environment: {VERSION: "3.9", WORKERS: 4}
  db:
    image: postgres
```

```console
$ ymlio set compose.yml services.web.image python:3.12 services.db.image postgres:18
changed compose.yml (2 lines changed, 8 stay exactly as they are)
$ ymlio get compose.yml services.web.image
python:3.12
```

`get` prints a value and `set` replaces it. You can give several paths and values at once, and either all of them are changed or none. Keys
are joined with a dot. For lists, and for keys that have a dot themselves, see [how to write a path](path-syntax.md). `--dry-run` shows the
changed lines and writes nothing.

## A text stays a text

Without quotes, YAML reads `3.10` as the number 3.1. So if the old value is a text (a string), `set` writes a text again, with quotes where
it needs them:

```console
$ ymlio set compose.yml services.web.environment.VERSION 3.10
note: compose.yml: line 8: the old value is a text, so 3.10 is written as a text too, use --yaml if it is something else
changed compose.yml (1 line changed, 9 stay exactly as they are)
$ ymlio get compose.yml services.web.environment
{VERSION: "3.10", WORKERS: 4}
```

Quotes around the new value, as in `'"hi"'`, are read as YAML and are not part of the text, and a note says so. `--text` keeps them.

A value such as `{{ name }}` for Ansible gets quotes too, because [many programs refuse the file without them](lint.md#template-braces).
A note says so, and `--yaml` leaves them out. A value for Helm, such as `{{ .Values.image }}`, and any value in a file
that has one get quotes only in place of a text.

If the old value is something else, or the key is new, the new value is read as YAML. A version would lose its zero there, and a note says
so. `--text` keeps it a text:

```console
$ ymlio set compose.yml services.web.environment.WORKERS 8
changed compose.yml (1 line changed, 9 stay exactly as they are)
$ ymlio set compose.yml services.web.environment.PYTHON 3.10 --dry-run
note: compose.yml: services.web.environment.PYTHON is a new key
note: compose.yml: 3.10 is read as the number 3.1, use --text to keep it a text
--- compose.yml
+++ compose.yml (changed)
@@ -5,6 +5,6 @@
     ports:
       - 80
       # - 443
-    environment: {VERSION: "3.10", WORKERS: 8}
+    environment: {VERSION: "3.10", WORKERS: 8, PYTHON: 3.10}
   db:
     image: postgres:18
dry run, nothing was written (1 line changed, 9 stay exactly as they are)
$ ymlio set compose.yml services.web.environment.PYTHON 3.10 --text
note: compose.yml: services.web.environment.PYTHON is a new key
changed compose.yml (1 line changed, 9 stay exactly as they are)
```

`--yaml` is the opposite and always reads the new value as YAML. You need it to put a list or a number in place of a text, or to write a
new comment after the value:

```console
$ ymlio set compose.yml services.web.image 'python:3.13 # the slim one works now' --yaml --dry-run
note: compose.yml: line 4: # the slim one works now is read as a comment, use --text to keep it a text
--- compose.yml
+++ compose.yml (changed)
@@ -1,7 +1,7 @@
 # The shop
 services:
   web:
-    image: 'python:3.12' # the slim one is too small
+    image: python:3.13 # the slim one works now
     ports:
       - 80
       # - 443
dry run, nothing was written (1 line changed, 9 stay exactly as they are)
```

The new comment takes the place of the old one on that line. For a list or a map, this is the comment on its last line. Without `--yaml`,
the `#` becomes a part of the text, and a note says so.

If you give no new comment, the old one stays, and then it can be wrong. For a GitHub action such as `uses: actions/checkout@3d3c42e # v7`,
give both at once: `'actions/checkout@9f69817 # v8' --yaml`. If you forget it, a note reminds you of a comment that is only a version.

## A text over several lines

A text after `|` or `>`, or in quotes over several lines, keeps this form. Lines in which nothing changed stay as they are:

<!-- file: deploy.yml -->
```yaml
about: >
  Builds the shop
  and puts it online.
run: |
  npm ci
  npm test
```

```console
$ ymlio set deploy.yml about 'Builds the shop and puts it on the test server.' run 'npm test' --dry-run
--- deploy.yml
+++ deploy.yml (changed)
@@ -1,6 +1,5 @@
-about: >
+about: >-
   Builds the shop
-  and puts it online.
-run: |
-  npm ci
+  and puts it on the test server.
+run: |-
   npm test
dry run, nothing was written (2 lines changed, 1 added, 2 removed, 2 stay exactly as they are)
```

An argument such as `'npm test'` has no line break at its end, and the `-` after `|` says so. In bash, `$'npm test\n'` has one, and the `|`
stays. If less than half of the old words are left, the text is written like a new one.

For a new text over several lines, use `--text`. Here it is the content of `notice.txt`:

<!-- run
printf 'We close at 6.\nClosed on Mondays.\n' > notice.txt
-->
```console
$ ymlio set compose.yml x-notice "$(cat notice.txt)" --text --dry-run
note: compose.yml: x-notice is a new key
--- compose.yml
+++ compose.yml (changed)
@@ -8,3 +8,6 @@
     environment: {VERSION: "3.10", WORKERS: 8, PYTHON: "3.10"}
   db:
     image: postgres:18
+x-notice: |-
+  We close at 6.
+  Closed on Mondays.
dry run, nothing was written (3 lines added, 10 stay exactly as they are)
```

## Add a key or a list item

If only the last key of the path is missing, it is added below the others. `[+]` adds an item at the end of a list:

```console
$ ymlio set compose.yml services.db.user shop 'services.web.ports[+]' 8080 --dry-run
note: compose.yml: services.db.user is a new key
--- compose.yml
+++ compose.yml (changed)
@@ -5,6 +5,8 @@
     ports:
       - 80
       # - 443
+      - 8080
     environment: {VERSION: "3.10", WORKERS: 8, PYTHON: "3.10"}
   db:
     image: postgres:18
+    user: shop
dry run, nothing was written (2 lines added, 10 stay exactly as they are)
$ ymlio set compose.yml services.db.user shop 'services.web.ports[+]' 8080
note: compose.yml: services.db.user is a new key
changed compose.yml (2 lines added, 10 stay exactly as they are)
```

To put an item in the middle, give `ymlio patch` the operation `add`. The number at the end of its path is the place of the new item, and
the first place is `0`:

```console
$ echo '[{op: add, path: /services/web/ports/1, value: 9090}]' | ymlio patch compose.yml - --dry-run
--- compose.yml
+++ compose.yml (changed)
@@ -4,6 +4,7 @@
     image: 'python:3.12' # the slim one is too small
     ports:
       - 80
+      - 9090
       # - 443
       - 8080
     environment: {VERSION: "3.10", WORKERS: 8, PYTHON: "3.10"}
dry run, nothing was written (1 line added, 12 stay exactly as they are)
```

If there is a key beside it with one letter more or less at its end, such as `replicas` for a new `replica`, the new one is still added, and
a note names the other one. `--where` with the same path [changes only what is there](image-versions.md#what-can-go-wrong). If more than the
last key is missing, it could be a typo, so `set` stops. `--create` adds all of it:

```console
$ ymlio set compose.yml services.web.deploy.replicas 2
error: compose.yml: there is nothing at services.web.deploy: the keys are image, ports, environment. The rest of the path is missing too, --create adds all of it
$ ymlio set compose.yml services.web.deploy.replicas 2 --create
note: compose.yml: services.web.deploy is a new key
changed compose.yml (2 lines added, 12 stay exactly as they are)
```

## At every service

`[*]` in a path means every entry of a map or a list, here every service. `--without` leaves out the ones that have the key already:

<!-- file: server.yml -->
```yaml
services:
  web:
    image: nginx:1.27
    restart: unless-stopped
  worker:
    image: shop/worker:2.1
  db:
    image: postgres:17
    restart: "no"
```

```console
$ ymlio set server.yml 'services[*].restart' always --without 'services[*].restart'
server.yml:7  services.worker.restart  new
changed server.yml (1 line added, 9 stay exactly as they are)
$ ymlio set server.yml 'services[*].restart' always
server.yml:4   services.web.restart  changed
server.yml:10  services.db.restart   changed
changed server.yml (2 lines changed, 8 stay exactly as they are)
$ ymlio delete server.yml 'services[*].restart' --where 'services[*].image=nginx:1.27'
server.yml:4  services.web.restart  removed
changed server.yml (1 line removed, 9 stay exactly as they are)
```

Either all of them are changed or none. `[**]` is any depth, and [how to write a path](path-syntax.md#several-values-at-once) says what a
condition is about.

## In many files at once

Name a folder instead of a file. Here `k8s` has a Deployment in `web.yml`, and a Deployment and a Service in `cart/all.yaml`. `--where` picks
the objects by one of their values:

<!-- run
mkdir -p k8s/cart
printf 'kind: Deployment\nmetadata: {name: web}\nspec:\n  replicas: 1 # enough for now\n' > k8s/web.yml
printf 'kind: Deployment\nmetadata: {name: cart}\nspec:\n  replicas: 2\n---\nkind: Service\nmetadata: {name: cart}\n' > k8s/cart/all.yaml
-->
```console
$ ymlio set k8s spec.replicas 3 --where kind=Deployment
k8s/cart/all.yaml:4  spec.replicas  changed
k8s/web.yml:4        spec.replicas  changed
2 values in 2 files changed
```

The list has no values, because one could be a password in the public log of a build server. With `--dry-run`, it shows the old and the new
one.

A folder means all `.yml` and `.yaml` files in it and below it, also in hidden folders. If one of them cannot be read, none is changed. Then
repair this file, or name a folder below or a pattern that leaves it out, such as `'k8s/web/*.yml'`. But templates with lines such as
`{{- if }}` are only left out and named, so [change those one by one](templates.md).

A pattern such as `'k8s/*.yml'` takes only the `.yml` files in `k8s` itself, and `'k8s/**/*.yml'` goes deeper. Write it in quotes, so that
your shell leaves it alone.

A file without this path stays as it is. If you want to add a key everywhere, `--create` needs a `--where` or a `[*]` that says which
objects or entries get it.

## Edit one part in your editor

`ymlio edit` opens only the part you name. When you close the editor, the part goes back to its place in the file:

<!-- run
cat > "$HOME/my-editor" <<'EDITOR'
#!/bin/sh
text=$(sed "s/postgres:18/postgres:18.1/" "$1") && printf '%s\n' "$text" > "$1"
EDITOR
chmod +x "$HOME/my-editor"
-->
```console
$ EDITOR=~/my-editor ymlio edit compose.yml services.db
changed compose.yml (1 line changed, 13 stay exactly as they are)
```

The editor is the one in `VISUAL` or `EDITOR`. Without both it is `editor`, `nano` or `vi`, and Notepad on Windows. VS Code needs `--wait`,
otherwise ymlio thinks that you are done at once:

<!-- not run: opens a window -->
```sh
EDITOR="code --wait" ymlio edit compose.yml services.db
```

In PowerShell, write `$env:EDITOR = 'code --wait'` on a line before. If your text is not valid YAML, ymlio says where and asks if you want
to edit it again. If somebody else changed `compose.yml` in the meantime, the file stays as it is and your text is kept next to it, in
`compose.yml.edited`.

## Delete

```console
$ ymlio delete compose.yml services.web.deploy 'services.web.ports[1]'
changed compose.yml (4 lines removed, 10 stay exactly as they are)
$ ymlio delete compose.yml services.web --dry-run
--- compose.yml
+++ compose.yml (changed)
@@ -1,10 +1,5 @@
 # The shop
 services:
-  web:
-    image: 'python:3.12' # the slim one is too small
-    ports:
-      - 80
-    environment: {VERSION: "3.10", WORKERS: 8, PYTHON: "3.10"}
   db:
     image: postgres:18.1
     user: shop
dry run, nothing was written (5 lines removed, 5 stay exactly as they are)
```

Comments above, beside and directly below an entry go with it. If the next entry follows them without a blank line, the ones in its column
belong to it and stay. So a service that is commented out right below the deleted one can go too, and a note names it. Put a blank line
above it if you want to keep it, because everything after a blank line stays. Only below a text behind `|+` or `>+` this does not help,
because the blank lines there are a part of the text.

If another place still uses the entry with an alias (`*name`), it is not deleted.

## Rename a key

`ymlio rename` gives a key another name. Only the characters of the key change, so its value, its comments and its place stay.

<!-- file: shop.yml -->
```yaml
services:
  web:   # the page
    image: nginx:1.27
    depends_on: [db]
  db:
    image: postgres:17
```

```console
$ ymlio rename shop.yml services.db database
note: shop.yml: line 4: db is also at services.web.depends_on[0], nothing changes there
changed shop.yml (1 line changed, 5 stay exactly as they are)
$ ymlio set shop.yml 'services.web.depends_on[0]' database
changed shop.yml (1 line changed, 5 stay exactly as they are)
```

The note counts all places where the old name is a whole key or value. They stay as they are, because only you know which ones mean the
same service. A name inside of a longer text, such as in `http://db:5432`, is not counted.

If the map has a key with the new name already, `rename` stops. `'services[*].container-name'` is this key in every service, and a folder
works as with `set`. If a map has the same key twice, `ymlio rename shop.yml:5 cache` renames the one on line 5.

## Move an entry to another map

`ymlio move` cuts an entry out of one map and adds it at the end of another one. Its lines and its comments go with it, and only their
indentation changes. Both paths are complete:

<!-- file: logging.yml -->
```yaml
services:
  web:
    image: nginx:1.27
    # not more than 30 MB for all three
    logging:
      options: {max-size: 10m, max-file: "3"}
  db:
    image: postgres:17
    # ports: ["5432:5432"]
```

```console
$ ymlio move logging.yml services.web.logging services.db.logging
changed logging.yml (4 lines added, 3 removed, 6 stay exactly as they are)
$ cat logging.yml
services:
  web:
    image: nginx:1.27
  db:
    image: postgres:17
    # ports: ["5432:5432"]

    # not more than 30 MB for all three
    logging:
      options: {max-size: 10m, max-file: "3"}
```

A line that is switched off with `#` stays at the entry above it, so a blank line comes between them here. If the last word of the new path is
another one, the key gets this name.

The map around the new place has to be there, and nothing may be at the new place yet. An entry with an anchor cannot go below an alias that
uses it. If another map takes in one of the two with `<<` or an alias, a note names what it loses or gets.

## Put keys or items in order

`ymlio sort` sorts the keys of one map or the items of one list. Each entry moves with its lines and its comments, and no character in them
changes.

<!-- file: order.yml -->
```yaml
services:
  web:
    image: nginx:1.27
  # The data is in the volume db.
  db:
    image: postgres:17

  # Tools
  mailer:
    image: mailpit:1
  cron:
    image: cron:2
```

```console
$ ymlio sort order.yml services
note: order.yml: line 1: services has 2 parts with a comment between them, and each part is sorted on its own
note: order.yml: line 8: "# Tools" stays as a heading, it was above "mailer" and is now above "cron"
changed order.yml (4 lines added, 4 removed, 8 stay exactly as they are)
$ cat order.yml
services:
  # The data is in the volume db.
  db:
    image: postgres:17
  web:
    image: nginx:1.27

  # Tools
  cron:
    image: cron:2
  mailer:
    image: mailpit:1
```

- **Order:** it is the one of the characters, as the rule `key-ordering` of yamllint checks it. Capital letters come first, and `web10`
  comes before `web2`. Only values that are numbers have the order of numbers.
- **Which map:** only the one at the path, not the ones inside of it. `''` is the whole file, and `'services[*]'` is every service.
- **Lists:** `--by name` sorts a list of maps by this key. A list of single values is only sorted with `--values`, because its order can
  have a meaning, as in `command: [serve, --port, "80"]`.
- **What stays:** nothing goes past a comment that stands alone between two blank lines, or past a merge key (`<<`). A comment above
  several entries is their heading, if there is a blank line above it and none of these entries has a comment of its own. The first heading
  of a map needs no blank line if another heading follows. The comment at the top of a document stays there, and so does one below the last
  entry. A note names each of these comments if another entry is next to it now. If such a comment is about one entry only, put a blank
  line below this entry, or above the comment at the end.
- **Switched-off lines:** a line such as `#    restart: always` below a service goes with this service, although its `#` stands further
  left.
- **Anchors:** an entry with an anchor stays above the ones that use it.

If it is not clear where a comment belongs, `sort` stops and says what would help. Lines with `{{ }}` in a template are not sorted.

## If another tool fits better

[yq](https://github.com/mikefarah/yq) is the better choice for a value that has to be computed, for questions with "or" or "larger than",
and for JSON, XML or TOML. It writes the whole file again, so blank lines and spaces can change. In a Python script,
[ruamel.yaml](https://pypi.org/project/ruamel.yaml/) keeps the comments and PyYAML drops them. `sed` changes only what you tell it to, but
it does not know which `image:` belongs to which service.

---

Next: [update an image version from a script](image-versions.md)
