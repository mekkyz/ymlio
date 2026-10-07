# confq lint

Find mistakes, and values that programs read differently than people.

```text
confq lint FILE... [OPTIONS]
```

If a file cannot be read, the line and the reason are shown, and for YAML and JSON a possible repair. It is a guess, so only `--repair` writes it, for one file and before it is checked. `confq FILE` opens the file at the mistake, and the key r repairs it.

It also finds values that programs read differently than people: words such as no and on without quotes, versions such as `1.10` that become `1.1`, numbers with a zero at the start, times that become numbers, keys that appear twice, aliases without an anchor and invisible characters. Each finding says how to fix it.

If you name a folder, all `.yml` and `.yaml` files in it and below it are checked. A pattern such as `**/*.json` or `**/*.toml` finds JSON or TOML files. The exit code is 1 if something is found, so a build server can stop there. In a Markdown file, the YAML at the top is checked. In a `.env` or `.ini` file, a name that is there twice is found, and a line without a name.

A comment allows a value that is right as it is:

```text
# confq: ignore boolean-word        beside a line or above it: allowed there
# confq: ignore file boolean-word   anywhere: allowed in the whole file
// confq: ignore duplicate-key     the same in a JSON file
```

Templates (Helm, Jinja) only become YAML when they run, so not everything in them is checked. Notes name the first line that is probably a mistake, values such as no without quotes, and keys that appear twice. They do not change the exit code. What is wrong without the template too, such as a merge conflict, is a finding.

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

```console
$ confq lint compose.yml
compose.yml:5:26: Programs with YAML 1.1 read no as false, others read it as text. Write "no" in quotes if it is a text, or false if it is a switch. (boolean-word)
1 finding in 1 file
$ confq lint --ignore boolean-word,lost-zero compose.yml
no findings in 1 file
```

With a folder, all files in it are checked. `--exclude` leaves some of them out:

<!-- run
mkdir vendor && printf 'version: 1.10\n' > vendor/chart.yml
-->
```console
$ confq lint .
compose.yml:5:26: Programs with YAML 1.1 read no as false, others read it as text. Write "no" in quotes if it is a text, or false if it is a switch. (boolean-word)
vendor/chart.yml:1:10: This is read as a number, so 1.10 becomes 1.1. Write "1.10" in quotes if it is a version or a name. (lost-zero)
2 findings in 2 files
$ confq lint --exclude vendor,node_modules .
compose.yml:5:26: Programs with YAML 1.1 read no as false, others read it as text. Write "no" in quotes if it is a text, or false if it is a switch. (boolean-word)
1 finding in 1 file
```

A pattern in quotes finds Markdown files too, if it ends with `.md`. Only the YAML at the top of them is checked:

<!-- file: content/post.md -->
```markdown
---
title: Our first post
draft: no
---

# Hello

**Welcome!** You can read our news here: twice a week.
```

```console
$ confq lint 'content/**/*.md'
content/post.md:3:8: Programs with YAML 1.1 read no as false, others read it as text. Write "no" in quotes if it is a text, or false if it is a switch. (boolean-word)
1 finding in 1 file
```

If a file cannot be read, you see what is wrong and a possible repair:

<!-- file: broken.yml -->
```yaml
title: Note: read this
```

```console
$ confq lint broken.yml
broken.yml:1:12: This is not valid YAML: this value has a colon with a space, so it looks like a second key. Put the whole value in double quotes. (syntax)
broken.yml:1: possible repair: put quotes around the whole value
  - 1 | title: ...: ...
  + 1 | title: "...: ..."

  With this change the file can be read. Nothing was written, confq lint broken.yml --repair writes it.
  Another possible repair, line 1, two keys cannot be on the same line: start the second key on the next line, confq lint broken.yml --repair=2 writes it

1 finding in 1 file
```

`--repair` writes the first one. Read it then, because it can be another one than the person meant who wrote the file:

```console
$ confq lint broken.yml --repair
broken.yml:1: this value has a colon and a space in it, so it needs quotes
  repair: put quotes around the whole value
  - 1 | title: ...: ...
  + 1 | title: "...: ..."

  With this change the file can be read. A repair is a guess, so look at it.
  Another possible repair, line 1, two keys cannot be on the same line: start the second key on the next line

changed broken.yml (1 line changed)
no findings in 1 file
```

It writes nothing in a file with a merge conflict, or if a `//` in JSON could be a comment or a part of a text. A note says so then.

For a build server there are other forms, and `-` checks what another program prints:

<!-- not run: made for GitHub, and the last one needs helm -->
```sh
confq lint --format github .   # notes at the lines of a pull request
confq lint --format gitlab . > gl-code-quality-report.json
confq lint --format sarif . > lint.sarif || true
helm template . | confq lint -
```

[The rules of confq lint](../lint.md) has an example for each rule. If the message comes from another program, look into
[YAML error messages and what to do](../problems.md).

## Flags

### `--format`

`--format <FORMAT>`

How to show it: text, json, github, gitlab or sarif.

### `--language`

`--language <NAME>`

What standard input is, such as toml or env.

### `--ignore`

`--ignore <RULE,...>`

Leave out the findings of these rules.

### `--exclude`

`--exclude <NAME,...>`

Leave out files and folders with these names, also patterns and paths such as `charts/*/templates`.

### `--repair`

`--repair <NUMBER>`

Write the possible repair, `=2` for the second one.

### `--dry-run`

`-n`, `--dry-run`

With `--repair`: only show it, write nothing.
