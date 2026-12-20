# Help to build ymlio

Mistakes and ideas are welcome as an [issue](https://github.com/mekkyz/ymlio/issues). For a larger change, please ask in an issue
first, so that nobody works for nothing.

## Build and test

You need [Rust](https://rustup.rs) and git.

<!-- not run: these are the tests themselves -->
```sh
cargo test
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo build -p ymlio-core --target wasm32-unknown-unknown
```

The program is then in `target/debug/ymlio`.

## Where things are

| Place | What it is |
|---|---|
| `crates/ymlio-core` | the library: reads, cuts, changes and proves texts. It touches no file and prints nothing |
| `crates/ymlio` | the program: one file for each command in `src/commands` |
| `crates/ymlio-wasm`, `playground` | the library for a browser, and the [page](playground/README.md) that shows it |
| `docs` | the pages. The ones in `docs/commands` are made from the help |
| `packaging` | everything for a release, see [its page](packaging/README.md) |

## Rules

- **The promise comes first.** A change may never damage a file or change something that nobody asked for. If ymlio cannot be
  sure, it stops and says why.
- Every change of the behaviour has a test that fails without it.
- No file may make the program panic. The library has no `unsafe` code and one dependency, the second parser.
- A new dependency needs a reason, one line in `Cargo.toml`.
- Messages say where, what and how to go on, in everyday words.
- Names are written out in full. A comment is one short line, and only there if the name does not say it.
- Commit messages follow [Conventional Commits](https://www.conventionalcommits.org), such as `fix: keep the last blank line`.

## Change a page

The tests run every command of the README and of the pages, and compare the output. This writes the real output into them, so
look at the difference afterwards:

<!-- not run: writes into these pages -->
```sh
YMLIO_RENEW=1 cargo test --test documentation
```

A block with `console` is run. A comment `file: NAME` above a block makes a file of it, and a block with `sh` is not run, so a
comment `not run: REASON` has to say why.
