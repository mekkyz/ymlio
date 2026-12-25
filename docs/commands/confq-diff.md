# confq diff

Show what is different in meaning between two files.

```text
confq diff OLD NEW [OPTIONS]
```

Comments, quotes, the order of keys and other layout do not count.

```text
~ a changed value    + only in NEW    - only in OLD    > at another place
```

With `--no-values`, only the paths are shown, as for the public log of a build server. The exit code is 1 if there is a difference.

TOML, `.env` and INI work too, and a pipe is read like the other file. For `.env` files, only the names are shown, because the values are often passwords.

`git diff` can use it too. Put a line such as `*.yml diff=confq` or `*.json diff=confq` into the file `.gitattributes` and run this once:

```text
git config diff.confq.command 'confq diff --'
```

It also compares `.tf`, `.tfvars` and `.hcl` files, the language of Terraform.

## Examples

<!-- file: compose.yml -->
```yaml
services:
  web:
    image: nginx:1.27   # the page
    ports: ["80:80"]
    environment: {DEBUG: no}
  db:
    image: postgres:17
```

Here somebody sorted the file, added quotes and changed two things:

<!-- file: compose.new.yml -->
```yaml
services:
  db:
    image: "postgres:17"

  web:
    image: nginx:1.29
    environment: {DEBUG: no}
    ports:
      - "80:80"
      - "443:443"
```

```console
$ confq diff compose.yml compose.new.yml
~ services.web.image: nginx:1.27 -> nginx:1.29
+ services.web.ports[1]: 443:443
```

The old version can also come from git:

<!-- run
git init -q
git add compose.yml
GIT_AUTHOR_NAME=Ada GIT_COMMITTER_NAME=Ada GIT_AUTHOR_EMAIL=ada@example.org GIT_COMMITTER_EMAIL=ada@example.org git commit -q -m "start the shop"
-->
```console
$ confq set compose.yml services.db.image postgres:18
changed compose.yml (1 line changed, 6 stay exactly as they are)
$ git show main:compose.yml | confq diff - compose.yml
~ services.db.image: postgres:17 -> postgres:18
```

Two TOML files are compared in the same way:

<!-- run
mkdir old
printf '[package]\nversion = "1.4.0"\nname = "shop"\n' > old/Cargo.toml
printf '[package]\nname = "shop"\nversion = "1.5.0" # new\n' > Cargo.toml
-->
```console
$ confq diff old/Cargo.toml Cargo.toml
~ package.version: "1.4.0" -> "1.5.0"
```

In bash and zsh, two outputs can be compared without writing them to files first:

<!-- not run: needs helm and two charts -->
```sh
confq diff <(helm template old) <(helm template new)
```

How to use it for every `git diff` is in the guide: [Compare two files by meaning](../diff.md#in-git-diff).

## Flags

### `--no-values`

Show only the paths and no value.

### `--format`

`--format <text|json>`

How to show the differences.

### `--language`

`--language <NAME>`

What standard input is, such as toml or env.
