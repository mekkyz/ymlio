# Find out who changed a YAML value in git

`ymlio log` shows who changed one value of a YAML file, when and why. `git blame` follows lines: after somebody sorted or formatted a
file, it shows that commit for every line. `ymlio log` follows the value.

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

Here the service was renamed, and later the file was split. ymlio follows such steps by comparing the two versions. These are
guesses and are marked as such.

## More ways to ask

By line instead of path, and only the newest change:

```console
$ ymlio log services/frontend.yml:1 --number 1
services/frontend.yml image
2026-05-06  30f2b3c2  Ada  changed  "nginx:1.27" -> "nginx:1.29"  new nginx
```

Without a path, every value with its last change:

```console
$ ymlio log services/frontend.yml
2026-05-06  30f2b3c2  Ada  image     "nginx:1.29"  new nginx
2026-01-12  877e9afd  Ada  ports[0]  80  start the shop
```

- `''` as the path lists all changes of the file, also removed values. The list without a path does not have them.
- `--patch` shows the lines of each change.
- `--since '2 weeks ago'` and `--number 5` shorten the list. Without a path, `--since` says if values were removed.
- `--comments` also lists commits that only changed a comment.
- `--format json` is for [scripts](programs.md#json).

## Good to know

- If nobody ever sorted, formatted or renamed the file, `git blame` is enough and faster. To find a text in the history of all files, use
  `git log -S TEXT`.
- It needs the program `git` and changes nothing.
- It recognises the items of a list by name or id, then by content. If neither helps, it goes by the position, and a note says so.
  If a whole list was removed and came back, it goes by the position without a note.
- If only the order of a list changed, `log` does not show it, although the order can matter, as in `command`. `ymlio diff` between two
  versions shows it.
- An item such as `PORT=80` has the path `env[PORT=]`, and an item `HOST` without `=` has `env[HOST=]`. The other
  commands understand this form too.
- `False` and `false` are the same value, and so are `1.0` and `1.00`. `yes` and `true` are not, because some programs read `yes` as text.
- Changes of the last seven days have a time of day. It is the time of the commit on your clock, as for `--since`. After a rebase it
  is later than the time in `git log`, and the JSON has both.
- If both sides of a merge have the value, it follows the main line. If the merge took the whole file of a branch, it follows the
  branch, as `git log` does. A merge is listed if it changed a value or brought an old one back. A note says what it did not take from a side.
- In a shallow clone, as on many build servers, it only sees the commits that are there.
- In the [interactive view](view.md), `h` shows the older values.
