# Documentation

ymlio is a command line tool that takes big YAML files apart and puts them together again. It also changes single values, finds out who
changed them and finds values that programs read differently than people.

New here? [Install ymlio](installation.md) and type `ymlio FILE` to [look around in a file](view.md), or
[try it in your browser](https://mekkyz.github.io/ymlio/playground/).

## Guides

- [Split a Compose file and put it back](way-back.md)
- [Split a Kubernetes manifest](documents.md)
- [Change a value and keep the comments](changing-values.md)
- [Who changed a value in git](log.md)
- [Why `no` is false and 3.10 is 3.1](surprising-values.md)
- [GitHub Actions and pre-commit](github-actions.md)
- [Look around in the interactive view](view.md)
- [Helm and Jinja templates](templates.md)

## Commands

The same text as in `--help`.

- [All commands](commands/ymlio.md)

## Reference

- [The rules of lint](lint.md)
- [Exit codes, JSON, git diff, JSON Patch](programs.md)
- [What stays stable](stability.md)
- [Coming from version 0.1](coming-from-0.1.md)
- [Changelog](../CHANGELOG.md)
