# Documentation

ymlio takes big YAML files apart and puts them together again without changing anything you did not touch.

New here? Start with [your first split](first-steps.md), or try it in the [playground](https://ymlio.com/playground/).

## Start

- [Install ymlio](installation.md): on Linux, macOS or Windows
- [Your first split in ten minutes](first-steps.md): a small Compose file, from the first command to a commit hook
- [How ymlio keeps your file as it is](how-it-works.md): how it changes a file, and what it checks before it writes

<!-- the page comparison.md comes here -->

## Guides

- [Split a Compose file and put it back](way-back.md): your `compose.yml` has become too long
- [Split a Kubernetes manifest](documents.md): one file holds many objects with `---` between them
- [Include one YAML file in another](include.md): your program reads only one file, or has its own word for it
- [Change a value and keep the comments](changing-values.md): one line should change and nothing else
- [Keep blank lines with yq](yq-blank-lines.md): yq changes more lines than you want
- [Update an image tag from a script](image-versions.md): your build made a new image and the manifests have to follow
- [Change values in Helm and Jinja templates](templates.md): the file has `{{ }}` in it
- [Find out who changed a value](log.md): `git blame` only shows who formatted the file
- [Compare two files, also in git diff](diff.md): the usual diff is full of lines that only moved
- [Check files in GitHub Actions and before a commit](github-actions.md): mistakes should not reach the server

## When something goes wrong

- [Error messages and what to do](problems.md): a program refuses your file
- [Why no is false and 3.10 is 3.1](surprising-values.md): a value arrives as something else, and when a text needs quotes

## Commands

Every command with its flags, the same text as in `--help`.

- [All commands](commands/ymlio.md)

## Reference

- [How to write a path](path-syntax.md): a key has a dot in it, or you want one item of a list
- [Keys of the interactive view](view.md): you have opened a file with `ymlio FILE`
- [The rules of lint](lint.md): you want to know why something is reported, or allow it
- [Exit codes, JSON and JSON Patch](programs.md): a script works with the answers of ymlio
- [What stays stable](stability.md): what an update can change, and what it cannot
- [Coming from version 0.1](coming-from-0.1.md): your scripts use the old commands
- [Changelog](../CHANGELOG.md): what is new in each version
