# Check YAML files in GitHub Actions and pre-commit

A workflow with ymlio finds broken files and values that programs read differently, and shows them next to the lines of a pull request.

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
      - uses: mekkyz/ymlio@v1.3.0
        with:
          files: .
          exclude: vendor,node_modules
```

- `files: .` checks all `.yml` and `.yaml` files. You can also name several files and folders with spaces between them. Patterns such as
  `**/*.yml` leave out hidden folders like `.github`, and `.` does not.
- `ignore: boolean-word` turns a [rule](lint.md) off, and `version` chooses another version of ymlio.
- In a template of Helm or Jinja, most things are only [notes](lint.md#templates). They are shown at the lines too, but do not stop the run.
- Without `files`, the action only installs ymlio for the next steps, for example to [update an image version](image-versions.md).

For GitLab, there is [a page of its own](gitlab.md). On another build server, install ymlio and run the same check. It ends with exit code 1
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
$ ymlio lint --exclude vendor,node_modules . || echo "exit code $?"
compose.yml:4:26: Programs with YAML 1.1 read no as false, others read it as text. Write "no" in quotes if it is a text, or false if it is a switch. (boolean-word)
1 finding in 1 of 2 files
exit code 1
```

ymlio does not know which keys a program allows in its file. [Other tools check that](problems.md#what-ymlio-does-not-check). If every
service needs a key such as `restart`, [a script of three lines](programs.md#stop-if-something-is-missing) finds the ones without it.

## Do a file and its parts still match?

If `compose.yml` and its [parts](way-back.md) are both in git, somebody will change only one of them. This step finds it:

```yaml
      - uses: mekkyz/ymlio@v1.3.0
      - run: ymlio check compose.yml services --at services --no-values
```

Everybody who can read your repository can read its log. With `--no-values`, it has only the paths, because a value could be a password.
`ymlio diff` and `ymlio log` have this flag too.

It stops with a message like this one:

```console
$ ymlio split compose.yml --at services -o services 2> /dev/null
$ ymlio set services/db.yml image postgres:18
changed services/db.yml (1 line changed)
$ ymlio check compose.yml services --at services --no-values || echo "exit code $?"
services/db.yml: ~ image
compose.yml: 1 of 2 parts is missing or different
  tip: ymlio combine services --into compose.yml --at services puts the parts into compose.yml
  tip: ymlio split compose.yml -o services --force --at services writes the parts again
exit code 1
```

## Before a commit

The shortest way is a small hook of git, as [at the end of the first split](first-steps.md#let-git-watch-over-it). Everybody has to make it
on their own computer.

If your repository uses [pre-commit](https://pre-commit.com), add this to `.pre-commit-config.yaml`. pre-commit gets ymlio from
[PyPI](https://pypi.org/project/ymlio/) then, so nobody has to install it first, and `pre-commit autoupdate` finds a new version:

<!-- file: .pre-commit-config.yaml -->
```yaml
repos:
  - repo: https://github.com/mekkyz/ymlio
    rev: v1.3.0
    hooks:
      - id: ymlio-lint
      - id: ymlio-check
        args: [compose.yml, services, --at, services]
```

- `args: [--ignore, boolean-word, --]` below `ymlio-lint` turns a rule off. The `--` at the end is for files whose names start with a dash.
- pre-commit only looks at what you added, so `ymlio-check` also stops a commit in which you forgot `compose.yml`. Leave it out if you have
  no parts.
- With `language: system` below a hook, pre-commit takes the ymlio that is installed on the computer.

---

Next: [what each finding means, and how to allow a value](lint.md)
