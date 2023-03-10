# The history of one value

`git log` and `git blame` know lines. After somebody sorted or formatted a file, they show that commit for every line.
`ymlio log` follows the value.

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

Here the service had another name before, and then the file was taken apart. ymlio goes on after such steps. They are
guesses from what the two versions have in common, and each one says so.

## Other questions

A line is enough in place of a path:

```console
$ ymlio log services/frontend.yml:1
services/frontend.yml image
2026-05-06  30f2b3c2  Ada  changed  "nginx:1.27" -> "nginx:1.29"        new nginx
2026-04-01  48a2a983  Ada  moved    from compose.yml services.frontend  one file for each service
            guess: 2 of 2 values match
2026-03-20  2e1e0dfe  Sam  renamed  services.web -> services.frontend   sort, format and a better name
            guess: 2 of 2 values match
2026-02-03  c2c5af06  Sam  changed  nginx:1.25 -> nginx:1.27            fix the security hole in nginx
2026-01-12  877e9afd  Ada  added    nginx:1.25                          start the shop
```

Without a path, each value is listed with its last change:

```console
$ ymlio log services/frontend.yml
2026-05-06  30f2b3c2  Ada  image     "nginx:1.29"  new nginx
2026-01-12  877e9afd  Ada  ports[0]  80  start the shop
```

A value that was removed is not in this list. `ymlio log FILE ''` lists every change of the whole file.

- `--patch` shows the lines of each change.
- `--since '2 weeks ago'` and `--number 5` make the list shorter. Without a path, `--since` says if values were removed.
- `--comments` lists commits that only changed a comment too.
- `--format json` is for programs, see [scripts](programs.md#json).

## Good to know

- It reads the history with the program `git`, and changes nothing.
- An item of a list is known by its name or id. If it has none, it is known by its contents. If these are new too, only its place in
  the list is left, and a note says so.
- `False` and `false` are the same value, and so are `1.0` and `1.00`. `yes` and `true` are not, because some programs read
  `yes` as text.
- Changes of the last seven days have a time of day. It is the time of the commit on your clock, as for `--since`. After a
  rebase that is later than the time in `git log`, and the JSON has both.
- If both sides of a merge have the value, the main line is followed. A merge is listed if it changed a value or brought an
  old one back. What it did not take from a branch is said in a note.
- In a clone with a short history, for example on a build server, it can only see the commits that are there.
- In the [interactive view](view.md), `h` shows the older values of the place where you are.
