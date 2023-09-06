# Scripts, git, pre-commit and GitHub Actions

## Exit codes and output

| Code | Meaning |
|---|---|
| 0 | fine |
| 1 | a difference, a finding or a failed test of a patch |
| 2 | wrong use or an error, nothing was written |

Data goes to standard output and messages to standard error. There are no colours and no questions in a pipe, on a build server (`CI`)
or with `NO_COLOR`.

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
$ ymlio get compose.yml services.db.image 2> /dev/null
postgres:17
$ ymlio compose.yml | cut -f 1
services.web.image
services.web.environment.DEBUG
services.db.image
$ ymlio lint compose.yml > /dev/null 2>&1 || echo "exit code $?"
exit code 1
```

## JSON

`--format json` works for `split --dry-run`, `check`, `diff`, `lint` and `log`:

<!-- run
printf 'services:\n  web:\n    image: nginx:1.29\n    environment: {DEBUG: no}\n  db:\n    image: postgres:17\n' > new.yml
-->
```console
$ ymlio diff compose.yml new.yml --format json
{
  "complete": true,
  "differences": [
    {"change": "changed", "path": "services.web.image", "old": "nginx:1.27", "old_line": 3, "new": "nginx:1.29", "new_line": 3}
  ]
}
$ ymlio split compose.yml --at services -o services
created services/web.yml
created services/db.yml
the way back: ymlio combine services --into compose.yml --at services
$ ymlio set services/web.yml image nginx:1.29
changed services/web.yml (1 line changed, 1 stays exactly as it is)
$ ymlio check compose.yml services --at services --format json 2> /dev/null
{
  "fits": false,
  "parts": 2,
  "problems": [
    {
      "file": "services/web.yml",
      "problem": "different",
      "differences": [
        {"change": "changed", "path": "image", "old": "nginx:1.27", "old_line": 1, "new": "nginx:1.29", "new_line": 1}
      ]
    }
  ]
}
$ ymlio split compose.yml --dry-run --format json
{
  "files": [
    {
      "file": "services.yml",
      "action": "create",
      "document": 1,
      "path": "services",
      "line": 2
    }
  ]
}
$ ymlio lint compose.yml --format json 2> /dev/null
[
  {
    "file": "compose.yml",
    "line": 4,
    "column": 26,
    "rule": "boolean-word",
    "message": "Programs with YAML 1.1 read no as false, others read it as text.",
    "fix": "Write \"no\" in quotes if it is a text, or false if it is a switch."
  }
]
```

Lines and columns start at 1. A minor version can add fields, so ignore the ones you do not know.

Look at the exit code too: with 2, something could not be read. `check` then names such a part with the problem `unreadable`, and
`lint` lists only the findings in the other files.

`ymlio lint --format sarif` writes SARIF 2.1.0 for GitHub code scanning.

## git diff by meaning

<!-- run
git init -q
-->
```console
$ echo '*.yml diff=ymlio' >> .gitattributes
$ git config diff.ymlio.command 'ymlio diff --'
$ git add compose.yml
$ ymlio set compose.yml services.db.image postgres:18
changed compose.yml (1 line changed, 5 stay exactly as they are)
$ git diff
ymlio diff compose.yml
~ services.db.image: postgres:17 -> postgres:18
```

Templates and broken files have no meaning to compare, so their changed lines are shown. `git diff --no-ext-diff` shows the lines of
all files.

## JSON Patch

`ymlio patch` applies all operations of a [JSON Patch](https://www.rfc-editor.org/rfc/rfc6902) or none. The patch can be JSON or YAML.
Its paths, such as `/services/web`, work in all other commands too:

<!-- file: patch.yml -->
```yaml
- {op: test, path: /services/db/image, value: postgres:18}
- {op: remove, path: /services/web/environment}
```

```console
$ ymlio patch compose.yml patch.yml
changed compose.yml (1 line removed, 5 stay exactly as they are)
$ ymlio get compose.yml /services/web
image: nginx:1.27
```

Each operation is checked on its own, so a patch with 1000 operations for a file of 100 KB takes several seconds.

## pre-commit and GitHub Actions

With [pre-commit](https://pre-commit.com), your installed ymlio checks the files before each commit:

```yaml
repos:
  - repo: local
    hooks:
      - id: ymlio-lint
        name: ymlio lint
        entry: ymlio lint --
        language: system
        types: [yaml]
```

Flags such as `--ignore boolean-word` go before the `--`. Keep it, or a file named `-h.yml` is read as a flag.

The hook `ymlio-lint` of this repository does the same. It installs nothing, so its `rev` does not choose the version of ymlio.

In GitHub Actions, the findings appear next to the lines of the pull request:

```yaml
- uses: actions/checkout@v7
- uses: mekkyz/ymlio@v1.0.0
  with:
    files: .
    exclude: vendor,node_modules
```

`files: .` checks all `.yml` and `.yaml` files, also in hidden folders such as `.github`. `ignore: boolean-word` turns a rule off.
Without `files`, the action only installs ymlio for the next steps.

To check only the files that git tracks:

<!-- not run: needs a repository with such files -->
```sh
git ls-files -z '*.yml' '*.yaml' | xargs -0 ymlio lint --
```
