# Split a Docker Compose file into multiple files and back

`confq split` writes each service of a `compose.yml` into its own file, and `confq combine` puts the files back into it. What you did
not change stays the same, byte for byte.

## Do you need this?

Compose can read several files itself. If nothing needs the one big file, use
[`include`](https://docs.docker.com/reference/compose-file/include/), and there is nothing to put back:

```yaml
name: shop
include:
  - web/compose.yml
  - database/compose.yml
```

Each of these files is a normal Compose file with its own `services:` line. `docker compose up` starts all of them together, and a service
can name one from another file in `depends_on`. Paths such as `./html` start at the folder of the file they are in, but an anchor (`&name`)
is only known in its own file. `include` needs [Compose 2.20](https://github.com/docker/compose/releases/tag/v2.20.0) or newer, and
`docker compose config` shows the result.

More than one `-f`, as in `docker compose -f compose.yml -f test.yml up`, is for
[changes on top of another file](https://docs.docker.com/compose/how-tos/multiple-compose-files/merge/), such as other ports for a test.
There all paths start at the folder of the first file.

confq is for a file that has to stay in one piece, because a server, a program or other people expect it. For example, `docker stack deploy`
does not know `include`. The parts that confq writes have no `services:` line, so they do not fit into `include`.

If you only want to change one service now and then, `confq edit compose.yml services.cart`
[opens that part in your editor](changing-values.md#edit-one-part-in-your-editor) and leaves no second copy.

## Split it

<!-- file: compose.yml -->
```yaml
name: shop

x-defaults: &defaults
  restart: always
  environment:
    DB_PORT: 5432

services:
  web:
    <<: *defaults
    image: nginx:1.27

  cart:
    <<: *defaults
    image: shop/cart:2.1

  # only the shop can reach it
  db:
    image: postgres:17
```

`--at` says where to take the file apart, and `-o` is the folder for the parts. With another path it works for every other YAML file.

```console
$ confq split compose.yml --at services -o services
note: compose.yml: lines 10, 14: the alias *defaults leads to another part, its value is written out in full
created services/web.yml
created services/cart.yml
created services/db.yml
the way back: confq combine services --into compose.yml --at services
$ cat services/db.yml
# only the shop can reach it
image: postgres:17
```

One service is one file, and a comment above it goes along. The note is about
[the values that `web` and `cart` share](#values-that-services-share-with-an-anchor).

`compose.yml` is still there and unchanged, so you have two copies now. You edit the parts, the server gets `compose.yml`, and both go into
git.

## Change a part and put it back

Edit `services/cart.yml` in your editor or with `confq set`. `check` says what does not match:

```console
$ confq set services/cart.yml image shop/cart:2.2
changed services/cart.yml (1 line changed, 4 stay exactly as they are)
$ confq check compose.yml services --at services
services/cart.yml: ~ image: shop/cart:2.1 -> shop/cart:2.2
compose.yml: 1 of 3 parts is missing or different
  tip: confq combine services --into compose.yml --at services puts the parts into compose.yml
  tip: confq split compose.yml -o services --force --at services writes the parts again
```

`combine` puts it back, and with `--dry-run` it only shows the lines:

```console
$ confq combine services --into compose.yml --at services --dry-run
replaced: services.cart (line 14) with services/cart.yml
--- compose.yml
+++ compose.yml (changed)
@@ -12,7 +12,7 @@
 
   cart:
     <<: *defaults
-    image: shop/cart:2.1
+    image: shop/cart:2.2
 
   # only the shop can reach it
   db:
dry run, nothing was written (1 line changed, 18 stay exactly as they are)
$ confq combine services --into compose.yml --at services
replaced: services.cart (line 14) with services/cart.yml
changed compose.yml (1 line changed, 18 stay exactly as they are)
```

## The parts win

`combine` does not look at dates. If a part and `compose.yml` differ, the text of the part is written, even if the other one is newer. Say
a colleague updates nginx, but does it in `compose.yml`:

```console
$ confq set compose.yml services.web.image nginx:1.29
changed compose.yml (1 line changed, 18 stay exactly as they are)
$ confq check compose.yml services --at services
services/web.yml: ~ image: nginx:1.29 -> nginx:1.27
compose.yml: 1 of 3 parts is missing or different
  tip: confq combine services --into compose.yml --at services puts the parts into compose.yml
  tip: confq split compose.yml -o services --force --at services writes the parts again
```

The line with `~` shows what `combine` would do: go back to 1.27. What helps depends on who changed what:

- Only `compose.yml` was changed: `split --force` writes the parts again.
- Only parts were changed: `combine`, as above.
- Both were changed: write the newer values into the parts first, here with `confq set services/web.yml image nginx:1.29`, and then run
  `combine`. `split --force` would overwrite your own work.
- Somebody added a service to `compose.yml`, for example `mail`: `confq split compose.yml --at services -o services --only mail` writes
  only this part, and your other parts stay as they are.

Here only `compose.yml` was changed:

```console
$ confq split compose.yml --at services -o services --force
note: compose.yml: lines 10, 14: the alias *defaults leads to another part, its value is written out in full
changed services/web.yml
2 files stayed as before
the way back: confq combine services --into compose.yml --at services
```

`check` compares values, so it does not see a comment that differs. `combine --dry-run` shows that too. To notice such changes early, let
[GitHub or a commit hook](github-actions.md) run `check`.

## Values that services share with an anchor

In this file, the anchor `&defaults` gives a name to a block, and the alias `*defaults` uses the block again. A part is a file of its own
and cannot see the block, so `split` writes the values out:

```console
$ cat services/cart.yml
<<:
  restart: always
  environment:
    DB_PORT: 5432
image: shop/cart:2.2
```

As long as you leave these lines alone, `combine` keeps the short `<<: *defaults` in `compose.yml`. It gets dangerous when you change the
shared block after the split:

```console
$ confq set compose.yml x-defaults.environment.DB_PORT 5433
note: compose.yml: lines 10, 14: the alias *defaults gets the new value too
changed compose.yml (1 line changed, 18 stay exactly as they are)
$ confq combine services --into compose.yml --at services --dry-run
replaced: services.web (line 10) with services/web.yml
replaced: services.cart (line 14) with services/cart.yml
--- compose.yml
+++ compose.yml (changed)
@@ -7,11 +7,17 @@
 
 services:
   web:
-    <<: *defaults
+    <<:
+      restart: always
+      environment:
+        DB_PORT: 5432
     image: nginx:1.29
 
   cart:
-    <<: *defaults
+    <<:
+      restart: always
+      environment:
+        DB_PORT: 5432
     image: shop/cart:2.2
 
   # only the shop can reach it
dry run, nothing was written (2 lines changed, 6 added, 17 stay exactly as they are)
```

The parts still have the old port, and the parts win. The old port would come back in both services, and the block would no longer be
shared. So change shared values in `compose.yml`, and run `split --force` before you touch a part.

<!-- run
confq split compose.yml --at services -o services --force 2> /dev/null
-->
If the block with the `&` is inside of a service, change it in the part of this service, run `combine` and then `split --force`. Otherwise
the other parts keep the old values, and the next `combine` writes them back into `compose.yml`.

## New, renamed and deleted parts

A new file in `services` becomes a new entry at the end. If a file is missing, `combine` stops. Think first whether the file was ever there:
if somebody added the service to `compose.yml`, `--delete` would remove it again, and you need [`split --only`](#the-parts-win). If you
deleted the file yourself, `--delete` says that you mean it:

```console
$ rm services/db.yml
$ confq combine services --into compose.yml --at services
error: in services: the part db.yml is missing. Bring it back, or use --delete to remove its entry from compose.yml

  tip: confq combine services --into compose.yml --at services --delete --dry-run shows what would go
$ confq combine services --into compose.yml --at services --delete
removed: services.db (line 19), because services/db.yml is gone
changed compose.yml (4 lines removed, 15 stay exactly as they are)
```

If you rename a file, that is a deleted part and a new one, so it needs `--delete` too.

Without `--at`, a comment at the top of the file, such as a copyright line, goes into the first part, and `--delete` removes it with that
part. A note names the comment. If you want to keep it, write it back to the top of the file afterwards.

In the other direction, `split` never deletes a file. If a service is gone from `compose.yml`, a new split names the old part. Remove that
part, or the next `combine` brings the service back.

If you split with `--by`, `--name` or `--json`, give `check` and `combine` the same flags. `--json` is for
[JSON files](json.md#one-file-for-each-key).

## Check it yourself

Docker Compose can tell you whether the file still means the same. Ask it before and after:

<!-- not run: needs Docker -->
```sh
docker compose config > before.txt
confq combine services --into compose.yml --at services
docker compose config > after.txt
diff before.txt after.txt
```

`diff` shows only what you changed yourself. confq makes no backup file, so commit before you combine, and `git restore compose.yml` takes
you back.

## A new file from many parts

Without `--into`, `combine` makes a new file from a folder, with one key for each file. Here `conf` has `app.yml` and `motd.txt`:

<!-- run
mkdir conf
printf 'port: 80 # the page\n' > conf/app.yml
printf 'hello\n' > conf/motd.txt
-->
```console
$ confq combine conf -o all.yml
created all.yml
$ cat all.yml
app.yml:
  port: 80 # the page
motd.txt:
  __RAW: |
    hello
```

A file that is not YAML becomes a text below `__RAW`, and `split` writes it back as it was. `--short-keys` turns the key `app.yml` into
`app`. You can run the command again after a change, and `all.yml` is written anew. If you deleted a file in `conf`, `combine` stops, and
`--force` takes the old entry out.

If you split this new file, every part has the same values and comments as before. A `---`, blank lines at both ends, the indentation of
the whole part and the kind of line break can be different.

---

Next: [let GitHub or a commit hook check that the file and its parts match](github-actions.md)
