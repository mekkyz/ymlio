# What stays stable

A script that works with ymlio 1.0 works with every 1.x, because ymlio follows [semantic versioning](https://semver.org) from 1.0.0 on.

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

**Version 1.3 makes one exception**
- If one `set` gives an anchor (`&name`) and its alias (`*name`) the same new value, the alias stays, because it has this value then. In
  1.0, the value was written there too, and in a template it still is.

**Only a major version (2.0) may change or remove**
- commands, their flags and the order of their arguments
- the meaning of the exit codes 0, 1 and 2
- the form of paths, such as `services.web.ports[0]`, `containers[name=web]`, `services[*].image`, `[**].image` and `compose.yml:14`
- what `split` calls the files, and how `combine` finds the keys again
- `__RAW` and `__IMPORT`, and the comment `# ymlio: ignore`
- the names of the lint rules
- the fields in the output of `--format json`: new ones can come, but none is removed or gets another meaning
- what a command writes to standard output, and that messages go to standard error

**A minor version (1.1, 1.2) may add**
- commands, flags and fields in JSON
- lint rules, so an update can bring new findings. Name a fixed version on a build server, as in the example
  for [GitHub Actions](github-actions.md)
- support for files that ymlio refused before
- conflicts that `ymlio merge` can join, and checks that make it stop with exit code 1

It may also write a changed value in another form, such as `|`, `>` or quotes. What the value says stays the same.

**This may change at any time**
- the wording of messages and of the help, and the order of notes
- the interactive view, its keys and colours
- which repair is shown for a broken file
- the library `ymlio-core`
- the oldest Rust version that can compile it

A bug that damages or loses data is fixed right away, even if somebody relies on it.

Before something is removed, a minor version says on standard error what to use instead, and the [changelog](../CHANGELOG.md) lists it
under "Deprecated". It keeps working until the next major version.

## JSON files after 1.1

Not released yet. These calls end in another way than in 1.1, because the result was wrong or was not JSON any more. All of them are about
files that end with `.json`, `.jsonc`, `.code-workspace`, `.json5`, `.jsonl` or `.ndjson`, except for the first three.

- JSON with `//` or `/* */`: the comments are no longer part of a key or a value, also in a file such as `.babelrc`, in standard input and
  in the operations for `patch`.
- In a file that is read as YAML, such as a `.yml` file, a change stops if it would damage the comments of JSON. 1.1.2 has this stop too, for
  all files.
- `split`, `check` and `combine --into` stop at JSON with comments, also if a part is such a file, unless they get `--json`.
- `combine --into` stops if a JSON file would not be JSON any more, because a part has YAML that JSON does not know, such as `x: hello`.
- A file with such comments is refused if it is broken as JSON, also if YAML could read it by taking a comment for text.
- The first entry of `{}`, `[]`, `null` or an empty file is written as `{"a": 1}` or `[1]`. Before, it was `a: 1` or `- 1`. A new value for
  the whole file is JSON too, so a text gets double quotes.
- A new number such as `0x1F` or `01234` is written as 31 or 1234, and a note says so. A value that JSON does not have, such as `&x 1`,
  `.inf` or `{{ .Values.x }}`, is refused, and so is one with comments.
- `delete` and `patch` leave `{}` or `[]` if they take the last entry of a map or a list over several lines, as the help says. Before, a
  line with only spaces stayed between the brackets.
- JSON5 that ymlio cannot read for certain is refused.
- In a `.jsonl` or `.ndjson` file, `1`, `2` and `3` on three lines are three values. Before, they were the text `1 2 3`.
- `lint` reports a file that can only be read as YAML, a value over several lines in a `.jsonl` or `.ndjson` file, a comma too many, and a
  comment in `package.json`, `package-lock.json` or `composer.json`. It no longer reports `1e5` in JSON.

## Standards

| What | Standard |
|---|---|
| YAML | [1.2.2](https://yaml.org/spec/1.2.2/). `lint` and `why` also know what programs with 1.1 read |
| `ymlio patch` | JSON Patch, [RFC 6902](https://www.rfc-editor.org/rfc/rfc6902) |
| Paths that start with `/` | JSON Pointer, [RFC 6901](https://www.rfc-editor.org/rfc/rfc6901) |
| `ymlio lint --format sarif` | [SARIF 2.1.0](https://docs.oasis-open.org/sarif/sarif/v2.1.0/sarif-v2.1.0.html) |
