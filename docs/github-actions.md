# Check YAML files in GitHub Actions and pre-commit

`ymlio lint` finds values that programs read differently than people, and `ymlio check` tells whether a file and its parts still match.
Both end with exit code 1 if something is wrong, so a workflow or a commit stops there.

## GitHub Actions

This is a whole workflow, for example `.github/workflows/yaml.yml`:

```yaml
name: yaml
on: [push, pull_request]
permissions: { contents: read }
jobs:
  lint:
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@v7
      - uses: mekkyz/ymlio@v1.0.0
        with:
          files: .
          exclude: vendor,node_modules
```

The findings appear next to the lines of the pull request.

- `files: .` checks all `.yml` and `.yaml` files, also in hidden folders such as `.github`.
- `ignore: boolean-word` turns a [rule](lint.md) off, and `version` chooses another version of ymlio.
- Without `files`, the action only installs ymlio for the next steps.

On another build server, install ymlio and run the same check there:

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
1 finding in 1 file
exit code 1
```

## Do a file and its parts still match?

If `compose.yml` and its [parts](way-back.md) are both in git, somebody will change only one of them. This step finds it:

```yaml
      - uses: mekkyz/ymlio@v1.0.0
      - run: ymlio check compose.yml services --at services
```

```console
$ ymlio split compose.yml --at services -o services
created services/web.yml
created services/db.yml
the way back: ymlio combine services --into compose.yml --at services
$ ymlio set services/db.yml image postgres:18
changed services/db.yml (1 line changed)
$ ymlio check compose.yml services --at services || echo "exit code $?"
services/db.yml: ~ image: postgres:17 -> postgres:18
compose.yml: 1 of 2 parts is missing or different
  tip: ymlio combine services --into compose.yml --at services puts the parts into compose.yml
  tip: ymlio split compose.yml -o services --force --at services writes the parts again
exit code 1
```

## Before a commit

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

To check only the files that git tracks, without pre-commit:

<!-- not run: needs a repository with such files -->
```sh
git ls-files -z '*.yml' '*.yaml' | xargs -0 ymlio lint --
```

## What ymlio does not check

ymlio does not know what a program expects in its file. Use `docker compose config --quiet` for Compose,
[actionlint](https://github.com/rhysd/actionlint) for GitHub workflows, [kubeconform](https://github.com/yannh/kubeconform) for Kubernetes
and [yamllint](https://yamllint.readthedocs.io) for the style.
