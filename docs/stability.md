# What stays stable

A script that works with version 1.0, which was called ymlio, works with every 1.x, because confq follows [semantic versioning](https://semver.org) from 1.0.0 on.

**Version 1.1 makes five exceptions**
- `FILE:LINE:COLUMN` with exactly the column of a dash means the whole list item, also in `set` and `delete`. In 1.0, it meant the first
  value in the item.
- In a folder, `set -n` and `delete -n` list a map or a list with the line of its key, and an item that is one with its column too, as in
  `k8s/web.yml:9:5`. In 1.0, it was the first line inside. If `delete -n` gets the same entry twice, it lists it once.
- The last column of `paths` is a number if another document has the same kind and name. In 1.0, it was the name, but `--document` refused it.
- A change is refused if a merge key such as `<<: *base` would have no map any more, because many programs cannot read such a file.
- `set` writes a value such as `{{ name }}` in quotes, also where no text was before, because many programs cannot read the file without
  them. In 1.0, it wrote the value without quotes there. `--yaml` still does. Nothing is different for a value of Helm, such as
  `{{ .Values.image }}`, and in a file that has one.

**Version 1.2 makes three small ones more**
- `why` does not say "every program" any more for a value that comes through a merge key `<<`, because js-yaml 5 and the npm package `yaml`
  only know it with an option.
- `paths` with a folder lists both values of a key that is there twice in one map. In 1.1, it was only the first one.
- With a pattern such as `f/**/*.yml`, `get`, `paths`, `set -n` and `delete -n` list a file in a folder with a name such as `x.yml` once. In
  1.1, it was there twice.

**Version 1.3 makes these exceptions**, all but the first three for JSON files, because the result was wrong or was not JSON any more
- If one `set` gives an anchor (`&name`) and its alias (`*name`) the same new value, the alias stays, because it has this value then. In
  1.0, the value was written there too, and in a template with lines such as `{{- if }}` it still is.
- `paths` shows an entry with an alias as its key, such as `*x : 1`, with the name behind it. In 1.0, it was the name of the alias.
- After an error, `get` and `paths` with `--format json` print an object with `errors`. In 1.2, they printed nothing.
- `//` and `/* */` are comments and no part of a key or a value, also in a file such as `.babelrc`, in standard input and in a patch. JSON with
  comments that has a mistake, and JSON5 that confq cannot read for certain, are refused. In `.yml` files and in templates such as
  `a.json.j2`, they are still a part of a text, but a change that would damage them stops. So `log` counts fewer values in a file such as
  `tsconfig.json`, because an entry that is switched off with `//` is no value.
- `split`, `check` and `combine --into` stop at JSON with comments, unless they get `--json`. `combine --into` also stops if a part has YAML
  that JSON does not know, such as `x: hello`.
- What `set` and `patch` write is JSON: `{"a": 1}` for the first entry of an empty file or `{}`, and 31 for `0x1F`. In 1.0, it was `a: 1` and
  `0x1F`. A template of JSON gets a new entry as JSON too. A value that JSON does not have is refused, such as `&x 1`, `.inf` or
  `{{ .Values.x }}`.
- `edit` refuses entries without their brackets, such as `"a": 1,` and `"b": 2` on two lines. In 1.0, the first one got the text `"1,"`.
- `delete` and `patch` leave `{}` or `[]` if they take the last entry. In 1.0, a line with only spaces could stay between the brackets.
- In a `.jsonl` or `.ndjson` file, each line is a document. In 1.0, `1` and `2` on two lines were the text `1 2`.
- `lint` no longer reports `1e5`. YAML that JSON does not know, such as `a: 1` without quotes, is a finding of the rule `syntax` in a
  `.json` file.

**Version 1.4 makes three exceptions**, because the result was wrong
- In a template with lines such as `{% if %}` or `{{- if }}`, `paths` shows a value such as `{{ block_size }}` or `{{ end_date }}` as it is.
  Before, it was empty and of the type `null`, because the name starts like the word for a block. `lint`, `get` and all other commands read
  such a line in the same way now, so `lint` can end with 1 if a mistake is next to it.
- If `lint` finds a mistake in a file with the name `.md`, `.markdown` or `.mdx`, because the text of the page is no YAML, it checks only the
  YAML at the top instead. So the exit code can be 0 and not 1. A page without YAML at the top is left out with a note. A page that 1.0
  could read as a whole is checked as in 1.0.
- A comment such as `# ymlio: ignore unknown-key`, with a rule of `validate`, no longer stops `lint` with exit code 2.

`lint --repair` is new in 1.3, and with 1.4 it never changes the text of a Markdown file, only the YAML at the top.

Most other calls with a Markdown file ended with an error in 1.0 and work now, for example `confq get post.md title` and
`confq get 'docs/*.md' title`. A call that worked gives the same output and writes the same file.
[Markdown files](markdown.md) has the details.

**The new name in 1.4 breaks one thing**: a workflow for GitHub with `uses: mekkyz/ymlio@v1.3.0`, also with an older version, does not find
the action any more, because GitHub does not lead an action to a new name. [Write `mekkyz/confq@`](coming-from-ymlio.md).

**Version 1.5 makes two exceptions**
- A file with a name that ends with `.toml` is read as TOML. If it is no TOML, but YAML with a map or a list, it is read as YAML as before.
  Some files that were read as YAML before are TOML now:
  - `[a]` alone, an empty file and one with only comments, because they are right in both. So `set` writes `a = 1` into an
    empty one and not `a: 1`.
  - a single text such as `hello`, and a file with a `=` in a key at the top, such as `a = b: 1`. This is a mistake in TOML, so `lint` ends
    with 1 and most other commands with 2.
- A comment such as `# confq: ignore invisible-character` beside `|` or above a text over several lines counts for the whole text, because
  before, no comment did. So `lint` can end with 0 and not 1.

**Version 1.6 makes two exceptions**, one for a text over several lines and one for `.env`, INI and HCL
- If a new value has several lines and is no map, no list and no other YAML, `set` writes a text
  [with all its lines](changing-values.md#a-text-over-several-lines), because the result was wrong. Before, a new key, or one that was a
  number, got the lines joined with blanks, and the lines with `#` at the top, such as `#!/bin/bash`, became comments. A value with nothing
  but such lines was refused. `--yaml` still reads all of this as YAML, and nothing is different for a text that was there already.
- A file with a name such as `.env`, `.env.local`, `web.env`, `app.ini`, `setup.cfg` or `.gitconfig` is read as what it is, and so is a
  `.conf`, `.cfg` or `.cnf` file that [is INI](ini.md#which-files-are-ini). If it is YAML with a map or a list, it is read as YAML as
  before. An empty file, or one with only comments, is no YAML any more: `set .env PORT 80` writes `PORT=80` there. Before, it was
  `PORT: 80`, which most programs cannot read in such a file.
- `lint` can find something in a `.env` or INI file. Before, a file with `A=1` in it was a single text in YAML, and always fine.
- A file that ends with `.tf`, `.tofu`, `.tfvars`, `.hcl` or `.nomad`, also with `.example` behind it, is read as
  [HCL](terraform.md). If it is YAML with a map or a list, it is read as YAML as before.

**Version 1.7 makes two exceptions** for `set` without `--text`, because the result was wrong
- A new text that starts with `---` keeps its lines too. In 1.6, they were joined with blanks.
- A text from a Windows file gets normal line breaks. Before, it was one line in quotes with `\r\n` in it, also in place of a text that was
  there already, and bash can fail on a script like that. `--text` still keeps every character.

**Only a major version (2.0) may change or remove**
- commands, their flags and the order of their arguments
- the meaning of the exit codes 0, 1 and 2
- the form of paths, such as `services.web.ports[0]`, `containers[name=web]`, `services[*].image`, `[**].image` and `compose.yml:14`
- what `split` calls the files, and how `combine` finds the keys again
- `__RAW` and `__IMPORT`, and the comments `# confq: ignore` and `# ymlio: ignore`
- the command `ymlio`, which was the name of confq until version 1.3 ([what else stays](coming-from-ymlio.md#what-stays))
- the names of the rules of `lint` and `validate`, also as the codes that `confq lsp` sends to an editor
- the fields in the output of `--format json`: new ones can come, but none is removed or gets another meaning
- what a command writes to standard output, and that messages go to standard error

**A minor version (1.1, 1.2) may add**
- commands, flags and fields in JSON. If a file has the name of a new command, such as `validate`, write `confq ./validate` for the file
- lint rules and newer schemas for `validate`, so an update can bring new findings. Name a fixed version on a build server, as in the example
  for [GitHub Actions](github-actions.md)
- support for files that confq refused before
- conflicts that `confq merge` can join, and checks that make it stop with exit code 1

It may also write a changed value in another form, such as `|`, `>` or quotes. What the value says stays the same.

**This may change at any time**
- the wording of messages and of the help, and the order of notes
- the interactive view, its keys and colours
- which repair is shown for a broken file, and which findings have a `command` in JSON
- the tools of `confq mcp`, their arguments and their words, because an agent reads them new each time
- what `confq lsp` offers at a finding or while you type, and what it says about a value
- the library `confq-core`
- the modules for [Python](python.md) and [JavaScript](javascript.md), because they are new. Only the codes of their errors stay
- the oldest Rust version that can compile it

A bug that damages or loses data is fixed right away, even if somebody relies on it.

Before something is removed, a minor version says on standard error what to use instead, and the [changelog](../CHANGELOG.md) lists it
under "Deprecated". It keeps working until the next major version.

## Standards

| What | Standard |
|---|---|
| YAML | [1.2.2](https://yaml.org/spec/1.2.2/). `lint` and `why` also know what programs with 1.1 read |
| `confq validate --schema` | [JSON Schema](https://json-schema.org), the drafts 4 to 2020-12 |
| `confq patch` | JSON Patch, [RFC 6902](https://www.rfc-editor.org/rfc/rfc6902) |
| Paths that start with `/` | JSON Pointer, [RFC 6901](https://www.rfc-editor.org/rfc/rfc6901) |
| `--format gitlab` of `lint` and `validate` | the [Code Quality report](https://docs.gitlab.com/ci/testing/code_quality/) of GitLab. A finding keeps its fingerprint with every 1.x |
| `--format sarif` of `lint` and `validate` | [SARIF 2.1.0](https://docs.oasis-open.org/sarif/sarif/v2.1.0/sarif-v2.1.0.html) |
