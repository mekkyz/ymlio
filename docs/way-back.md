# Split a Docker Compose file and put it back

`ymlio split` writes each service of a `compose.yml` into its own file, and `ymlio combine` puts the parts back into it. What you did
not change stays the same, byte for byte. Every other YAML file works in the same way.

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

`--at` says where to take the file apart. `split` also prints the command for the way back:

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

Comments above a key or beside it go into the part.

If nothing changed, the file stays as it is:

```console
$ ymlio combine services --into compose.yml --at services
compose.yml stays as it is, nothing is different
```

Now change one part and add another one. `check` shows what does not match and ends with exit code 1:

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
  tip: ymlio split compose.yml -o services --force --at services writes the parts again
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
dry run, nothing was written (1 line changed, 3 added, 12 stay exactly as they are)
$ ymlio combine services --into compose.yml --at services
replaced: services.web (line 6) with services/web.yml
new: services.cache from services/cache.yml
changed compose.yml (1 line changed, 3 added, 12 stay exactly as they are)
$ ymlio check compose.yml services --at services
compose.yml fits, 3 parts checked
```

## The parts win

This part is being written.

## Values that several services share

This part is being written.

## New, renamed and deleted parts

This part is being written.

## Rules

- The parts win. If the file was changed after the split, a different part replaces the newer text. Every replaced part is named, so
  look at `--dry-run` first.
- Use the same `--at`, `--by` and `--name` as for the split.
- The key `web` becomes the file `web.yml`, and a key with a dot such as `.base` becomes `.base.yml`. Only a text (`__RAW`) keeps its
  name, such as `.env`.
- `split` never deletes a file. If an entry is gone from `compose.yml`, a new split into the same folder names its old part. Remove that
  file, or `combine` adds the entry again.
- A new YAML file becomes a new entry at the end. Its key is the file name without `.yml`, or with it if most other keys have it.
- Files that are not YAML only become new entries if the file already has such texts (`__RAW`).
- If the parts are in the same folder as the file itself, other files there are not taken for new parts.
- A missing part is an error. `--delete` removes its entry:

```console
$ rm services/db.yml
$ ymlio combine services --into compose.yml --at services
error: in services: the part db.yml is missing. Bring it back, or use --delete to remove its entry from compose.yml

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

If an alias (`*name`) has its anchor in another part, `split` writes the full value in its place. `combine` brings the alias back,
unless you changed that value: then the value stays there, and the alias is gone.

If you change the part with the anchor, the alias follows, and `combine` names the other parts that still have the old value.

## If you want to keep the parts

Compose can read several files itself, with [include](https://docs.docker.com/compose/how-tos/multiple-compose-files/include/) or with
more than one `-f`. If nothing needs the one file any more, this is the better way and you do not have to put anything back. An alias
only reaches an anchor in the same file there, so write such values out. ymlio is for a file that has to stay in one piece, because
a server, another program or other people use it.

## Without the old file

`combine` without `--into` makes a new file, with the parts sorted by name. It overwrites an older result, also if somebody changed an
entry there by hand. If an entry has no file any more, or if a comment between the entries would be lost, it stops and names them.
`--force` overwrites every file. `--short-keys` gives the keys `cache` and `web` instead of `cache.yml` and `web.yml`:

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
