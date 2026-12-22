# ymlio log

Show the history of one value through git.

```text
ymlio log FILE [PATH] [OPTIONS]
ymlio log FILE:LINE[:COLUMN] [OPTIONS]
```

Lists the commits that changed the value at `PATH`, or the values below it, the newest one first. Commits that only sorted or formatted the file are left out. It goes on if a key or the file had another name before, and if the value came from another YAML file. These steps are guesses, and each one says so.

Without `PATH`, each value of the file is listed with its last change. A value that was removed is not in this list. With `''` as `PATH`, every change of the whole file is listed.

The history is read with the program git. Nothing is changed.

## Examples

<!-- run
commit() { GIT_AUTHOR_NAME=$1 GIT_COMMITTER_NAME=$1 GIT_AUTHOR_EMAIL=$1@example.org GIT_COMMITTER_EMAIL=$1@example.org GIT_AUTHOR_DATE="$2 10:00:00 +0000" GIT_COMMITTER_DATE="$2 10:00:00 +0000" git commit -q -m "$3"; }
git init -q
printf 'services:\n  web:\n    image: nginx:1.25\n    ports: [80:80]\n  db:\n    image: postgres:17\n' > compose.yml
git add -A && commit Ada 2026-01-12 "start the shop"
printf 'services:\n  web:\n    image: nginx:1.27\n    ports: [80:80]\n  db:\n    image: postgres:17\n' > compose.yml
git add -A && commit Sam 2026-02-03 "fix the security hole in nginx"
printf 'services:\n  web:\n    image: nginx:1.27   # the page\n    ports: ["80:80"]\n    environment: {DEBUG: no}\n  db:\n    image: postgres:17\n' > compose.yml
git add -A && commit Sam 2026-03-20 "format, and no debug output"
-->
```console
$ git log --oneline -- compose.yml
01777b2 format, and no debug output
289ce42 fix the security hole in nginx
7fe9e42 start the shop
$ ymlio log compose.yml services.web.image
2026-02-03  289ce429  Sam  changed  nginx:1.25 -> nginx:1.27  fix the security hole in nginx
2026-01-12  7fe9e42e  Ada  added    nginx:1.25                start the shop
$ ymlio log compose.yml:3 --patch
compose.yml services.web.image
2026-02-03  289ce429  Sam  changed  nginx:1.25 -> nginx:1.27  fix the security hole in nginx
    compose.yml:3
    -    image: nginx:1.25
    +    image: nginx:1.27
2026-01-12  7fe9e42e  Ada  added    nginx:1.25                start the shop
    compose.yml:3
    +    image: nginx:1.25
$ ymlio log compose.yml
2026-03-20  01777b2e  Sam  services.web.environment.DEBUG  no  format, and no debug output
2026-02-03  289ce429  Sam  services.web.image              nginx:1.27  fix the security hole in nginx
2026-01-12  7fe9e42e  Ada  services.web.ports[0]           "80:80"  start the shop
2026-01-12  7fe9e42e  Ada  services.db.image               postgres:17  start the shop
```

`--since` takes a date or a text such as `yesterday`. With `''` you also see values that were removed:

<!-- not run: the answer depends on the day -->
```sh
ymlio log compose.yml services --since '2 weeks ago'
ymlio log compose.yml '' --since yesterday   # every change of the file
```

The guide shows how it follows a value when the file was sorted, renamed or split:
[Find out who changed a YAML value in git](../log.md).

## Flags

### `--number`

`-n`, `--number <N>`

The newest `N` commits, or `N` values without `PATH`.

### `--since`

`--since <TIME>`

Only changes since then, such as 2026-08-01 or "2 weeks ago".

### `--patch`

`-p`, `--patch`

Show the lines of each change.

### `--comments`

List commits that only changed a comment too.

### `--format`

`--format <text|json>`

How to show the history.

### `--document`

`--document <NUMBER|NAME>`

One of several documents: a number, or a name such as `Deployment/web`.
