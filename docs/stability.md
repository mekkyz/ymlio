# What stays stable

confq follows [semantic versioning](https://semver.org), and version 1.7 is the start: a script that works with it works with every later 1.x.

**Only a major version (2.0) may change or remove**
- commands, their flags and the order of their arguments
- the meaning of the exit codes 0, 1 and 2
- the form of paths, such as `services.web.ports[0]`, `containers[name=web]`, `services[*].image`, `[**].image` and `compose.yml:14`
- what `split` calls the files, and how `combine` finds the keys again
- `__RAW` and `__IMPORT`, and the comment `# confq: ignore`
- the names of the rules of `lint` and `validate`, also as the codes that `confq lsp` sends to an editor
- the fields in the output of `--format json`: new ones can come, but none is removed or gets another meaning
- what a command writes to standard output, and that messages go to standard error

**A minor version (1.8, 1.9) may add**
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
