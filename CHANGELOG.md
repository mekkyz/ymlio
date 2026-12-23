# Changelog

What changed for users of ymlio, the newest version first.

## Not released yet

### Added

- A path can lead to several values: `services[*].image` is the image of every service, and `[**].image` is every image, however deep.
- `get` prints one line for each of them, and also takes a folder or a pattern in quotes: `ymlio get k8s '[**].image'` lists the images of
  all manifests. Maps and lists between them are left out, and a note counts them. `paths` does the same with the file and the line in
  front.
- `get` and `paths` have `--where PATH[=VALUE]` and `--without PATH[=VALUE]`. Without a value, they ask for the key:
  `ymlio get --path compose.yml 'services[*]' --without 'services[*].restart'` names the services without `restart`.
- `set` and `delete` change every entry that a path with `[*]` or `[**]` leads to, in one file or in a folder, and list what changed: `ymlio
  set compose.yml 'services[*].restart' always`. Either all of them change or none. Such a path is about all documents of a file.
- `delete` with such a path ends with 0 if nothing is left to delete, so a script can run it again.
- `--where` of `set` and `delete` takes a key without a value: `--where spec.replicas` means every document that has it.
- `set` and `delete` have `--without` too: with `--without 'services[*].restart'`, only the services that do not have the key yet change.
  If it has a value that is nowhere, or a `[*]` was forgotten, they stop, because it would leave out nothing.
- `set` says so if a new text has `\n` as two characters and the old one has several lines.
- The tab key completes the keys behind `[*]` and `[**]`, such as `services[*].image`.
- A path that is written for yq, jq or JSONPath, such as `.services[].image` or `$..image`, gets the whole command with the path for ymlio
  as a tip. For an expression such as `.services | keys`, a tip names yq.

### Changed

- `set` keeps the form of a text over several lines, such as `>`, `|` or quotes, and every line in which nothing changed. Before, a changed
  text behind `>` was written again behind `|`, and one line behind `|` moved up to its key.
- `set` and `delete` with `--where` or `--all-documents` list what changed in a file with several documents, and name the documents that do
  not have the value. Before, they did this only for a folder.

### Fixed

- `set` with a list or a map that has a comment, such as `'- 80 # web'`, no longer adds the comment once more every time. A comment on its
  last line takes the place of the one on the last line of the old list or map, as it already did for single values.
- An action of Jinja with a text over several lines ends at the right `}}`, also if another `}}` stands in quotes behind that text.
- A line with a tab in the indentation and one more mistake, such as a quote that is not closed, now gets a suggested repair.
- One tab too many behind the right indentation gets the right suggestion.
- `combine --into` can put a document of only comments back again, also if it has a `...` above its line with `%YAML` or `%TAG`.
- `edit` puts a key such as `:b` in quotes if it has to stand in brackets, because many programs cannot read it there.
- `edit` leaves no blanks and tabs in place of a document that becomes empty, because many programs refuse such a line.
- A text after `|` or `>` that ends with a line of blanks gets the line break that other programs need at the end of a file. Without it,
  they read one line less.
- `why` and `lint` know how Ruby reads words such as `22:22`, which is another number there than for PyYAML.
- `combine` names `--extend` only if it really adds the files, and then with the whole command.
- `delete` names a comment that goes with an entry because it stands directly below it, such as a service that is commented out.
- `combine --into --delete` names the comments that go with a part.
- `set` stops if a merge key such as `<<: *base` would get something else than a map, because other programs cannot read such a file.
- `set` no longer takes a new `appVersion` for a typo of `apiVersion`.
- `set` no longer advises `--create` for `services.*.restart`, because that adds a key with the name `*`.
- The last column of `paths` is the number of a document if another one has the same kind and name, because `--document` needs the number
  then.
- `set` names the aliases that also get a new key. Before, it only named them for a value that was there.
- `--where` is about the file as it is before the call. Before, `set` with two pairs stopped if the first one changed the value that
  `--where` asks for.
- `set FILE:LINE` and `delete FILE:LINE` stop if the document of this line does not have the value of `--where`. Before, they did not look
  at `--where`.
- `delete` in a folder counts an entry only once if its path is named twice.
- `delete` deletes a list item only once if it is named in two ways, such as `l[2]` and `/l/2`. Before, the next item was gone too. And with
  `/l/1` and `l[2]` in one call, the wrong item was deleted.
- The list of `set` in a folder has the line of the key for a map or a list, and not the first line in it. `FILE:LINE:COLUMN` with the
  column of a dash is the whole item, not its first value.

## 1.0.0, 2026-12-22

ymlio is rewritten in Rust. The calls of version 0.1 still work, see [coming from 0.1](docs/coming-from-0.1.md).

### Changed

- Values, comments, the order of the keys and large numbers stay as they are.
- All documents of a file are used, not only the first one.
- `split` and `combine` no longer overwrite a file that ymlio did not write, and `combine` stops if an entry of an older result would be
  lost. `--force` overwrites.
- `-o` is the folder or the file to write. Before, it was short for `--only`.
- A name or a key can no longer lead out of the target folder. `__IMPORT` only reads below the folder of the file, unless you use
  `--allow-outside`.
- Messages go to standard error and data to standard output. The exit code is 0 if everything is fine, 1 for a difference or a
  finding and 2 for an error.

### Added

- `split --at services` takes a map or a list inside a file apart.
- `combine DIR --into FILE` puts changed parts back, and `check` tells whether a file and its parts still match.
- `--dry-run` shows the changed lines and writes nothing.
- `ymlio FILE` opens an interactive view to look around, search and change values. `--plain` does the same line by line.
- `get`, `set`, `delete`, `edit` and `patch` read and change single values. `set` and `delete` also work on many files at once.
- `get`, `set` and `edit` also work in Helm and Jinja templates.
- `paths` lists every value with its path, and `why` explains how programs read a value.
- `log` shows who changed a value, when and why, from git.
- `diff` compares two files by meaning, also for `git diff`.
- `lint` finds traps such as `no` and `3.10`.
- `FILE:LINE` works wherever a path works.
- If a file cannot be read, every command names the cause and shows a possible repair.
- `--format json` for `split --dry-run`, `check`, `diff`, `lint` and `log`, and `lint --format sarif` for GitHub code scanning.
- Tab completion for commands, flags, files and the keys of a file.
- Programs for Linux, macOS and Windows on x86_64 and aarch64, an install script, and `.deb`, `.rpm` and `.apk` packages.
- `lint` as a GitHub Action and as a hook for pre-commit, which uses the installed ymlio.
- A [page to try ymlio in the browser](https://ymlio.com/playground/).

### Removed

- `go install` does not work for the new version, because ymlio is no longer a Go program.
