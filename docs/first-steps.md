# Your first split in ten minutes

Here you take a small Docker Compose file apart with ymlio, change one part, add another one and put everything back together.

At the end you have a git folder in which a commit stops if the file and its parts do not match. You need a terminal, and `git` for the
last step.

## Install it

<!-- not run: loads from the internet -->
```sh
curl -fsSL https://ymlio.com/install.sh | sh
```

This is the line for Linux and macOS, [Windows has its own](installation.md#windows). See if it worked:

<!-- not run: the version changes with each release -->
```sh
ymlio version
```

If your shell does not find `ymlio`, add the line that the script printed to `~/.bashrc` or `~/.zshrc` and open a new terminal.

## Write a compose.yml

Make an empty folder, go into it and save this as `compose.yml`:

<!-- file: compose.yml -->
```yaml
# The shop on my laptop
name: shop

services:
  # the page that people see
  web:
    image: nginx:1.27   # the same as on the server
    ports: ["8080:80"]

  db:
    image: postgres:17
    environment:
      POSTGRES_PASSWORD: only-for-my-laptop
```

The comments and the odd spaces are there on purpose. After the way back you can see that they are still the same.

## Look at it and change a value

Type `ymlio compose.yml`. The keys of the file are on the left, its text is on the right. Now change the version of nginx:

1. Type `/` and then `image`, and press enter. This takes you to the first `image`, the one of `web`.
2. Press enter again to open its value. Delete the `7`, type `9` and press enter. The value is `nginx:1.29` now, but the file has not
   changed yet: the top line says `1 line changed`, and that is waiting for you to save it.
3. Press `s`. You see the old and the new line, and enter writes the file.
4. Press `q` to quit.

Below the changed line, ymlio also showed the command that does the same: `ymlio set compose.yml services.web.image nginx:1.29`. The rest of
this page uses such commands.

<!-- run
ymlio set compose.yml services.web.image nginx:1.29 2> /dev/null
-->

## Split it

`--at services` says where to take the file apart, and `-o services` is the folder for the parts:

```console
$ ymlio split compose.yml --at services -o services
created services/web.yml
created services/db.yml
the way back: ymlio combine services --into compose.yml --at services
$ cat services/web.yml
# the page that people see
image: nginx:1.29   # the same as on the server
ports: ["8080:80"]
```

Each service has its own file now, and the comments went along. `compose.yml` is still there and has not changed. So there are two copies
of each service, and from now on you edit the parts. ymlio also prints the command that puts them back, you need it in a moment.

## Add a service

Save this as `services/report.yml`:

<!-- file: services/report.yml -->
```yaml
# mails the sales of the day
image: shop/report
environment: {PYTHON_VERSION: 3.10}
```

Before it goes anywhere, let ymlio look for mistakes:

```console
$ ymlio lint services
services/report.yml:3:31: This is read as a number, so 3.10 becomes 3.1. Write "3.10" in quotes if it is a version or a name. (lost-zero)
1 finding in 1 of 3 files
```

Without quotes, `3.10` is a number, and as a number it is the same as 3.1. `--text` writes the quotes for you:

```console
$ ymlio set services/report.yml environment.PYTHON_VERSION 3.10 --text
changed services/report.yml (1 line changed, 2 stay exactly as they are)
```

## Put it back

`combine` writes the parts into `compose.yml`. With `--dry-run` it only shows what it would do:

```console
$ ymlio combine services --into compose.yml --at services --dry-run
new: services.report from services/report.yml
--- compose.yml
+++ compose.yml (changed)
@@ -11,3 +11,8 @@
     image: postgres:17
     environment:
       POSTGRES_PASSWORD: only-for-my-laptop
+
+  report:
+    # mails the sales of the day
+    image: shop/report
+    environment: {PYTHON_VERSION: "3.10"}
dry run, nothing was written (5 lines added, 13 stay exactly as they are)
```

The lines with a `+` are new, and nothing else is different. Run it again without `--dry-run`:

```console
$ ymlio combine services --into compose.yml --at services
new: services.report from services/report.yml
changed compose.yml (5 lines added, 13 stay exactly as they are)
$ cat compose.yml
# The shop on my laptop
name: shop

services:
  # the page that people see
  web:
    image: nginx:1.29   # the same as on the server
    ports: ["8080:80"]

  db:
    image: postgres:17
    environment:
      POSTGRES_PASSWORD: only-for-my-laptop

  report:
    # mails the sales of the day
    image: shop/report
    environment: {PYTHON_VERSION: "3.10"}
```

Your comments, the empty lines and the three spaces behind `nginx:1.29` are still there.

## Let git watch over it

Sooner or later somebody changes a part and forgets `combine`. `ymlio check` notices that, and git can run it before each commit. Make the
folder a repository first:

<!-- not run: the hidden commands below do it -->
```sh
git init
```

<!-- run
git init -q
git config user.name Ada
git config user.email ada@example.org
-->

Git runs the file `.git/hooks/pre-commit` before a commit and stops if it fails. These two lines write the file and allow git to run it. On
Windows, type them in Git Bash, which comes with Git for Windows.

```console
$ printf '#!/bin/sh\nymlio check compose.yml services --at services\n' > .git/hooks/pre-commit
$ chmod +x .git/hooks/pre-commit
$ git add . && git commit --quiet --message 'the shop'
compose.yml fits, 3 parts checked
```

Now change a part, and try to commit it without `combine`:

```console
$ ymlio set services/db.yml image postgres:18
changed services/db.yml (1 line changed, 2 stay exactly as they are)
$ git add . && git commit --quiet --message 'new database'
services/db.yml: ~ image: postgres:17 -> postgres:18
compose.yml: 1 of 3 parts is missing or different
  tip: ymlio combine services --into compose.yml --at services puts the parts into compose.yml
  tip: ymlio split compose.yml -o services --force --at services writes the parts again
```

There is no commit, because `compose.yml` still has the old database. The hook looks at the files in your folder and not at what you added,
so always add `compose.yml` and the parts together, as `git add .` does. Put the part back and try again:

```console
$ ymlio combine services --into compose.yml --at services
replaced: services.db (line 11) with services/db.yml
changed compose.yml (1 line changed, 17 stay exactly as they are)
$ git add . && git commit --quiet --message 'new database'
compose.yml fits, 3 parts checked
```

## Now with your own file

You have a small file for each service, and one `compose.yml` that the server gets. Try the same with a copy of your own file: split the
copy, run `ymlio check` and `combine`, and see that nothing is different.

If several services share values with `&` and `*`, read
[how that works after a split](way-back.md#values-that-services-share-with-an-anchor) before you begin.

---

Next: [split a Docker Compose file and put it back](way-back.md), or [a Kubernetes manifest](documents.md)
