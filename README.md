<h1 align="center"><picture><source media="(prefers-color-scheme: dark)" srcset="https://raw.githubusercontent.com/mekkyz/ymlio/main/docs/pictures/logo-dark.svg"><img alt="ymlio" src="https://raw.githubusercontent.com/mekkyz/ymlio/main/docs/pictures/logo.svg" width="310" height="70"></picture></h1>

<p align="center"><b>Take big YAML files apart. Put them back. Nothing else changes.</b></p>

<p align="center">
  <a href="https://github.com/mekkyz/ymlio/releases/latest"><img alt="newest version" src="https://img.shields.io/github/v/release/mekkyz/ymlio?label=version&style=flat-square&labelColor=24292e&color=0f4c6e"></a>
  <a href="https://github.com/mekkyz/ymlio/actions/workflows/test.yml?query=branch%3Amain"><img alt="tests" src="https://img.shields.io/github/actions/workflow/status/mekkyz/ymlio/test.yml?branch=main&label=tests&style=flat-square&labelColor=24292e"></a>
  <a href="https://github.com/mekkyz/ymlio/blob/main/LICENSE"><img alt="licence MIT" src="https://img.shields.io/github/license/mekkyz/ymlio?label=licence&style=flat-square&labelColor=24292e&color=0f4c6e"></a>
</p>

<p align="center"><a href="https://ymlio.com/">Website</a> · <a href="https://ymlio.com/docs/">Documentation</a> · <a href="https://ymlio.com/playground/">Try it in your browser</a></p>

<p align="center"><picture><source media="(prefers-color-scheme: dark)" srcset="https://raw.githubusercontent.com/mekkyz/ymlio/main/docs/pictures/apart-dark.gif"><img alt="A recording of a terminal: ymlio takes a compose.yml with 636 lines apart into 11 files, three lines are changed in one of them in an editor, ymlio puts everything back, and git diff shows only these three lines." src="https://raw.githubusercontent.com/mekkyz/ymlio/main/docs/pictures/apart-light.gif" width="620"></picture></p>

ymlio splits a file into small parts, changes single values and repairs mistakes. Your comments, blank lines and order stay where they are.
[JSON files](https://ymlio.com/docs/json/) such as `tsconfig.json` work too, also with comments.

## Install

<!-- not run: loads the program -->
```sh
curl -fsSL https://ymlio.com/install.sh | sh
```

Or with `brew install mekkyz/tap/ymlio`, `npm install --global @ymlio/cli` or `cargo install --locked ymlio`.
[All ways, also for Windows](https://ymlio.com/docs/installation/)

## Take a file apart and put it back

One small file for each service. Afterwards, only what you changed goes back.
[Kubernetes manifests](https://ymlio.com/docs/documents/) become one file for each object.

<!-- run
printf '%s\n' '# The shop' 'services:' '  web:' '    image: nginx:1.27   # the page' '    environment: {APP_VERSION: 1.10}' '' '  # the nightly backup needs this name' '  db:' "    image: 'postgres:17'" > compose.yml
-->
```console
$ ymlio split compose.yml --at services -o services
created services/web.yml
created services/db.yml
the way back: ymlio combine services --into compose.yml --at services
$ ymlio set services/db.yml image postgres:18
changed services/db.yml (1 line changed, 1 stays exactly as it is)
$ ymlio combine services --into compose.yml --at services
replaced: services.db (line 9) with services/db.yml
changed compose.yml (1 line changed, 8 stay exactly as they are)
```

If somebody else changes `compose.yml` in between, `combine` brings the older text back
([what to do then](https://ymlio.com/docs/way-back/#the-parts-win)).

## Change a value

In one file, [at every service](https://ymlio.com/docs/changing-values/#at-every-service), in
[a whole folder](https://ymlio.com/docs/image-versions/) or in [a Helm template](https://ymlio.com/docs/templates/).
`ymlio log` shows [who changed a value](https://ymlio.com/docs/log/), and `ymlio merge` solves
[git conflicts](https://ymlio.com/docs/merge/) where both sides changed different entries. For calculations, use [yq](https://github.com/mikefarah/yq).
After `pip install ymlio` or `npm install @ymlio/cli`, a script in [Python](https://ymlio.com/docs/python/) or
[JavaScript](https://ymlio.com/docs/javascript/) can do it too.

```console
$ ymlio set compose.yml services.web.image nginx:1.29
changed compose.yml (1 line changed, 8 stay exactly as they are)
$ grep nginx compose.yml
    image: nginx:1.29   # the page
```

## Find and repair mistakes

`lint` finds [values that surprise](https://ymlio.com/docs/surprising-values/), also [in GitHub Actions](https://ymlio.com/docs/github-actions/).
For a broken file, ymlio shows the line and [a possible repair](https://ymlio.com/docs/problems/).

```console
$ ymlio lint compose.yml
compose.yml:5:32: This is read as a number, so 1.10 becomes 1.1. Write "1.10" in quotes if it is a version or a name. (lost-zero)
1 finding in 1 file
```

## For scripts and AI agents

Many messages about a mistake name the command that helps, `--dry-run` shows a change without writing it, and `--format json` prints values
with their path and line. Without a terminal, only `ymlio edit` can ask something.
[The page for scripts and agents](https://ymlio.com/docs/scripts-and-agents/)

```console
$ ymlio set compose.yml services.wbe.image nginx:1.30
error: compose.yml: there is nothing at services.wbe: the keys are web, db. The rest of the path is missing too, --create adds all of it

  tip: did you mean ymlio set compose.yml services.web.image nginx:1.30
$ ymlio get compose.yml services.web.image --format json
[
  {"file": "compose.yml", "document": null, "path": "services.web.image", "line": 4, "type": "str", "value": "nginx:1.29", "data": "nginx:1.29"}
]
```

## Is it safe?

ymlio changes only the characters it has to and does not write the whole file again. Before it saves, two independent parsers read the
new text, in a template only one. If anything else changed, nothing is written. ymlio never connects to the internet.
[How ymlio keeps your file as it is](https://ymlio.com/docs/how-it-works/) has the details and the limits.

## More

[Comparison with yq and other tools](https://ymlio.com/docs/comparison/), [changelog](https://ymlio.com/docs/changelog/),
[contributing](https://github.com/mekkyz/ymlio/blob/main/CONTRIBUTING.md), [report a vulnerability](https://github.com/mekkyz/ymlio/blob/main/SECURITY.md),
licence: [MIT](https://github.com/mekkyz/ymlio/blob/main/LICENSE), the schemas inside it
[Apache 2.0 and MIT](https://github.com/mekkyz/ymlio/tree/main/crates/ymlio/schemas)
