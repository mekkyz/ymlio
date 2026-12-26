# Changelog

What changed for users of confq, the newest version first.

## 1.7.2, 2026-12-26

### Changed

- If a quote in a `.env` file [is missing](docs/env.md#a-missing-quote), `lint`, `get`, `set`, `delete` and `rename` name both lines: the
  one where the value starts and the one with the quote that closes it.
- If several entries on one line in brackets go in one call of `delete`, the comments above and beside this line stay in TOML and Terraform
  files, because they can be about more than one of them.
- In Terraform files, a comment such as `// one` or `/* one */` goes with its item in a list or a map, as `# one` did before.

### Fixed

- `set` and `rename` do not write a name into a `.env` file a second time if it is there already below a missing quote, and `set` and
  `delete` take no lines with other names away there. They change nothing and name the lines.
- In a `.env` file, an empty name such as `TOKEN=` directly below a private key without quotes is a name of its own, and not a part of the
  key.
- In a TOML table such as `{ a.b = 1, x = 2, a.c = 3 }`, `get` shows `a`, and `delete` takes `a`, `x` or a part of `a` out.
- A comment below a line `...` stays with its document if `combine --into` adds another document. A second run with the same documents
  changes nothing more.
- In a file with several kinds of line breaks, `combine --into` keeps the ones of all lines that did not change.
- `split` takes a document apart that is only a text after `|` or `>` at the start of the line and has a comment below its `...`.

## 1.7.1, 2026-12-26

### Added

- Homebrew and Scoop install confq [from this repository](docs/installation.md#homebrew). If you have 1.7.0 from one of them, remove it
  first, with `brew uninstall confq` and `brew untap mekkyz/tap`, or with `scoop uninstall confq` and `scoop bucket rm mekkyz`.
- `lint` finds Markdown files with a pattern such as `'docs/*.md'` also if the call names other files too.
- With `--format json`, every command prints an error [as JSON](docs/programs.md#json), also `check`, `diff`, `lint`, `log` and `validate`.

### Changed

- In a Markdown file, confq reads only [the YAML at the top](docs/markdown.md), also if the page below could be read as YAML. If you name
  a page without it, or if the second line `---` is missing, this is an error for every command except `lint` and `merge`.
  `log`, `split`, `check`, `combine --into` and the key `h` of the view stop at every Markdown file, because they need a whole YAML file.
- The report for SARIF calls the program `confq`.
- If a command is killed in the middle, the files that it leaves behind are named [`.confq-unfinished`](docs/files.md#if-a-run-is-stopped)
  and `.confq-….old`.

### Fixed

- A note about a warning such as `never less than 3` beside a value also comes if the file starts with a comment directly above this value.

## 1.7.0, 2026-12-25

The first version in this list. Until version 1.3, confq was called ymlio. It changes values in config files without touching anything else
in them: comments, blank lines and the order stay.

- `get`, `set`, `delete`, `rename`, `move` and `sort` read and change values with paths such as `services.web.image`, in one file or
  [in a whole folder](docs/changing-values.md), and `edit` and `patch` change one file. If anything else would change, nothing is written.
- It works in YAML, [JSON with comments](docs/json.md), [TOML](docs/toml.md), [Terraform](docs/terraform.md), [`.env`](docs/env.md) and
  [INI](docs/ini.md) files, and in [the YAML at the top of Markdown files](docs/markdown.md). Not every command
  [works in every format](docs/formats.md).
- `paths` lists every value with its path, `why` explains how programs read a value, [`log`](docs/log.md) shows who changed it, and
  [`diff`](docs/diff.md) compares two files by meaning.
- [`lint`](docs/lint.md) finds mistakes and values that programs read differently, such as `no` and `3.10`, and shows a possible repair for a
  broken file. [`validate`](docs/commands/confq-validate.md) finds keys that Kubernetes, Kustomize, Compose, GitHub, GitLab or Helm do not
  know. For other files, `--schema` takes a JSON Schema.
- [`split` and `combine`](docs/way-back.md) take a big YAML or JSON file apart into small files and put it back, and `check` tells if they
  still match.
- [`merge`](docs/merge.md) joins two changed versions of a YAML or JSON file entry by entry, also for git.
- `confq FILE` opens [an interactive view](docs/view.md), [`confq lsp`](docs/editors.md) shows mistakes in an editor, and
  [`confq mcp`](docs/mcp.md) lets an agent in an app without a terminal change files.
- There are modules for [Python](docs/python.md) and [JavaScript](docs/javascript.md), an action
  [for GitHub](docs/github-actions.md), hooks for pre-commit, and [instructions for AI agents](docs/scripts-and-agents.md).
- [The programs](docs/installation.md) run on Linux, macOS and Windows, with x86_64 and ARM processors.
