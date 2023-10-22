# Documentation

ymlio takes big YAML files apart and puts them together again without changing anything you did not touch.

If you are new here, do [your first split](first-steps.md), it takes ten minutes. If a file does not load and you are looking for the
reason, go to the [error messages](problems.md). If you want to know first whether it is safe, read [how it works](how-it-works.md). And
if you only want to try it, there is a [playground](https://ymlio.com/playground/) that runs in your browser.

## Start

- [Install ymlio](installation.md): you need the program, on Linux, macOS or Windows
- [Your first split in ten minutes](first-steps.md): you have never used it and want to see the whole round once
- [How ymlio keeps your file as it is](how-it-works.md): you want to trust it before it writes into a file that matters

## Guides

- [Split a Compose file and put it back](way-back.md): your `compose.yml` has become too long to work in
- [Split a Kubernetes manifest](documents.md): one file holds many objects with `---` between them
- [Change a value and keep the comments](changing-values.md): a script or you should change one line and nothing else
- [Update an image version from a script](image-versions.md): your build made a new image and the manifests have to follow
- [Change values in Helm and Jinja templates](templates.md): the file has `{{ }}` in it and other tools refuse to read it
- [Find out who changed a value](log.md): `git blame` only shows the commit that formatted the file
- [Compare two files, also in git diff](diff.md): a plain diff is full of lines that only moved
- [Check files in GitHub Actions and before a commit](github-actions.md): mistakes should stop before they reach the server

## When something goes wrong

- [Error messages and what to do](problems.md): a program refuses your file and you do not understand its message
- [Why no is false and 3.10 is 3.1](surprising-values.md): the file loads, but a value arrives as something else

## Commands

Every command with its flags, the same text as in `--help`.

- [All commands](commands/ymlio.md)

## Reference

- [How to write a path](path-syntax.md): a key has a dot in it, or you want the list item with a certain name
- [Keys of the interactive view](view.md): you have opened a file with `ymlio FILE` and look for a key
- [The rules of lint](lint.md): `ymlio lint` reports something and you want to know why, or allow it
- [Exit codes, JSON and JSON Patch](programs.md): a script has to work with the answers of ymlio
- [What stays stable](stability.md): you build on ymlio and ask what an update can break
- [Coming from version 0.1](coming-from-0.1.md): your scripts still use the old commands
- [Changelog](../CHANGELOG.md): you want to know what is new
