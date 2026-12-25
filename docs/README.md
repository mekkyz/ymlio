# Documentation

confq changes YAML, JSON and TOML files without touching anything else in them. It also finds mistakes,
takes big YAML and JSON files apart and merges in git. In TOML files, [some commands do not work yet](toml.md#what-does-not-work-yet).

New here? Start with the [first steps](first-steps.md), or try it in the [playground](https://confq.dev/playground/).

## Start

- [Install confq](installation.md): on Linux, macOS or Windows
- [First steps in ten minutes](first-steps.md): a small Compose file, from the first command to a commit hook
- [How confq keeps your file as it is](how-it-works.md): how it changes a file, and what it checks before it writes
- [Why not yq? A comparison with numbers](comparison.md): what confq and other tools do with the same real files

## Guides

- [Split a Compose file and put it back](way-back.md): your `compose.yml` has become too long
- [Split a Kubernetes manifest](documents.md): one file holds many objects with `---` between them
- [Include one YAML file in another](include.md): your program reads only one file, or has its own word for it
- [Change a value and keep the comments](changing-values.md): one line should change, one key at every service, a name or the order
- [Change values in TOML](toml.md): the same for `Cargo.toml` or `pyproject.toml`
- [Change a value in .env and show no password](env.md): `sed` breaks on a `/`, and the output of a command ends in a log
- [Change a value in an INI file](ini.md): the same for `app.ini`, `setup.cfg`, `.npmrc` and `.gitmodules`
- [Change Terraform files](terraform.md): raise a version, or change one block among several equal ones
- [Keep blank lines with yq](yq-blank-lines.md): yq changes more lines than you want
- [Update an image tag from a script](image-versions.md): your build made a new image, and the manifests need its tag
- [kustomize edit set image in another folder](kustomize-edit.md): you do not want to change the folder for each overlay
- [Change a YAML, JSON or TOML file from Python](python.md): your script should change a value and keep the comments
- [Change a YAML, JSON or TOML file from JavaScript](javascript.md): the same for a script that runs with Node
- [Change values in Helm and Jinja templates](templates.md): the file has `{{ }}` in it
- [Change JSON files and keep their comments](json.md): `tsconfig.json` has comments, and many tools refuse them or throw them away
- [Change the YAML at the top of Markdown files](markdown.md): the pages of your site have a title and a date there
- [Find out who changed a value](log.md): `git blame` only shows who formatted the file
- [Compare two files, also in git diff](diff.md): the usual diff is full of lines that only moved
- [confq for scripts and AI agents](scripts-and-agents.md): a program changes your files, and you want small changes that it can check
- [Use confq in an app without a terminal](mcp.md): an agent in a chat app should change your files
- [Check files in GitHub Actions and before a commit](github-actions.md): mistakes should not reach the server
- [See mistakes in your editor while you type](editors.md): in Neovim, Helix and others that start a program for it
- [Check and change files in GitLab](gitlab.md): the same in a merge request

## When something goes wrong

- [Error messages and what to do](problems.md): a program refuses your file
- [Solve a git conflict in a YAML or JSON file](merge.md): the file has lines with `<<<<<<<` in it
- [Why no is false and 3.10 is 3.1](surprising-values.md): a value arrives as something else, and when a text needs quotes
- [Compare files with a schema](commands/confq-validate.md): Kubernetes, Compose, GitHub or GitLab refuses a key, or ignores it without a word
- [confq, yamllint and ryl](yamllint-and-ryl.md): you want to know which program finds what
- [Get lost comments back](lost-comments.md): a script or an editor wrote the file again

## Commands

Every command with its flags, the same text as in `--help`.

- [All commands](commands/confq.md)

## Reference

- [How to write a path](path-syntax.md): a key has a dot in it, or you want one item of a list or all of them
- [Keys of the interactive view](view.md): you have opened a file with `confq FILE`
- [The rules of lint](lint.md): you want to know why something is reported, or allow it
- [What works in which format](formats.md): a table of all commands, and how to read TOML or `.env` from a pipe
- [Exit codes, JSON and JSON Patch](programs.md): a script or an AI agent works with the answers of confq
- [Links, permissions and stopped runs](files.md): a file is a link or read-only, or confq was killed
- [What stays stable](stability.md): what an update can change, and what it cannot
- [Coming from ymlio](coming-from-ymlio.md): your scripts use the name from before version 1.4
- [Coming from version 0.1](coming-from-0.1.md): your scripts use the old commands
- [Changelog](../CHANGELOG.md): what is new in each version

## Take part

- [How confq works inside](inside.md): you want to repair something or add a feature
