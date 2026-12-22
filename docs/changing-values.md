# Change a YAML value and keep comments and blank lines

`ymlio set` changes a value in a YAML file, and comments, blank lines, quotes and the order of the keys stay as they are. It only
touches the lines it has to, and so does `ymlio delete`. All changes of one command are made, or none.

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
$ ymlio get compose.yml services.db.image
postgres:18
```

## A text stays a text

Without quotes, YAML reads `3.10` as the number 3.1, and some programs read `no` as false. So if the old value is a text, `set` writes
a text and adds quotes where they are needed:

```console
$ ymlio set compose.yml services.web.environment.VERSION 3.10
note: compose.yml: line 8: the old value is a text, so 3.10 is written as a text too, use --yaml if it is something else
changed compose.yml (1 line changed, 9 stay exactly as they are)
$ ymlio get compose.yml services.web.environment
{VERSION: "3.10", WORKERS: 4}
```

For a new key, and if the old value is anything else, the new value is read as YAML. The same goes for a new value with a tag in place
of another one with a tag, such as `!Ref New` for `!Ref Old`:

```console
$ ymlio set compose.yml services.web.environment.WORKERS 8
changed compose.yml (1 line changed, 9 stay exactly as they are)
$ ymlio set compose.yml services.web.environment.WORKERS 8.10 --dry-run
note: compose.yml: line 8: 8.10 is read as the number 8.1, use --text to keep it a text
--- compose.yml
+++ compose.yml (changed)
@@ -5,6 +5,6 @@
     ports:
       - 80
       # - 443
-    environment: {VERSION: "3.10", WORKERS: 8}
+    environment: {VERSION: "3.10", WORKERS: 8.10}
   db:
     image: postgres:18
dry run, nothing was written (1 line changed, 9 stay exactly as they are)
```

With a comment behind the new value, as in `'8080 # for the proxy'`, it takes the place of the old comment on that line. If the old value
is a text, this needs `--yaml`, otherwise the comment becomes part of the text. `move` in a [patch](programs.md) replaces the old comment too.

`--text` always writes a text, also an empty one or one with ` #`, which starts a comment in YAML. `--yaml` always reads YAML:

```console
$ ymlio set compose.yml services.web.ports '[80, 443]' --yaml --dry-run
--- compose.yml
+++ compose.yml (changed)
@@ -2,8 +2,7 @@
 services:
   web:
     image: 'python:3.12' # the slim one is too small
-    ports:
-      - 80
+    ports: [80, 443]
       # - 443
     environment: {VERSION: "3.10", WORKERS: 8}
   db:
dry run, nothing was written (1 line changed, 1 removed, 8 stay exactly as they are)
```

## Add

If only the last key is missing, it is added at the end of its map. `[+]` adds an item at the end of a list:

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
     environment: {VERSION: "3.10", WORKERS: 8}
   db:
     image: postgres:18
+    user: shop
dry run, nothing was written (2 lines added, 10 stay exactly as they are)
$ ymlio set compose.yml services.db.user shop 'services.web.ports[+]' 8080
note: compose.yml: services.db.user is a new key
changed compose.yml (2 lines added, 10 stay exactly as they are)
```

If more is missing, it could be a typo, so `set` stops. `--create` adds all of it:

```console
$ ymlio set compose.yml services.web.deploy.replicas 2
error: compose.yml: there is nothing at services.web.deploy: the keys are image, ports, environment. The rest of the path is missing too, --create adds all of it
$ ymlio set compose.yml services.web.deploy.replicas 2 --create
note: compose.yml: services.web.deploy is a new key
changed compose.yml (2 lines added, 12 stay exactly as they are)
```

## In many files at once

This part is being written.

## Edit one part in your editor

This part is being written.

## Delete

Comments directly above, beside and below an entry go with it. Comments after a blank line stay.

```console
$ ymlio delete compose.yml services.web.deploy 'services.web.ports[1]'
changed compose.yml (4 lines removed, 10 stay exactly as they are)
$ ymlio delete compose.yml 'services.web.ports[0]'
changed compose.yml (1 line changed, 1 removed, 8 stay exactly as they are)
$ cat compose.yml
# The shop
services:
  web:
    image: 'python:3.12' # the slim one is too small
    ports: []
    environment: {VERSION: "3.10", WORKERS: 8}
  db:
    image: postgres:18
    user: shop
```

An entry whose anchor is used elsewhere is not deleted.

With `-` as the file, both commands read standard input and print the changed text.

## Other ways

- [yq](https://github.com/mikefarah/yq) is better for queries, for a change that computes something and for JSON, XML or TOML. It writes
  the whole file again, so blank lines and indentation can change.
- PyYAML loses all comments when it writes a file. In a Python script, [ruamel.yaml](https://pypi.org/project/ruamel.yaml/) keeps them.
- `sed` keeps everything, but it only knows lines, so it also changes the same text in another place.

## Permissions, links and stopped commands

- A changed file keeps its owner, permissions and extended attributes. Its access list (ACL) is only kept on Linux.
- A symbolic link stays a link, and the file it leads to is changed. If that file is outside of the current folder, a note says where.
- The other names of a hard link keep the old content, and a note says so.
- If two commands change files in the same folder at the same moment, one waits or stops, so no change gets lost. A command for a folder
  and one for a folder below it do not see each other, so run them one after the other.
- If a command is killed while it writes many files, every later command says so, and the next change in this folder undoes the
  unfinished one first. To recognise its own notes about this, ymlio keeps a random key in `~/.local/state/ymlio`, on macOS in
  `~/Library/Application Support/ymlio` and on Windows in `%LOCALAPPDATA%\ymlio`.
