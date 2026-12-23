# What stays stable

A script that works with ymlio 1.0 works with every 1.x, because ymlio follows [semantic versioning](https://semver.org) from 1.0.0 on.
Version 1.1 makes one exception: `FILE:LINE:COLUMN` with exactly the column of a dash now means the whole list item, also in `set` and
`delete`. In 1.0, it meant the first value in the item.

**Only a major version (2.0) may change or remove**
- commands, their flags and the order of their arguments
- the meaning of the exit codes 0, 1 and 2
- the form of paths, such as `services.web.ports[0]`, `containers[name=web]`, `services[*].image`, `[**].image` and `compose.yml:14`
- what `split` calls the files, and how `combine` finds the keys again
- `__RAW` and `__IMPORT`, and the comment `# ymlio: ignore`
- the names of the lint rules
- the fields in the output of `--format json`, with their names and meaning
- what a command writes to standard output, and that messages go to standard error

**A minor version (1.1, 1.2) may add**
- commands, flags and fields in JSON
- lint rules, so an update can bring new findings. Name a fixed version on a build server, as in the example
  for [GitHub Actions](github-actions.md)
- support for files that ymlio refused before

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

## Standards

| What | Standard |
|---|---|
| YAML | [1.2.2](https://yaml.org/spec/1.2.2/). `lint` and `why` also know what programs with 1.1 read |
| `ymlio patch` | JSON Patch, [RFC 6902](https://www.rfc-editor.org/rfc/rfc6902) |
| Paths that start with `/` | JSON Pointer, [RFC 6901](https://www.rfc-editor.org/rfc/rfc6901) |
| `ymlio lint --format sarif` | [SARIF 2.1.0](https://docs.oasis-open.org/sarif/sarif/v2.1.0/sarif-v2.1.0.html) |
