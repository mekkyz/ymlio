# confq log

Show the history of one value through git.

```text
confq log FILE [PATH] [OPTIONS]
confq log FILE:LINE[:COLUMN] [OPTIONS]
```

Lists the commits that changed the value at `PATH`, or the values below it, the newest one first. Commits that only sorted or formatted the file are left out. It goes on if a key or the file had another name before, and if the value came from another YAML file. These steps are guesses, and each one says so.

Without `PATH`, each value of the file is listed with its last change. A value that was removed is not in this list. With `''` as `PATH`, every change of the whole file is listed.

A `.toml` file is read as TOML. If it was a YAML file before, its older versions are read as YAML. For a `.env` file, no value is shown, only its name. INI and HCL work too.

The history is read with the program git. Nothing is changed.

## Examples

<!-- run
commit() { GIT_AUTHOR_NAME=$1 GIT_COMMITTER_NAME=$1 GIT_AUTHOR_EMAIL=$1@example.org GIT_COMMITTER_EMAIL=$1@example.org GIT_AUTHOR_DATE="$2 10:00:00 +0000" GIT_COMMITTER_DATE="$2 10:00:00 +0000" git commit -q -m "$3"; }
git init -q
printf 'services:\n  web:\n    image: nginx:1.25\n    ports: [80:80]\n  db:\n    image: postgres:17\n' > compose.yml
git add -A && commit Ada 2026-01-12 "the shop"
printf 'services:\n  web:\n    image: nginx:1.27\n    ports: [80:80]\n  db:\n    image: postgres:17\n' > compose.yml
git add -A && commit Sam 2026-02-03 "new nginx"
printf 'services:\n  web:\n    image: nginx:1.27   # the page\n    ports: ["80:80"]\n    environment: {DEBUG: no}\n  db:\n    image: postgres:17\n' > compose.yml
git add -A && commit Sam 2026-03-20 "add DEBUG"
-->
```console
$ git log --oneline -- compose.yml
a5f1cf9 add DEBUG
a13eab0 new nginx
9b9feb0 the shop
$ confq log compose.yml services.web.image
2026-02-03  a13eab04  Sam  changed  nginx:1.25 -> nginx:1.27  new nginx
2026-01-12  9b9feb00  Ada  added    nginx:1.25                the shop
$ confq log compose.yml:3 --patch
compose.yml services.web.image
2026-02-03  a13eab04  Sam  changed  nginx:1.25 -> nginx:1.27  new nginx
    compose.yml:3
    -    image: nginx:1.25
    +    image: nginx:1.27
2026-01-12  9b9feb00  Ada  added    nginx:1.25                the shop
    compose.yml:3
    +    image: nginx:1.25
$ confq log compose.yml
2026-03-20  a5f1cf99  Sam  services.web.environment.DEBUG  no  add DEBUG
2026-02-03  a13eab04  Sam  services.web.image              nginx:1.27  new nginx
2026-01-12  9b9feb00  Ada  services.web.ports[0]           "80:80"  the shop
2026-01-12  9b9feb00  Ada  services.db.image               postgres:17  the shop
```

For a TOML file, this shows which versions were changed:

<!-- run
commit() { GIT_AUTHOR_NAME=$1 GIT_COMMITTER_NAME=$1 GIT_AUTHOR_EMAIL=$1@example.org GIT_COMMITTER_EMAIL=$1@example.org GIT_AUTHOR_DATE="$2 10:00:00 +0000" GIT_COMMITTER_DATE="$2 10:00:00 +0000" git commit -q -m "$3"; }
printf '[package]\nname = "shop"\n\n[dependencies]\nrand = "0.8"\nserde = "1.0"\n' > Cargo.toml
git add -A && commit Ada 2026-04-01 "use Rust"
printf '[package]\nname = "shop"\n\n[dependencies]\nrand = "0.9"\nserde = "1.0"\n' > Cargo.toml
git add -A && commit Sam 2026-04-20 "new random numbers"
-->
```console
$ confq log Cargo.toml dependencies
2026-04-20  d5b24e6e  Sam  new random numbers
  changed  dependencies.rand  "0.8" -> "0.9"
2026-04-01  2f299987  Ada  use Rust
  added    dependencies  a map with 2 values
```

`--since` takes a date or a text such as `yesterday`. With `''` you also see values that were removed:

<!-- not run: the answer depends on the day -->
```sh
confq log compose.yml services --since '2 weeks ago'
confq log compose.yml '' --since yesterday   # every change of the file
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

### `--no-values`

Show only the paths and no value.

### `--format`

`--format <text|json>`

How to show the history.

### `--document`

`--document <NUMBER|NAME>`

One of several documents: a number, or a name such as `Deployment/web`.
