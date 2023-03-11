# Split, change and put back

`split` takes a file apart, `combine --into` puts the parts back into the same file. Everything that you did not change
stays byte for byte as it was: comments, blank lines, quotes, the order of the keys and the spaces.

<!-- file: compose.yml -->
```yaml
name: demo

services: # all of them
  # the page
  web:
    image:   "nginx:1.25"   # pinned
    ports: [80, 443]

  db:
    image: postgres

volumes:
  data:
```

`--at` says where to take the file apart. At its end, `split` names the command for the way back:

```console
$ ymlio split compose.yml --at services -o services
created services/web.yml
created services/db.yml
the way back: ymlio combine services --into compose.yml --at services
$ cat services/web.yml
# all of them
# the page
image:   "nginx:1.25"   # pinned
ports: [80, 443]
```

A comment above a key or beside it goes into the part, because it would be lost otherwise.

If nothing changed, the file stays as it is:

```console
$ ymlio combine services --into compose.yml --at services
compose.yml stays as it is, nothing is different
```

Now change one part and add another one. `check` shows what does not fit, and its exit code is 1:

```console
$ ymlio set services/web.yml image nginx:1.29
changed services/web.yml (1 line changed, 3 stay exactly as they are)
$ echo 'image: redis' > services/cache.yml
$ ymlio check compose.yml services --at services
services/web.yml: ~ image: nginx:1.25 -> nginx:1.29
services/cache.yml: the file has no entry in compose.yml
compose.yml: 1 of 2 parts is missing or different
1 file in services is new
  tip: ymlio combine services --into compose.yml --at services puts the parts into compose.yml
  tip: ymlio split compose.yml -o services --force --at services writes the parts anew
```

`--dry-run` shows the lines before anything is written:

```console
$ ymlio combine services --into compose.yml --at services --dry-run
replaced: services.web (line 6) with services/web.yml
new: services.cache from services/cache.yml
--- compose.yml
+++ compose.yml (changed)
@@ -3,11 +3,14 @@
 services: # all of them
   # the page
   web:
-    image:   "nginx:1.25"   # pinned
+    image:   "nginx:1.29"   # pinned
     ports: [80, 443]
 
   db:
     image: postgres
 
+  cache:
+    image: redis
+
 volumes:
   data:
this is only a trial, nothing was written (1 line changed, 3 added, 12 stay exactly as they are)
$ ymlio combine services --into compose.yml --at services
replaced: services.web (line 6) with services/web.yml
new: services.cache from services/cache.yml
changed compose.yml (1 line changed, 3 added, 12 stay exactly as they are)
$ ymlio check compose.yml services --at services
compose.yml fits, 3 parts checked
```

## What the rules are

- The folder decides. If the file was changed after the split, a part that is different replaces the newer text. Every
  replaced part is named, so look at `--dry-run` first.
- Use the same `--at`, `--by` and `--name` as for the split.
- A new YAML file becomes a new entry at the end. Its key is the name without `.yml`, or with it if most other keys have it.
- Files that are not YAML only become entries if the file already holds such texts (`__RAW`).
- If the parts lie in the same folder as the file itself, other files there do not count as new parts.
- A missing part is an error, because nobody knows whether it was meant. `--delete` removes its entry:

```console
$ rm services/db.yml
$ ymlio combine services --into compose.yml --at services
error: in services: the part db.yml is missing. Bring them back, or use --delete to remove their entries from compose.yml

  tip: ymlio combine services --into compose.yml --at services --delete --dry-run shows what would go
$ ymlio combine services --into compose.yml --at services --delete
removed: services.db (line 10), because services/db.yml is gone
changed compose.yml (3 lines removed, 13 stay exactly as they are)
$ cat compose.yml
name: demo

services: # all of them
  # the page
  web:
    image:   "nginx:1.29"   # pinned
    ports: [80, 443]

  cache:
    image: redis

volumes:
  data:
```

## Aliases

An alias (`*name`) whose anchor is in another part is written out in full when the file is split. On the way back the
alias stays, as long as its lines were not changed. If the part with the anchor changed, the alias follows it, and
`combine` says which other part still has the old value.

If you change a value inside a text that was written out, only this place can get it. So the alias there is replaced by
its full value.

## Without the old file

`combine` without `--into` makes a new file. An older result of ymlio is overwritten, and any other file only with `--force`. The
files of a folder are sorted by name then, so the order that the keys once had is gone. `--short-keys` gives the keys `db` and `web` and not `db.yml` and `web.yml`:

```console
$ ymlio combine services --stdout --short-keys
cache:
  image: redis
web:
  # all of them
  # the page
  image:   "nginx:1.29"   # pinned
  ports: [80, 443]
```
