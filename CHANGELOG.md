# Changelog

What changed for users of ymlio, the newest version first.

## Not released yet

### Added

- A path can lead to several values: `services[*].image` is the image of every service, and `[**].image` is every image, however deep.
- `get` prints one line for each of them, and also takes a folder or a pattern in quotes: `ymlio get k8s '[**].image'` lists the images of
  all manifests. Maps and lists between them are left out, and a note counts them. `paths` does the same with the file and the line in
  front.
- `get` and `paths` have `--where PATH[=VALUE]` and `--without PATH[=VALUE]`. Without a value, they ask for the key:
  `ymlio get --path compose.yml 'services[*]' --without 'services[*].restart'` names the services without `restart`. If nothing has the
  value of a `--where`, a note names the one that was probably meant.
- `set` and `delete` change every entry that a path with `[*]` or `[**]` leads to, in one file or in a folder, and list what changed: `ymlio
  set compose.yml 'services[*].restart' always`. Either all of them change or none. Such a path is about all documents of a file.
- `delete` with such a path ends with 0 if nothing is left to delete, so a script can run it again.
- `--where` of `set` and `delete` takes a key without a value: `--where spec.replicas` means every document that has it.
- `set` and `delete` have `--without` too: with `--without 'services[*].restart'`, only the services that do not have the key yet change.
  If it has a value that is nowhere, or a `[*]` was forgotten, they stop, because it would leave out nothing. `delete` also stops if the
  key is nowhere.
- `set` says so if a new text has `\n` as two characters and the old one has several lines.
- The tab key completes the keys behind `[*]` and `[**]`, such as `services[*].image`.
- A path that is written for yq, jq or JSONPath, such as `.services[].image` or `$..image`, gets the whole command with the path for ymlio
  as a tip. For an expression such as `.services | keys`, a tip names yq.

### Changed

- `set` keeps the form of a text over several lines, such as `>`, `|` or quotes, and every line in which nothing changed. Before, a changed
  text behind `>` was written again behind `|`, and one line behind `|` moved up to its key.
- `set` and `delete` with `--where` or `--all-documents` list what changed in a file with several documents, and name the documents that do
  not have the value. Before, they did this only for a folder.
- `set FILE:LINE` and `delete FILE:LINE` say which value was on that line.
- If several documents have a path, the list of them names the line of the value in each one. Before, it named the line where the document
  starts, and `set FILE:LINE` with that line changed something else.
- `set` says so if a new key is further down in the file already, such as `entity_id` in `actions`, or if the key beside it has only one
  letter more or less at its end, such as `replicas` for `replica`.
- If the same note is about several lines of a file, it comes once and names the lines.
- `set` with `[+]` says how to go on if there is a map or a single value and not a list.
- More tips name the whole next command: for a new item in the middle of a list, for a value that comes from a merge key such as `<<: *base`,
  for parts that belong into the file behind `-o`, and in `check` for the `--at` of the split.
- `patch` names the command that shows the value if a `test` fails, and the operation `add` if `replace` finds no key.

### Fixed

- `edit` leaves no blanks and tabs in place of a document that becomes empty, because many programs refuse such a line.
- `set` stops if a merge key such as `<<: *base` would get something else than a map, because other programs cannot read such a file.
- `set` no longer takes a new `appVersion` for a typo of `apiVersion`.
- The last column of `paths` is the number of a document if another one has the same kind and name, because `--document` needs the number
  then.
- `--where` is about the file as it is before the call. Before, `set` with two pairs stopped if the first one changed the value that
  `--where` asks for.
- `delete` in a folder counts an entry only once if its path is named twice.
- `combine --into --delete` names the line of a removed folder as it is in the file. Before, it could name a line after the end of the file.
- The list of `set` in a folder has the line of the key for a map or a list, and not the first line in it. `FILE:LINE:COLUMN` with the
  column of a dash is the whole item, not its first value.
- `ymlio log` also works in a copy made with `git clone --filter=blob:none` if git is older, such as the one of Ubuntu 24.04. Before, it
  stopped with `unexpected end of file`.
- The tip for a path that several documents have names one of these documents. Before, it could name another one, and a copied command
  changed the wrong place.
- `lint` reports a mistake such as a missing quote also in a file with `{{ }}`, if its line has none. Before, it could take the file for a
  template, skip it and end with 0. A line that Helm joins to the one above with `-}}` is no finding any more.
- `lint` always reports a merge conflict that git left in a template. Before, it could miss it if another line only becomes YAML when the
  template runs.
- `combine --into --delete` names the comments that go with a document, such as a copyright line at the top of the file.
- `set` with a folder leaves out a template that it cannot read, as it does with other templates, and changes the other files. Before, one
  such file stopped everything.
- For a path below a value that a template writes, such as `resources.limits` below `{{ toYaml .Values.resources }}`, the message names this
  action. Before, it said `this is an empty value`.
- If a second entry got a dash and the first one has none, as with `trigger:` in Home Assistant, the suggested repair is the dash for the first
  one. Before, it was to remove the dash, and then a key was there twice.
- `set` says it if a `# comment` in VALUE becomes a part of the text, as with `'actions/checkout@v7 # v7'`, and names `--yaml`, which writes a
  comment. It also names a comment that is only a version, such as `# v6`, if only the value in front of it changes.
- In the interactive view, the tree on the left opens the part that you are in on the right. Before, `d` after `i` and Esc could delete an
  entry that the tree did not show.
- If the last entry of a file is deleted in the interactive view, the one above it is chosen. Before, the next key worked at the whole file.

## 1.0.3, 2026-12-23

### Fixed

- `delete` with several list items in one call removes the right ones. Before, it could remove others without a message, if the paths were
  JSON Pointers with a number of 10 or more, such as `/l/2 /l/10`, or written in two ways, such as `/l/1 'l[2]'`. Paths such as
  `'l[2]' 'l[10]'` were always right.

## 1.0.2, 2026-12-23

### Fixed

- `set` and `patch` add no key to a value that is only `{{ name }}`, and none to a template of Helm or Jinja without a value that ymlio can
  read. Before, the result was a broken template or a key that was there twice. The message names the definition that cannot be read, in
  `get`, `delete` and `edit` too.
- `set` with the text that is there already changes nothing, also if it stands behind `>` or `|-`, goes over several lines or is written like
  `"\u00e4"`.
- `set FILE:LINE` and `delete FILE:LINE` stop if the line is in another document than `--where` or `--document` says, and so do `get`,
  `edit`, `why` and `log` with `--document`. Before, they did not look at these flags.
- The line `...` at the end of a document stays if the last value above it is changed with `combine --into`, and it is no longer part of
  that value in `split` and `edit`. `set`, `delete` and `combine --into --delete` no longer refuse such a file if a comment follows `...`.
- `combine --into --delete` can remove a document above a line with `%YAML` or `%TAG`. Before, the message was about a value that starts with
  `%`.
- `combine --into --delete` keeps the comment above a `---` if the document before it goes. Before, it was lost without a note if the first
  documents went together.
- `split`, `check` and `combine --into` no longer refuse a file with a text such as `...` or `--- x` that has a comment above its key.
- `split`, `check` and `combine --into` no longer refuse a document that ends with a text below `|` if an indented comment follows its
  `...`.
- `split`, `check` and `combine --into` no longer name the flag `--document`, which they do not have, if `--at` names a place in a file with
  several documents.
- `set` and `patch` keep the blanks behind an anchor, a tag and a `|`, and also the order of the anchor and the tag.
- `set` and `patch` keep a blank line between a key and its value if nothing but a comment stands behind the key and the new value does not
  start with `|` or `>`.
- A suggested repair for the text below a `|` no longer starts with a tab, because many programs refuse that.
- `get` reads a value that is only an anchor, such as `a: &x`, as an empty value. Before, it stopped with an error.
- `patch` with `move` takes only the comments along that belong to the entry. Before, the ones at the top of the file could be there twice.
- `edit FILE ""` no longer refuses a document with a comment between `%YAML` and `---`.
- `why` and `lint` know how Ruby reads words such as `22:22`, which is another number there than for PyYAML.
- `combine` names `--extend` only if it really adds the files, and then with the whole command.
- `delete` no longer refuses an entry in brackets that has a comment on its line if the entry above it has one too.
- `delete` names a comment that goes with an entry because it stands directly below it, such as a service that is commented out.
- `combine --into --delete` names the comments that go with a part.
- `set` names the aliases that also get a new key. Before, it only named them for a value that was there.
- `set` says in a note that quotes around the new value, as in `'"hi"'`, are not part of the text. `--text` keeps them.
- `set` no longer advises `--create` for `services.*.restart`, because that adds a key with the name `*`.
- `lint` says in a note if a list is one text because no item has a space after its dash, as in `-"443:443"`, and if a space is missing
  after a colon in brackets, as in `{a:{b: 1}}`, which many programs refuse. The exit code stays 0.
- A command that ymlio prints means the same in PowerShell, also if a word in it has an apostrophe or is one such as `@home` or
  `-Dfile.encoding=UTF-8`.
- `ymlio log` shows the reason for a guess in the normal colour, because grey was hard to read.
- The view of a broken file always shows the whole possible repair, also if the mistake is on the last line of the window.

## 1.0.1, 2026-12-23

### Added

- ymlio is also on npm, PyPI and crates.io, and there are packages for Homebrew and Scoop, see
  [how to install it](docs/installation.md).
- The documentation is a [website](https://ymlio.com/docs/) with a search, and the install script is at `https://ymlio.com/install.sh`.
- The [page to try ymlio in the browser](https://ymlio.com/playground/) shows a file and one of its parts side by side. A copied link can
  carry the file.

### Changed

- The help texts say more, for example which comments `delete` takes along, and how `combine --dry-run` shows a changed comment that
  `check` leaves out.

### Fixed

- `set` with a list or a map that has a comment, such as `'- 80 # web'`, no longer adds the comment once more every time. A comment on its
  last line takes the place of the one on the last line of the old list or map, as it already did for single values.
- An action of Jinja with a text over several lines ends at the right `}}`, also if another `}}` stands in quotes after that text.
- A line with a tab in the indentation and one more mistake, such as a quote that is not closed, now gets a suggested repair.
- One tab too many after the right indentation gets the right suggestion.
- `combine --into` can put a document of only comments back again, also if it has a `...` above its line with `%YAML` or `%TAG`.
- `edit` puts a key such as `:b` in quotes if it has to stand in brackets, because many programs cannot read it there.
- A text after `|` or `>` that ends with a line of blanks gets the line break that other programs need at the end of a file. Without it,
  they read one line less.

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
