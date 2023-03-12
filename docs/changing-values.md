# Change, add and delete values

`set` and `delete` change only the lines they have to. All changes of one call are made, or none.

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

Without quotes, YAML reads `3.10` as the number 3.1, and some programs read `no` as false. In place of a text, `set` writes
a text again and keeps its quotes, or adds them if they are needed:

```console
$ ymlio set compose.yml services.web.environment.VERSION 3.10
note: compose.yml: line 8: the old value is a text, so 3.10 is written as a text too, use --yaml if it is something else
changed compose.yml (1 line changed, 9 stay exactly as they are)
$ ymlio get compose.yml services.web.environment
{VERSION: "3.10", WORKERS: 4}
```

In place of a number, true, false, an empty value, a map or a list, and for a new key, the value is read as YAML:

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
this is only a trial, nothing was written (1 line changed, 9 stay exactly as they are)
```

`--text` writes a text in any case, and `--yaml` reads YAML in any case:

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
this is only a trial, nothing was written (1 line changed, 1 removed, 8 stay exactly as they are)
```

## Add

If only the last key is missing, it is added at the end of its map. `[+]` adds an item at the end of a list, below comments
that stand directly under the last item:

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
this is only a trial, nothing was written (2 lines added, 10 stay exactly as they are)
$ ymlio set compose.yml services.db.user shop 'services.web.ports[+]' 8080
note: compose.yml: services.db.user is a new key
changed compose.yml (2 lines added, 10 stay exactly as they are)
```

If more than the last key is missing, it could be a typing mistake, so `set` stops. `--create` adds all of it:

```console
$ ymlio set compose.yml services.web.deploy.replicas 2
error: compose.yml: there is nothing at services.web.deploy: the keys are image, ports, environment, and 1 step after it is missing too, use --create to add them
$ ymlio set compose.yml services.web.deploy.replicas 2 --create
note: compose.yml: services.web.deploy is a new key
changed compose.yml (2 lines added, 12 stay exactly as they are)
```

## Delete

Comments directly above, beside and below an entry go with it. Comments behind a blank line stay.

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

An entry whose anchor is used in another place is not deleted.

With `-` as the file, both commands read standard input and print the changed text.

## What stays with the file

- The owner, the rights and the extended attributes, on Linux also the access list (ACL). On macOS and Windows an access list is
  not copied, the file gets the one of its folder there.
- A symbolic link stays a link, and the file behind it is changed. If that file is outside of the current folder, a note says where.
- A second name (a hard link) keeps the old content. A note says so.

If a command is killed while it writes many files, some are new and some are old. Every command says so, and the next change in
this folder takes the new ones back first. ymlio only believes notes of such a run that you wrote on this computer. For that it
keeps a random key in `~/.local/state/ymlio`, on macOS in `~/Library/Application Support/ymlio` and on Windows in
`%LOCALAPPDATA%\ymlio`.
