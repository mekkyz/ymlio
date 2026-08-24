# Contributing

Bugs and ideas are welcome as an [issue](https://github.com/mekkyz/ymlio/issues), questions in the
[discussions](https://github.com/mekkyz/ymlio/discussions). Please ask in an issue before you start on a larger change. The
[code of conduct](CODE_OF_CONDUCT.md) applies everywhere here.

## Build and test

You need [Rust](https://rustup.rs) and git. The program is in `target/debug/ymlio` afterwards.

<!-- not run: these are the tests themselves -->
```sh
cargo test
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo build -p ymlio-core --target wasm32-unknown-unknown
```

## Where things are

[How ymlio works inside](docs/inside.md) shows the way of one change through the code.

| Place | What it is |
|---|---|
| `crates/ymlio-core` | the library that reads, splits and changes texts. It touches no files and prints nothing |
| `crates/ymlio` | the program, with one file per command in `src/commands` |
| `crates/ymlio-wasm`, `playground` | the library for a browser, and the [page](https://ymlio.com/playground/) that uses it ([how to build it](playground/README.md)) |
| `docs` | the pages. Those in `docs/commands` are made from the help texts in `src/commands` |
| `website` | the [site](https://ymlio.com/) with these pages ([how to build it](website/README.md)) |
| `comparison` | the script and the lists of files behind the [comparison with other tools](docs/comparison.md) |
| `packaging` | everything for a [release](packaging/README.md) |
| `packaging/python`, `packaging/npm` | the modules for [Python](docs/python.md) and [JavaScript](docs/javascript.md) with their tests. They ask the program, and `crates/ymlio/src/commands/library.rs` answers |
| `skills` | instructions for AI agents, whose commands a test runs ([SKILL.md](skills/ymlio/SKILL.md)) |

## Rules

- A change may never damage a file or change something that nobody asked for. If ymlio is not sure, it stops and says why.
- Every change in behaviour has a test that fails without it.
- No file may make the program panic. The library has no `unsafe` code and only four
  dependencies: the second parsers for YAML, TOML and HCL, and one that looks for the patterns of a schema.
- Explain a new dependency in one line in `Cargo.toml`.
- Messages say where, what and how to go on, in everyday words.
- Write names in full. Comments are one short line, and only where the code does not say it.
- Commit messages follow [Conventional Commits](https://www.conventionalcommits.org), such as `fix: keep the last blank line`.

## Change a page

The tests run every `console` block of the pages and compare the output. This writes the real output into the pages, so check the
difference afterwards:

<!-- not run: writes into these pages -->
```sh
YMLIO_RENEW=1 cargo test --test documentation -- --test-threads=1
```

It needs one thread, because two tests write the same files. A comment `file: NAME` above a block writes it into a file. `sh` blocks are
not run and need a comment `not run: REASON`.

The examples in `docs/python.md` are run by `python3 packaging/python/test_ymlio.py`, and the ones in `docs/javascript.md` by
`node --test packaging/npm/cli.test.js`, both after `cargo build`. A comment `now: NAME` above a block compares the file with it.

In `docs/commands`, you only write the part between "Examples" and "Flags". The rest comes from the help of the command, so change it
there and run the line above. Each example of the help has to be on its page, with its real output or in an `sh` block.

The heading and the first paragraph of a page are also its title and its description on the website and in search engines. A new page
needs a line in [docs/README.md](docs/README.md).
