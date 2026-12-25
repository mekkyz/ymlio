# Compare two YAML, JSON or TOML files by meaning, also in git diff

`confq diff` shows which values are different in two YAML, JSON or TOML files. Lines that only moved, comments and quotes do not count.

<!-- file: compose.yml -->
```yaml
services:
  web:
    image: nginx:1.27 # the page
    ports: ["80:80"]
  db:
    image: postgres:17
```

Somebody sorted this file, wrote the list in another way, updated nginx and added a port:

<!-- file: compose.new.yml -->
```yaml
services:
  db:
    image: "postgres:17"
  web:
    ports:
      - "80:80"
      - "443:443"
    image: nginx:1.29
```

A plain `diff` shows 10 lines here, and `confq diff` the two things that count:

```console
$ diff compose.yml compose.new.yml | grep -c '^[<>]'
10
$ confq diff compose.yml compose.new.yml
~ services.web.image: nginx:1.27 -> nginx:1.29
+ services.web.ports[1]: 443:443
```

`~` is a changed value, `+` is only in the second file and `-` only in the first. For a list the order counts, because in a `command` it
matters. An item at another place gets a `>`:

<!-- run
printf 'command: [migrate, serve]\n' > old.yml
printf 'command: [serve, migrate]\n' > new.yml
-->
```console
$ cat old.yml new.yml
command: [migrate, serve]
command: [serve, migrate]
$ confq diff old.yml new.yml
> command[0]: migrate is now at [1]
```

If something differs, the exit code is 1, as with `diff`. Both names have to be files, not folders.

[TOML files](toml.md#compare-two-versions) such as `Cargo.toml` work too, and so do [INI files](ini.md), and [`.env` files](env.md) without their values.

## Two versions of a chart

A template cannot be compared by meaning, but its result can. In bash and zsh, `<( )` passes the output of a command as if it was a file:

<!-- not run: needs Helm and two versions of a chart -->
```sh
confq diff <(helm template old) <(helm template new)
```

Objects are compared by kind and name, even if the new chart writes them in another order. For one of the two files you can also give `-`
and send it through a pipe:

```console
$ cat compose.new.yml | confq diff compose.yml -
~ services.web.image: nginx:1.27 -> nginx:1.29
+ services.web.ports[1]: 443:443
```

## In git diff

Git can call `confq diff` for YAML, JSON and TOML files. In your repository, `.gitattributes` says for which files, and `git config` says
what to call:

<!-- run
git init -q
git config user.name Ada
git config user.email ada@example.org
-->
```console
$ echo '*.yml diff=confq' >> .gitattributes
$ git config diff.confq.command 'confq diff --'
$ git add . && git commit --quiet --message 'the shop'
$ confq set compose.yml services.db.image postgres:18
changed compose.yml (1 line changed, 5 stay exactly as they are)
$ git diff
confq diff compose.yml
~ services.db.image: postgres:17 -> postgres:18
```

Commit `.gitattributes`. The setting of `git config` is only on your computer, so everybody else sees the usual diff until they set it too.
For `.yaml`, `.json` and `.toml` files add a line each, such as `*.toml diff=confq`.

`git diff --no-ext-diff` shows the lines again. `git log -p` always shows lines, unless you add `--ext-diff`. `git diff` itself never passes
on the exit code of `confq diff`, so in a script call `confq diff` directly.

## If another tool fits better

[dyff](https://github.com/homeport/dyff) compares by meaning as well. It can leave out changes of the order in lists
(`--ignore-order-changes`), and `kubectl diff` can use it to compare your files with the cluster. If you want to see the changed lines but
not the changed spaces, `git diff -w --no-ext-diff` is enough. But it also hides a key that moved to another place only by its indentation.

---

Next: [check your files on every push](github-actions.md)
