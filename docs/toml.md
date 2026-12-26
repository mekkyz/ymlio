# Change values in TOML and keep the comments

confq also reads and changes TOML files such as `Cargo.toml` and `pyproject.toml`, with the same paths as in YAML. Only the value that you
name changes. [Some commands](#what-does-not-work-yet), such as `split` and `merge`, do not know TOML yet.

<!-- file: Cargo.toml -->
```toml
# The shop, ask Ada before you change it
[package]
name = "shop"
version = '1.4.0'   # the same as in the image

[dependencies]
serde = { version = "1.0", features = ["derive"] }

[[bin]]
name = "server"

[[bin]]
name = "worker"
```

```console
$ confq set Cargo.toml package.version 1.5.0 --dry-run
--- Cargo.toml
+++ Cargo.toml (changed)
@@ -1,7 +1,7 @@
 # The shop, ask Ada before you change it
 [package]
 name = "shop"
-version = '1.4.0'   # the same as in the image
+version = '1.5.0'   # the same as in the image
 
 [dependencies]
 serde = { version = "1.0", features = ["derive"] }
dry run, nothing was written (1 line changed, 12 stay exactly as they are)
```

```console
$ confq get Cargo.toml 'dependencies.serde.features[0]'
derive
$ confq get Cargo.toml 'bin[*].name'
server
worker
$ confq paths Cargo.toml package
package.name	shop
package.version	1.4.0
```

A new key goes to the end of its table, and `[+]` adds an item or a new `[[bin]]`. Only a new package can have
[another place](#packages-of-rust-and-python).

```console
$ confq set Cargo.toml 'bin[+]' '{ name = "backup" }' --dry-run
--- Cargo.toml
+++ Cargo.toml (changed)
@@ -11,3 +11,6 @@
 
 [[bin]]
 name = "worker"
+
+[[bin]]
+name = "backup"
dry run, nothing was written (3 lines added, 13 stay exactly as they are)
```

`rename` gives a table its new name in every header, also in one such as `[bin.part]`:

```console
$ confq rename Cargo.toml bin example --dry-run
--- Cargo.toml
+++ Cargo.toml (changed)
@@ -6,8 +6,8 @@
 [dependencies]
 serde = { version = "1.0", features = ["derive"] }
 
-[[bin]]
+[[example]]
 name = "server"
 
-[[bin]]
+[[example]]
 name = "worker"
dry run, nothing was written (2 lines added, 2 removed, 11 stay exactly as they are)
```

If the name of a dependency or a feature is also in `[features]`, such as in `"dep:serde"` or `"serde/derive"`, a note says where, for
`delete` too. It stays as it is.

`sort` puts the keys of a table in order, or with `--values` the items of a list:

<!-- file: api/Cargo.toml -->
```toml
[dependencies]
tokio = { version = "1", features = ["net", "macros"] }
serde.workspace = true
# only for the errors
anyhow = "1"

# from this workspace
shop-types = { path = "../types" }
shop-data = { path = "../data" }
```

```console
$ confq sort api/Cargo.toml dependencies --dry-run
note: api/Cargo.toml: line 1: dependencies has 2 parts with a blank line or other lines between them, and each part is sorted on its own
note: api/Cargo.toml: line 7: "# from this workspace" stays as a heading, it was above "shop-types" and is now above "shop-data"
--- api/Cargo.toml
+++ api/Cargo.toml (changed)
@@ -1,9 +1,9 @@
 [dependencies]
-tokio = { version = "1", features = ["net", "macros"] }
-serde.workspace = true
 # only for the errors
 anyhow = "1"
+serde.workspace = true
+tokio = { version = "1", features = ["net", "macros"] }
 
 # from this workspace
-shop-types = { path = "../types" }
 shop-data = { path = "../data" }
+shop-types = { path = "../types" }
dry run, nothing was written (3 lines added, 3 removed, 6 stay exactly as they are)
$ confq sort api/Cargo.toml dependencies.tokio.features --values
changed api/Cargo.toml (1 line changed, 8 stay exactly as they are)
```

A key goes with the comments directly above it, but not past a blank line. So each part is sorted on its own, and a comment above a whole
part stays there. `[tables]` with a header stay where they are too.

## Give a table new contents

For a table that is there, the new value is everything that should be in it. What stays the same keeps its lines and comments, and a note
counts the comments that go with the rest:

<!-- file: tools/Cargo.toml -->
```toml
[dependencies]
anyhow = "1"
# only for the tests
rand = "0.9"
serde = "1.0" # data
```

```console
$ confq set tools/Cargo.toml dependencies '{"anyhow": "1", "serde": {"version": "1.0", "features": ["derive"]}}' --dry-run
note: tools/Cargo.toml: 1 comment in the old value is gone
--- tools/Cargo.toml
+++ tools/Cargo.toml (changed)
@@ -1,5 +1,3 @@
 [dependencies]
 anyhow = "1"
-# only for the tests
-rand = "0.9"
-serde = "1.0" # data
+serde = { version = "1.0", features = ["derive"] } # data
dry run, nothing was written (1 line changed, 2 removed, 2 stay exactly as they are)
```

The value can be TOML, JSON or YAML. So a script can read a table with `--format json`, change it and write it back, and only the
difference changes in the file:

```console
$ confq get tools/Cargo.toml dependencies --format json > old.json
$ python3 -c 'import json; new = json.load(open("old.json"))[0]["data"]; new["rand"] = "0.10"; print(json.dumps(new))' > new.json
$ confq set tools/Cargo.toml dependencies "$(cat new.json)" --dry-run
--- tools/Cargo.toml
+++ tools/Cargo.toml (changed)
@@ -1,5 +1,5 @@
 [dependencies]
 anyhow = "1"
 # only for the tests
-rand = "0.9"
+rand = "0.10"
 serde = "1.0" # data
dry run, nothing was written (1 line changed, 4 stay exactly as they are)
```

From [Python](python.md#a-toml-file) and [JavaScript](javascript.md#a-toml-file), `set` does the same with a list, a dict or an object.

JSON and YAML get the form that most files have:

- A new table has a header such as `[tool.black]`, and each table of a list has one such as `[[bin]]`. Packages, authors and a few more stand
  in brackets on one line. If the last table beside the new one is in brackets, the new one is too.
- A list that is longer than 80 characters has a line for each item, but not in place of one on a single line.
- JSON has only texts for dates. A date that is there stays a date, and `1.0` stays a fraction if a program writes it as `1`.

What you write as TOML stays as you write it. A list of numbers or of texts in `"` is JSON too, so in place of another list, the items that
stay the same keep their lines.

## Packages of Rust and Python

These are the everyday changes, with the path that each one needs:

| What you want | `Cargo.toml` | `pyproject.toml` |
|---|---|---|
| a new package | `dependencies.anyhow` | `'project.dependencies[+]'` |
| another version | `dependencies.anyhow`, or `dependencies.serde.version` in a table | `'project.dependencies[name=httpx]'`, with the whole new text such as `'httpx>=0.28'` |
| a feature | `'dependencies.anyhow.features[+]'`, with `--create` if it is the first one | a new text for the whole item |
| a tool or a part of it | `profile.release`, `package.metadata.docs` | `tool.black`, `tool.ruff.lint` |
| one of several tables | `'bin[name=worker].path'` | `'tool.mypy.overrides[module=yaml]'` |

A list of Python has texts such as `"httpx[http2]>=0.27"`, and `[name=httpx]` finds the one about this package:

<!-- file: pyproject.toml -->
```toml
[project]
name = "shop"
dependencies = [
    "click>=8.1",
    "httpx[http2]>=0.27",
    "rich",
]

[tool.black]
line-length = 100
```

```console
$ confq set pyproject.toml 'project.dependencies[name=httpx]' 'httpx[http2]>=0.28' 'project.dependencies[+]' 'pydantic>=2' --dry-run
--- pyproject.toml
+++ pyproject.toml (changed)
@@ -2,7 +2,8 @@
 name = "shop"
 dependencies = [
     "click>=8.1",
-    "httpx[http2]>=0.27",
+    "httpx[http2]>=0.28",
+    "pydantic>=2",
     "rich",
 ]
 
dry run, nothing was written (2 lines added, 1 removed, 9 stay exactly as they are)
```

`[name=httpx]` only takes a text about the same package. With `'>=0.28'` alone it stops, and the tip shows the whole text.
A number such as `[1]` takes any text. `[+]` with a package that is there already adds a second line, because two lines with different
markers are allowed, and a note names the first one with the command that changes it.

```console
$ confq delete pyproject.toml 'project.dependencies[name=rich]' tool.black --dry-run
--- pyproject.toml
+++ pyproject.toml (changed)
@@ -3,8 +3,4 @@
 dependencies = [
     "click>=8.1",
     "httpx[http2]>=0.27",
-    "rich",
 ]
-
-[tool.black]
-line-length = 100
dry run, nothing was written (4 lines removed, 6 stay exactly as they are)
```

If the packages of a table or of such a list are in order, a new one goes to its place, as with `cargo add` and `uv add`. Any other new key or
item goes to the end. The first feature makes a table of a version:

<!-- file: cli/Cargo.toml -->
```toml
[features]
logs = ["dep:tracing"]

[dependencies]
clap = "4.5"
tracing = "0.1"
```

```console
$ confq set cli/Cargo.toml 'dependencies.clap.features[+]' derive --create
note: cli/Cargo.toml: dependencies.clap was a text and is a table with this version now
changed cli/Cargo.toml (1 line changed, 5 stay exactly as they are)
$ confq delete cli/Cargo.toml dependencies.tracing --dry-run
note: cli/Cargo.toml: line 2: tracing is also at features.logs[0], nothing changes there
--- cli/Cargo.toml
+++ cli/Cargo.toml (changed)
@@ -3,4 +3,3 @@
 
 [dependencies]
 clap = { version = "4.5", features = ["derive"] }
-tracing = "0.1"
dry run, nothing was written (1 line removed, 5 stay exactly as they are)
```

In a workspace, one command raises the versions of all its own packages, which are the ones with a `path`. A sign such as `=` stays in front
of a version:

<!-- file: workspace/Cargo.toml -->
```toml
[workspace.dependencies]
shop-core = { version = "=1.4.0", path = "crates/core" }
shop-web = { version = "1.4.0", path = "crates/web" }
shop-tests = { path = "crates/tests" }
serde = { version = "1.0", features = ["derive"] }
```

```console
$ confq set workspace/Cargo.toml 'workspace.dependencies[**].version' 1.5.0 --where 'workspace.dependencies[**].path' --dry-run
note: workspace/Cargo.toml: 1 version keeps the sign in front, as at workspace.dependencies.shop-core.version
--- workspace/Cargo.toml
+++ workspace/Cargo.toml (changed)
@@ -1,5 +1,5 @@
 [workspace.dependencies]
-shop-core = { version = "=1.4.0", path = "crates/core" }
-shop-web = { version = "1.4.0", path = "crates/web" }
+shop-core = { version = "=1.5.0", path = "crates/core" }
+shop-web = { version = "1.5.0", path = "crates/web" }
 shop-tests = { path = "crates/tests" }
 serde = { version = "1.0", features = ["derive"] }
dry run, nothing was written (2 lines changed, 3 stay exactly as they are)
```

`[**]` only changes what is there, and `[*]` would also give `shop-tests` a version.

confq never goes online, so it does not know the newest version or the features of a package, and it does not change `Cargo.lock` or
`uv.lock`. `cargo add`, `uv add` and `poetry add` do that.

## Many files at once

A pattern in quotes changes many files, all of them or none:

<!-- not run: needs a workspace with several packages -->
```sh
confq set '*/Cargo.toml' package.version 1.5.0
```

If a package takes its version from the workspace (`version.workspace = true`), confq stops there and writes nothing.
`--without package.version.workspace` leaves these packages out.

A folder still means only its YAML files, so name TOML files or a pattern that ends with `.toml`. With a line such as `Cargo.toml:10`, a line
`[name]` or `[[name]]` means this one table. The whole list of `[[bin]]` is only `bin`.

A key with a point needs quotes in a path, and both kinds work, as in `target.'cfg(unix)'.dependencies.libc` or `tool."setuptools.dynamic"`.
`--create --where package` adds a new key in every file that has `[package]`, and leaves the `Cargo.toml` of the workspace alone.

## Compare two versions

[`confq diff`](diff.md) compares the values and not the lines. Another order, other quotes or `0xFF` for `255` is no difference:

<!-- file: old/Cargo.toml -->
```toml
[dependencies]
serde = { version = "1", features = ["derive"] }

[package]
version = "1.4.0"
name = "shop"
```

```console
$ confq diff old/Cargo.toml Cargo.toml
~ dependencies.serde.version: "1" -> "1.0"
+ bin: [{ name = "server" }, { name = "worker" }]
```

In `git diff` it works [as for YAML](diff.md#in-git-diff), with the line `*.toml diff=confq`.

## Who changed a version

[`confq log`](log.md) lists the commits that changed a value, here in the history of a small library. A commit that only sorted the file or
wrote a table in another way is not in the list:

<!-- run
commit() { GIT_AUTHOR_NAME=$1 GIT_COMMITTER_NAME=$1 GIT_AUTHOR_EMAIL=$1@example.org GIT_COMMITTER_EMAIL=$1@example.org GIT_AUTHOR_DATE="$2 10:00:00 +0000" GIT_COMMITTER_DATE="$2 10:00:00 +0000" git commit -q -m "$3"; }
mkdir library && cd library && git init -q
printf '[package]\nname = "library"\n\n[dependencies]\nrand = "0.8"\nserde = "1.0"\n' > Cargo.toml
git add -A && commit Ada 2026-01-12 "a library"
printf '[package]\nname = "library"\n\n[dependencies]\nrand = "0.9"\nserde = "1.0"\n' > Cargo.toml
git add -A && commit Sam 2026-02-03 "new random numbers"
printf '[dependencies]\nserde = "1.0"\nrand = "0.9"\n\n[package]\nname = "library"\n' > Cargo.toml
git add -A && commit Sam 2026-03-20 "sort"
cd ..
-->
```console
$ confq log library/Cargo.toml dependencies.rand
2026-02-03  677eadf5  Sam  changed  "0.8" -> "0.9"  new random numbers
2026-01-12  a2a5a5df  Ada  added    "0.8"           a library
```

If the file was YAML before and got its new name when it became TOML, the list goes on with the YAML file.

## In a script

The modules for [Python](python.md#a-toml-file) and [JavaScript](javascript.md#a-toml-file) change TOML files in the same way.

## What is different from YAML

- A text always has quotes in TOML. `set` keeps the kind of quotes that is there. A value that is no valid TOML, such as `1.5.0` for a new
  key, is written as a text. `1.5` for a new key becomes a number, and a note says so. `--text` makes a text of it.
- A version is a text, also without `--text`, because Cargo and the tools of Python take no number there. This counts for a new entry in a
  table such as `[dependencies]` or `[dev-dependencies]`, and for new keys such as `edition`, `rust-version` and `python_version`. The same
  counts for a number in `[env]` or `[build.environment]`, such as `NODE_VERSION`. In `.cargo/config.toml`, `true` is a text there too,
  because Cargo takes nothing else. Other programs take `true` in a table with this name.
- With `--create`, a new table looks like the ones beside it: `serde.workspace = true` below another line of this form, and otherwise
  `serde = { workspace = true }` in a table such as `[dependencies]`. Everywhere else, it gets a header such as `[profile.dev]`.
- If you type a table or a list for a text, as in `confq set Cargo.toml dependencies.serde '{ version = "1.0", features = ["derive"] }'`,
  it takes the place of the text, and a note says so. In YAML, it would stay a text. JSON with `{` does so only for a package, because
  other texts can contain JSON, and a note names `--yaml` for them.
- `--yaml` reads the value as TOML here, the language of the file, and a map or a list also as JSON or YAML.
- TOML has no null and no empty place for a table. If the last entry goes, a table in brackets stays as `{}`. A table that has neither
  brackets nor a line `[name]` of its own goes too, and a note says so if its name was not only a part of `[name.other]`.
- `delete` takes the comments directly above an entry with it, and for a whole table also the ones directly below its last line. Comments at
  the start of the file stay.
- In brackets, a comment only goes with an entry that has its lines for itself: the ones directly above it and the one at the end of its
  line. All comments stay if a bracket, another entry or the comma in front is on the same line, also if the other entry goes in the same
  call, or if its own comma is on the line of the next entry or of the closing bracket. A comment on a line of its own between a value and
  its comma always stays. The lines beside the entry only change if a comma has to go or if the closing bracket moves up.
- Parts of a table that stand side by side, such as those of `a` in `{ a.b = 1, a.c = 2 }`, count as one entry for this. So all their
  comments stay if a bracket or another entry is on one of their lines. If several entries go in one call and no comment stands between
  them, their comments also stay if something is in front of the first one on its line, or if the closing bracket is on the line of the
  last one.
- The parts of a table can stand apart, also in brackets. In `{ a.b = 1, x = 2, a.c = 3 }`, `get` with `a` shows the lines `b = 1` and
  `c = 3`, as below a header, and `delete` with `a` takes both parts and leaves `{ x = 2 }`.
- A new key of such a table `a` goes behind its last part. A new key of the table around it goes to the end too, but below the line of `x`
  if the last line would have to change for it and the line of `x` would not.
- If `set` gives such a table `a` new contents without its last key, the first new key takes the place of this key, so the comments above
  and beside it stay. In brackets, `{}` for all of `a` takes the place of its last part.
- confq reads TOML 1.1. A program that only knows 1.0 can refuse a file that confq accepts.
- `log` and `diff` write a key such as `"cfg(unix)"` with its quotes. All commands take a path with or without them.
- In `log`, an item such as `"attrs==24.1"` is known by its number, and not by the name in front of the `=` as in YAML.
- `set --tag` and `paths --depth` work as for YAML, and so does `--format json`. `get` and `paths` give the data in JSON then. A date is a
  text there, and so are `inf` and `nan`.
- [In your editor](editors.md#what-you-see), `confq lsp` shows the findings of `lint` and renames keys, if you turn it on for TOML.
- `lint` finds mistakes, versions that lose their last zero, such as `rust-version = 1.80`, very long numbers and invisible characters.

Before a file is written, the new text is read twice, by confq and by
[toml_parser](https://crates.io/crates/toml_parser), which was written by other people. Both have to find every value at the same place.

## What does not work yet

- Only `get`, `paths`, `set`, `delete`, `rename`, `sort`, `lint`, `diff` and `log` know TOML, and `lsp` in part. All other commands, such as
  `split` and `edit`, and the interactive view say so and change nothing. But `combine` takes the whole file as a text, and `merge` with
  three files joins its lines as git does, and says that it could not check them.
- Standard input (`-`) has no name, so say what it is with [`--language toml`](formats.md#standard-input). Without it, it is read as YAML,
  and only `diff` reads it like the other file.
- `Cargo.lock`, `poetry.lock` and `uv.lock` are TOML too, but confq reads only a file that ends with `.toml` as TOML.
- If the parts of a table stand apart in the file, `log --patch` shows only the first part when the whole table comes or goes.
- `set` with hundreds of paths in one call is slow, because each one is checked on its own: twice the paths take four times as long.
  `set` with `[*]` or `[**]` is quick, and so is `delete`.
- `sort` does not move whole tables such as `[dependencies.serde]` or `[[bin]]`.
- A broken file is explained with its line, but no repair is shown.

---

Next: [how to write a path](path-syntax.md)
