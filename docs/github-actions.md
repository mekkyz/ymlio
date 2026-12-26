# Check YAML files in GitHub Actions and pre-commit

A workflow with confq finds broken files and values that programs read differently, and shows them next to the lines of a pull request.

Save this as `.github/workflows/yaml.yml`:

<!-- file: .github/workflows/yaml.yml -->
```yaml
name: yaml
on: [push, pull_request]
permissions: { contents: read }
jobs:
  lint:
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@v7
      - uses: mekkyz/confq@v1.7.2
        with:
          files: .
          exclude: vendor,node_modules
```

- `files: .` checks all `.yml` and `.yaml` files. You can also name several files and folders with spaces between them. Patterns such as
  `**/*.yml` leave out hidden folders like `.github`, and `.` does not.
- JSON and TOML files need a pattern, as in `files: . **/*.json **/*.toml`. If a pattern finds no file, the run stops.
- `ignore: boolean-word` turns a [rule](lint.md) off, and `version` chooses another version of confq.
- In a template of Helm or Jinja, most things are only [notes](lint.md#templates). They are shown at the lines too, but do not stop the run.
- Without `files`, the action only installs confq for the next steps, for example to [update an image version](image-versions.md).

For GitLab, there is [a page of its own](gitlab.md). On another build server, install confq and run the same check. It ends with exit code 1
if it finds something:

<!-- file: compose.yml -->
```yaml
services:
  web:
    image: nginx:1.27
    environment: {DEBUG: no}
  db:
    image: postgres:17
```

```console
$ confq lint --exclude vendor,node_modules . || echo "exit code $?"
compose.yml:4:26: Programs with YAML 1.1 read no as false, others read it as text. Write "no" in quotes if it is a text, or false if it is a switch. (boolean-word)
1 finding in 1 of 2 files
exit code 1
```

`confq validate .` also finds keys and values that Kubernetes, Compose or GitHub do not know
([more](commands/confq-validate.md)). For what it does not check, there are [other tools](problems.md#what-confq-does-not-check). If every
service needs a key such as `restart`, [a script of three lines](programs.md#stop-if-something-is-missing) finds the ones without it.

## Do a file and its parts still match?

If `compose.yml` and its [parts](way-back.md) are both in git, somebody will change only one of them. This step finds it:

```yaml
      - uses: mekkyz/confq@v1.7.2
      - run: confq check compose.yml services --at services --no-values
```

Everybody who can read your repository can read its log. With `--no-values`, it has only the paths, because a value could be a password.
`confq diff` and `confq log` have this flag too.

It stops with a message like this one:

```console
$ confq split compose.yml --at services -o services 2> /dev/null
$ confq set services/db.yml image postgres:18
changed services/db.yml (1 line changed)
$ confq check compose.yml services --at services --no-values || echo "exit code $?"
services/db.yml: ~ image
compose.yml: 1 of 2 parts is missing or different
  tip: confq combine services --into compose.yml --at services puts the parts into compose.yml
  tip: confq split compose.yml -o services --force --at services writes the parts again
exit code 1
```

## Before a commit

The shortest way is a small hook of git, as [at the end of the first steps](first-steps.md#let-git-watch-over-it). Everybody has to make it
on their own computer.

If your repository uses [pre-commit](https://pre-commit.com), add this to `.pre-commit-config.yaml`. pre-commit gets confq from
[PyPI](https://pypi.org/project/confq-cli/) then, so nobody has to install it first, and `pre-commit autoupdate` finds a new version:

<!-- file: .pre-commit-config.yaml -->
```yaml
repos:
  - repo: https://github.com/mekkyz/confq
    rev: v1.7.2
    hooks:
      - id: confq-lint
      - id: confq-check
        args: [compose.yml, services, --at, services]
```

- `args: [--ignore, boolean-word, --]` below `confq-lint` turns a rule off. The `--` at the end is for files whose names start with a dash.
- pre-commit only looks at what you added, so `confq-check` also stops a commit in which you forgot `compose.yml`. Leave it out if you have
  no parts.
- With `language: unsupported` below a hook, pre-commit takes the confq that is installed on the computer. Before pre-commit 4.4, this was
  called `system`.

---

Next: [what each finding means, and how to allow a value](lint.md)
