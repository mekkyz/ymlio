# Find out who changed a YAML value in git

`ymlio log` shows who changed one value of a YAML file, when and why, even after somebody formatted, renamed or split the file.

`git blame` cannot always tell you that, because it follows lines. After somebody sorted or formatted a file, it shows that commit for
every line. Here it only knows the last two commits, and `ymlio log` goes back to the first one:

<!-- run
commit() { GIT_AUTHOR_NAME=$1 GIT_COMMITTER_NAME=$1 GIT_AUTHOR_EMAIL=$1@example.org GIT_COMMITTER_EMAIL=$1@example.org GIT_AUTHOR_DATE="$2 10:00:00 +0000" GIT_COMMITTER_DATE="$2 10:00:00 +0000" git commit -q -m "$3"; }
git init -q
printf 'services:\n  db:\n    image: postgres:16\n  web:\n    image: nginx:1.25\n    ports: [80]\n' > compose.yml
git add -A && commit Ada 2026-01-12 "start the shop"
printf 'services:\n  db:\n    image: postgres:16\n  web:\n    image: nginx:1.27 # the page\n    ports: [80]\n' > compose.yml
git add -A && commit Sam 2026-02-03 "fix the security hole in nginx"
printf 'services:\n  frontend:\n    image: "nginx:1.27" # the page\n    ports:\n      - 80\n\n  db:\n    image: "postgres:16"\n' > compose.yml
git add -A && commit Sam 2026-03-20 "sort, format and a better name"
mkdir services
printf 'image: "nginx:1.27" # the page\nports:\n  - 80\n' > services/frontend.yml
printf 'image: "postgres:16"\n' > services/db.yml
git rm -q compose.yml && git add -A && commit Ada 2026-04-01 "one file for each service"
printf 'image: "nginx:1.29" # the page\nports:\n  - 80\n' > services/frontend.yml
git add -A && commit Ada 2026-05-06 "new nginx"
-->
```console
$ git blame -s services/frontend.yml
30f2b3c2 1) image: "nginx:1.29" # the page
48a2a983 2) ports:
48a2a983 3)   - 80
$ ymlio log services/frontend.yml image
2026-05-06  30f2b3c2  Ada  changed  "nginx:1.27" -> "nginx:1.29"        new nginx
2026-04-01  48a2a983  Ada  moved    from compose.yml services.frontend  one file for each service
            guess: 2 of 2 values match
2026-03-20  2e1e0dfe  Sam  renamed  services.web -> services.frontend   sort, format and a better name
            guess: 2 of 2 values match
2026-02-03  c2c5af06  Sam  changed  nginx:1.25 -> nginx:1.27            fix the security hole in nginx
2026-01-12  877e9afd  Ada  added    nginx:1.25                          start the shop
```

The service was in `compose.yml` before, and had another name there. ymlio finds such steps by comparing the files before and after a
commit. They are guesses, and the line below says how many values match.

## Ask by line, by time, or for the whole file

You do not need to know the path. A line number works too, here with only the newest change:

```console
$ ymlio log services/frontend.yml:1 --number 1
services/frontend.yml image
2026-05-06  30f2b3c2  Ada  changed  "nginx:1.27" -> "nginx:1.29"  new nginx
```

Without a path you get every value with its last change:

```console
$ ymlio log services/frontend.yml
2026-05-06  30f2b3c2  Ada  image     "nginx:1.29"  new nginx
2026-01-12  877e9afd  Ada  ports[0]  80  start the shop
```

A value that was removed is not in that list. For those, and to see all changes since a certain day, give `''` as the path:

```console
$ ymlio log services/frontend.yml '' --since 2026-04-15
2026-05-06  30f2b3c2  Ada  new nginx
  changed  image  "nginx:1.27" -> "nginx:1.29"
```

`--since` also takes words, such as `'2 weeks ago'`. `--patch` shows the changed lines below each commit, and `--comments` adds the commits
that only changed a comment. For scripts there is [JSON](programs.md#json). If you have the file open with `ymlio FILE`, `h` shows the older
values.

## When ymlio follows a list

An item in a list has no name of its own, so ymlio looks for the same `name` or `id` in the older version, then for the same content. If
neither helps, it takes the item at the same position. That can be another item, so look at the lines with `--patch` then.

In a list such as `[PORT=80, DEBUG=1]`, the path `env[PORT=]` finds the item by the text in front of the `=`. `log` does not show a commit
that only changed the order of a list. If the order matters, as in `command`, compare two versions with [`ymlio diff`](diff.md).

## Merges, rebases and shallow clones

If both sides of a merge had the value, `log` follows the main line, and a merge itself is only listed if it changed the value. The dates
are those of the commits on your branch, so after a rebase they are newer than the ones that `git log` shows. Build servers often fetch only
the newest commit, and then the history ends there. In GitHub Actions, `fetch-depth: 0` for `actions/checkout` fetches everything.

## When git is enough

If nobody ever sorted, formatted, renamed or split the file, `git blame` gives the same answer and is faster. To look for a text in the
history of all files, use `git log -S TEXT`.

### After a commit that only formatted

If one commit formatted the file, `git blame` can leave it out. Here the last commit only wrote the quotes and the spaces in another way:

<!-- run
mkdir formatted && cd formatted && git init -q
commit() { GIT_AUTHOR_NAME=$1 GIT_COMMITTER_NAME=$1 GIT_AUTHOR_EMAIL=$1@example.org GIT_COMMITTER_EMAIL=$1@example.org GIT_AUTHOR_DATE="$2 10:00:00 +0000" GIT_COMMITTER_DATE="$2 10:00:00 +0000" git commit -q -m "$3"; }
printf 'the shop\n' > readme.txt
git add -A && commit Ada 2026-01-11 "a first line"
printf 'web:\n    image: nginx:1.25\n    restart: always\n' > web.yml
git add -A && commit Ada 2026-01-12 "start the shop"
printf 'web:\n    image: nginx:1.27\n    restart: always\n' > web.yml
git add -A && commit Sam 2026-02-03 "fix the security hole in nginx"
printf 'web:\n  image: "nginx:1.27"\n  restart: "always"\n' > web.yml
git add -A && commit Sam 2026-03-20 "format"
-->
```console
$ cd formatted && git blame -s web.yml
003b01bd 1) web:
9be42cc7 2)   image: "nginx:1.27"
9be42cc7 3)   restart: "always"
$ cd formatted && git blame -s --ignore-rev HEAD web.yml
003b01bd 1) web:
934159ce 2)   image: "nginx:1.27"
003b01bd 3)   restart: "always"
```

In a real repository, write the ids of such commits into a file `.git-blame-ignore-revs`, one on each line, and run
`git config blame.ignoreRevsFile .git-blame-ignore-revs`. GitHub and GitLab read this file too. If the commit also sorted the file, git often
does not find the older line.

---

Next: [see the changed values and not the changed lines in `git diff`](diff.md#in-git-diff)
