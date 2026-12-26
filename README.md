<h1 align="center"><picture><source media="(prefers-color-scheme: dark)" srcset="https://raw.githubusercontent.com/mekkyz/confq/main/docs/pictures/logo-dark.svg"><img alt="confq" src="https://raw.githubusercontent.com/mekkyz/confq/main/docs/pictures/logo.svg" width="231" height="90"></picture></h1>

<p align="center"><b>Change YAML, JSON and TOML files without touching anything else in them.</b></p>

<p align="center">
  <a href="https://github.com/mekkyz/confq/releases/latest"><img alt="newest version" src="https://img.shields.io/github/v/release/mekkyz/confq?label=version&style=flat-square&labelColor=24292e&color=0f4c6e"></a>
  <a href="https://github.com/mekkyz/confq/actions/workflows/test.yml?query=branch%3Amain"><img alt="tests" src="https://img.shields.io/github/actions/workflow/status/mekkyz/confq/test.yml?branch=main&label=tests&style=flat-square&labelColor=24292e"></a>
  <a href="https://github.com/mekkyz/confq/blob/main/LICENSE"><img alt="licence MIT" src="https://img.shields.io/github/license/mekkyz/confq?label=licence&style=flat-square&labelColor=24292e&color=0f4c6e"></a>
</p>

<p align="center"><a href="https://confq.dev/">Website</a> · <a href="https://confq.dev/docs/">Documentation</a> · <a href="https://confq.dev/playground/">Try it in your browser</a></p>

<p align="center"><picture><source media="(prefers-color-scheme: dark)" srcset="https://raw.githubusercontent.com/mekkyz/confq/main/docs/pictures/change-dark.gif"><img alt="A recording of a terminal: confq get shows the image nginx:1.27 in a compose.yml, confq set changes it to nginx:1.29, and git diff shows only this one line. The comment behind it is still there." src="https://raw.githubusercontent.com/mekkyz/confq/main/docs/pictures/change-light.gif" width="620"></picture></p>

confq changes a value in one file or in a whole folder, and your comments, blank lines and order stay where they are. If anything else would
change, it writes nothing. It is made for people, scripts and AI agents.

- **Change values** in YAML, [JSON with comments](https://confq.dev/docs/json/), [TOML](https://confq.dev/docs/toml/),
  [Terraform](https://confq.dev/docs/terraform/), [`.env`](https://confq.dev/docs/env/) and [INI](https://confq.dev/docs/ini/) files and in
  [the top of a Markdown file](https://confq.dev/docs/markdown/), all with paths such as `services.web.image`.
- **Find mistakes**: a broken file with [a possible repair](https://confq.dev/docs/problems/),
  [values that programs read differently](https://confq.dev/docs/surprising-values/), and
  [keys that Kubernetes, Compose or GitHub do not know](https://confq.dev/docs/commands/validate/).
- **Take a big YAML or JSON file apart** into small files, and [put it back](https://confq.dev/docs/way-back/).
- **Merge YAML and JSON in git** [entry by entry](https://confq.dev/docs/merge/), so two changes next to each other are no conflict.
- **Use it where you work**: in the terminal, [in an editor](https://confq.dev/docs/editors/), from [Python](https://confq.dev/docs/python/) or
  [JavaScript](https://confq.dev/docs/javascript/), and [in GitHub Actions](https://confq.dev/docs/github-actions/).

YAML files can use every command. [One table](https://confq.dev/docs/formats/) shows what works in the other formats.

## Install

<!-- not run: loads the program -->
```sh
curl -fsSL https://confq.dev/install.sh | sh
```

Or with `npm install --global @confq/cli` or `cargo install --locked confq`.
[All ways, also with Homebrew and for Windows](https://confq.dev/docs/installation/)

## Take a file apart and put it back

One small file for each service. Afterwards, only what you changed goes back.
[Kubernetes manifests](https://confq.dev/docs/documents/) become one file for each object.

<p align="center"><picture><source media="(prefers-color-scheme: dark)" srcset="https://raw.githubusercontent.com/mekkyz/confq/main/docs/pictures/apart-dark.gif"><img alt="A recording of a terminal: confq takes a compose.yml with 636 lines apart into 11 files, three lines are changed in one of them in an editor, confq puts everything back, and git diff shows only these three lines." src="https://raw.githubusercontent.com/mekkyz/confq/main/docs/pictures/apart-light.gif" width="620"></picture></p>

<!-- run
printf '%s\n' '# The shop' 'services:' '  web:' '    image: nginx:1.27   # the page' '    environment: {APP_VERSION: 1.10}' '' '  # the nightly backup needs this name' '  db:' "    image: 'postgres:17'" > compose.yml
-->
```console
$ confq split compose.yml --at services -o services
created services/web.yml
created services/db.yml
the way back: confq combine services --into compose.yml --at services
$ confq set services/db.yml image postgres:18
changed services/db.yml (1 line changed, 1 stays exactly as it is)
$ confq combine services --into compose.yml --at services
replaced: services.db (line 9) with services/db.yml
changed compose.yml (1 line changed, 8 stay exactly as they are)
```

If somebody else changes `compose.yml` in between, `combine` brings the older text back
([what to do then](https://confq.dev/docs/way-back/#the-parts-win)).

## Change a value

In one file, [at every service](https://confq.dev/docs/changing-values/#at-every-service), in
[a whole folder](https://confq.dev/docs/image-versions/) or in [a Helm template](https://confq.dev/docs/templates/).
`confq log` shows [who changed a value](https://confq.dev/docs/log/), and `confq merge` solves
[git conflicts](https://confq.dev/docs/merge/) in YAML and JSON files where both sides changed different entries.
For calculations, use [yq](https://github.com/mikefarah/yq).
After `pip install confq-cli` or `npm install @confq/cli`, a script in [Python](https://confq.dev/docs/python/) or
[JavaScript](https://confq.dev/docs/javascript/) can do it too.

```console
$ confq set compose.yml services.web.image nginx:1.29
changed compose.yml (1 line changed, 8 stay exactly as they are)
$ grep nginx compose.yml
    image: nginx:1.29   # the page
```

## Find and repair mistakes

`lint` finds [values that surprise](https://confq.dev/docs/surprising-values/), also [in GitHub Actions](https://confq.dev/docs/github-actions/).
For a broken file, confq shows the line and [a possible repair](https://confq.dev/docs/problems/).

```console
$ confq lint compose.yml
compose.yml:5:32: This is read as a number, so 1.10 becomes 1.1. Write "1.10" in quotes if it is a version or a name. (lost-zero)
1 finding in 1 file
```

## For scripts and AI agents

Many messages about a mistake name the command that helps, `--dry-run` shows a change without writing it, and `--format json` prints values
with their path and line. Without a terminal, only `confq edit` can ask something.
`gh skill install mekkyz/confq confq` teaches it to an agent. [The page for scripts and agents](https://confq.dev/docs/scripts-and-agents/)

```console
$ confq set compose.yml services.wbe.image nginx:1.30
error: compose.yml: there is nothing at services.wbe: the keys are web, db. The rest of the path is missing too, --create adds all of it

  tip: did you mean confq set compose.yml services.web.image nginx:1.30
$ confq get compose.yml services.web.image --format json
[
  {"file": "compose.yml", "document": null, "path": "services.web.image", "line": 4, "type": "str", "value": "nginx:1.29", "comments": [{"line": 4, "text": "# the page"}], "data": "nginx:1.29"}
]
```

## Is it safe?

confq changes only the characters it has to and does not write the whole file again. Before it saves, two independent parsers read the new
text, in a template, a `.env` file and an INI file only one. If anything else changed, nothing is written. confq never connects to the
internet. [How confq keeps your file as it is](https://confq.dev/docs/how-it-works/) has the details and the limits.

## More

[Comparison with yq and other tools](https://confq.dev/docs/comparison/), [changelog](https://confq.dev/docs/changelog/),
[contributing](https://github.com/mekkyz/confq/blob/main/CONTRIBUTING.md), [report a vulnerability](https://github.com/mekkyz/confq/blob/main/SECURITY.md),
licence: [MIT](https://github.com/mekkyz/confq/blob/main/LICENSE), the schemas inside it
[Apache 2.0 and MIT](https://github.com/mekkyz/confq/tree/main/crates/confq/schemas)

confq began in 2023 as ymlio, a small program in Go. In December 2026 it was rewritten in Rust and got its new name.
