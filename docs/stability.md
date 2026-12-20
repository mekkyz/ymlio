# What stays stable

ymlio follows [semantic versioning](https://semver.org) from 1.0.0 on. A script that works with 1.0 works with every 1.x.

**Only a new major version (2.0) may change or remove**
- commands, their flags and the order of their arguments
- the meaning of the exit codes 0, 1 and 2
- the form of paths, such as `services.web.ports[0]`, `containers[name=web]` and `compose.yml:14`
- what `split` calls the files, and how `combine` finds the keys again
- `__RAW` and `__IMPORT`, and the comment `# ymlio: ignore`
- the names of the lint rules
- the fields in the output of `--format json`, with their names and meaning
- what a command writes to standard output, and that messages go to standard error

**A minor version (1.1, 1.2) may add**
- commands, flags and fields in JSON
- lint rules, so a file without findings can have one after an update. Use a fixed version on a build server, as in the
  examples for [pre-commit and GitHub Actions](programs.md#pre-commit-and-github-actions)
- support for more kinds of files, where ymlio said before that it cannot do it

**This may change at any time**
- the words of messages and of the help, and the order of notes
- the interactive view, its keys and colours
- which repair is shown for a broken file
- the library `ymlio-core`, until it has a page like this one
- the oldest Rust version that can compile it

A mistake that damages or loses data is repaired at once, also if somebody could rely on it.

## Before something goes away

A minor version announces it: ymlio says on standard error what to use in its place, and the [changelog](../CHANGELOG.md) names it
under "Goes away". It keeps working until the next major version.

## Standards

| What | Standard |
|---|---|
| YAML | [1.2.2](https://yaml.org/spec/1.2.2/), and what programs with 1.1 read differently is compared too |
| `ymlio patch` | JSON Patch, [RFC 6902](https://www.rfc-editor.org/rfc/rfc6902) |
| Paths that start with `/` | JSON Pointer, [RFC 6901](https://www.rfc-editor.org/rfc/rfc6901) |
| `ymlio lint --format sarif` | [SARIF 2.1.0](https://docs.oasis-open.org/sarif/sarif/v2.1.0/sarif-v2.1.0.html) |
