# Changelog

## 1.0.0, not released yet

ymlio is written anew, in Rust. The old calls of version 0.1 still work.

### What is different from 0.1

- Nothing is decoded and written again any more. Every value, every comment, the order of the keys and big numbers stay
  as they are. Before a file is written, the result is compared with what it should be.
- `split` does not overwrite a file with other content. `--force` does.
- `split --only a.yml b.yml` and `combine a.yml b.yml all.yml` work as before. If the output is a file that does not come
  from ymlio, `combine` stops and asks for `--force`, with `-o` too. `--dry-run` shows the changed lines before.
- Messages go to standard error and data to standard output. The exit code is 0 if everything is fine, 1 for a
  difference or a finding and 2 for an error.
- A name or a key never leads out of the target folder, and `__IMPORT` reads only below the folder of the file, unless
  `--allow-outside` is given.

### Installation

- Programs for Linux, macOS and Windows, each for x86_64 and aarch64. The Linux ones are static and start everywhere.
- A script for Linux and macOS, packages for apt, dnf, zypper and apk, Homebrew, Scoop, winget, pip, npm, cargo, a container
  image, a GitHub Action and a hook for pre-commit.
- `go install` does not work any more, because ymlio is not a Go program now. [Coming from 0.1](docs/coming-from-0.1.md) has
  the details.

### New commands

- `combine DIR --into FILE` puts changed parts back, and `check` tells whether both still fit.
- `get`, `set`, `delete`, `edit` and `patch` read and change single values. All other lines stay the same.
- `ymlio FILE` opens an interactive view: the tree on one side, the text on the other, with search, changes, undo, a look
  at the changed lines before they are saved, taking apart into files and the older values from git. Only `ymlio` lets you
  choose a file. With `--plain` the same works in questions and answers, line by line.
- `paths` lists every value with its path, and so does `ymlio FILE` in a pipe or on a build server.
- `why` explains how programs read a value, and which anchor brings it to its place.
- `log` shows the history of one value through git: who changed it, when and why. Commits that only sorted or indented are
  left out, and it goes on after a new name or a split.
- `diff` shows differences in meaning, also for git, and `lint` finds traps such as `no` and `3.10`.

### Good to know

- `FILE:LINE` and `FILE:LINE:COLUMN` work wherever a path works: `ymlio get compose.yml:14`. `get --path` prints the path.
- A key in double quotes in a path can have `\n`, `\t`, `\x1b` and `\u2028`, and messages write such a key in the same way. So
  a text from a file can never look like a line of ymlio.
- `ports.0` is the same as `ports[0]`, and `containers[name=web]` is the item with this name.
- `set` and `delete` take a folder or a pattern in quotes and change all files or none. `--where kind=Deployment` chooses
  documents.
- `set` refuses a new key that looks like a typing mistake, unless `--create` is given.
- Messages give the whole corrected command, ready to paste.
- If a file cannot be read, every command and the view name the cause and show a possible repair that was tried. It is never
  written by itself. With 50 broken files from real questions that were kept aside until the end, the best repair was at the
  right place in 42 and exactly what was meant in 29, so look at it. A text that is no YAML at all, such as a log or program
  code, gets only one sentence that says so, also from `lint`.
- `--format json` works for `diff`, `check` and `split --dry-run`.
- `lint` leaves out files and folders with `--exclude vendor,node_modules`. `{{ name }}` without quotes is a finding, and a template
  of Helm, Jinja or Ruby on Rails is named and not checked.
- `lint --format sarif` gives each finding the number by which GitHub code scanning knows a line again, so old findings do
  not come back as new ones after lines above them have changed.
- If a changed part holds an anchor, `combine --into` names the aliases outside of the parts that get the new value too.
- The tab key completes commands, flags, files and the keys of the file. A name from a file is written so that the shell never runs
  it.
- If a run is killed while it writes many files, every command says so, and the next change takes back what was half done. Only
  notes that were written on this computer by the same person count, so a repository cannot bring some along.
- A file keeps its extended attributes when it is changed.
- Messages write `/` between folders on Windows too, and patterns there can have both signs.
- `ymlio version` also names the system that the program was built for.

### A page to try it

`playground/` is a page that takes a YAML file apart in the browser and puts changed parts back. Nothing is sent anywhere. It has no
public address yet, [its page](playground/README.md) says how to build and open it.

### Tests of the Go version that were changed

The behaviour of the Go version, which was never released, is kept in 154 tests with 384 cases. It had two branches that
contradicted each other in some places, so not all of them could stay. These are different now, everything else is as it was.

| Test | What it wants now | Why this is better for people |
|---|---|---|
| `TestHelpOfEveryCommand` | Only `ymlio` in a script prints the help to standard error and ends with exit code 2, not 0 | A script that forgot its arguments notices it. At a terminal this call will open the list of files |
| `TestHelpOfEveryCommand`, `TestDocs` | The list has `patch`, `paths`, `why` and `log` too, so there are 16 pages | New commands |
| `TestLintCommand` | The message names `sarif` as a fourth format | New format |
| `TestChooseDocument` | A message starts with `error:` and not with `ymlio get:` | The same start everywhere, and it shows at once that something is wrong |
| `TestTemplates`, `TestDeleteCommand` | What helps stands on a line of its own that starts with `tip:`, not behind a comma | The mistake and the way out can be told apart, and a corrected command can be copied |
| `TestExistingFilesAreKept` | The message names `out/database.yml`, not "in the folder out: database.yml" | The name can be copied as it is |
| `TestGetCommand`, `TestCombineFailureKeepsTheOutput`, `TestDiffCommand`, `TestCheckCommand`, `TestRefusedSplitWritesNothing`, `TestIntoWrongUse`, `TestTemplates` | The line of a mistake stands behind the name, as in `broken.yml:1:`, and the cause comes at once, not after "this is not valid YAML: line 1" | It is the form of `lint` and of compilers, so editors can open it, and a possible repair stands below it |
| `TestIntoWrongUse` | A broken part is named `broken/a.yml`, not "all.yml: a.yml" | The same: this is the file to open |
| `TestGetCommand`, `TestSetRefusesAndWritesNothing` (branch with the way back) | Several documents with the same path are listed with number, kind, name and line, and `--document` is named | The list of the other branch. The old message only told to split the file |
| `TestSetRefusesAndWritesNothing` (branch with templates) | If only the last key is missing, `set` adds it | The rule of the other branch |
| `TestCombineAsksBeforeItOverwrites`, `TestWritingFollowsTheNamedLink`, `TestExamplesOfHelp` | `combine -o` asks for `--force` too, and keys such as `dev` are no proof that ymlio wrote a file. At least one value has to be the content of an input, or one key its full name | A file that somebody wrote by hand is not lost |
| `TestIntoWrongUse` | `combine -o FILE --dry-run` shows the changed lines | What overwrites a file can be tried before |
| `TestOldCalls`, `TestSplitToStandardOutput` | The key of a text without an ending is the name of the file, so `importtest` stays `importtest` | Version 0.1 did it like this, and a `Dockerfile` keeps its name |
| `TestEditorFails` | A text that was saved is kept in a file if the editor ends with an error | Nobody loses an hour of work after a crash |
| `TestLintLeavesTemplatesAlone` | `{{ x }}` without quotes is a finding | PyYAML, and so Ansible, cannot read such a file |
| `TestOldCalls` (branch with templates) | `combine` asks for `--force` before it overwrites a file that is not from ymlio | The rule of the other branch. The last input is not lost if somebody forgets the output |
| `TestCheckCommand`, `TestSplitAtPath` (branch with templates) | `check` also names files without an entry | The rule of the other branch. A new part that nobody put back is noticed |
| `TestMessagesShowHiddenCharacters` (branch with templates) | The calls of the other branch, with `EDITOR=false` | `set` can add keys now, so this test opened a real editor |
| `TestPagesShowWhatHappens` | The pages have the new outputs: `error:` and `tip:`, the number of changed lines, a note for templates that only one of the two parsers could check, the new sentence for a colon in a value, and the possible repair below a `syntax` finding, without the cause again | One can see that nothing else was changed, and the sentence says what to do, once |
