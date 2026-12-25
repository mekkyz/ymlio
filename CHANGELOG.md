# Changelog

What changed for users of confq, the newest version first.

## 1.7, not released yet

confq now also changes Terraform, `.env` and INI files, and a new text over several lines keeps them. This and more was made for
[1.6.0](#160-not-published), which was not published. An AI agent gets the instructions for confq with one command, and notes tell it about
a mistyped key and about a comment such as `do not edit`.

A script for 1.0 works with 1.7 too, with the exceptions of the versions before and [three more](docs/stability.md): a file with a name such
as `.env`, `app.ini` or `main.tf` is read as what it is, `set` does not join the lines of a new text any more, and it writes normal line
breaks for a text from a Windows file.

### Added

- If `set`, `patch`, `rename` or `move` writes a new key that Kubernetes, Compose, GitHub, GitLab, Helm, Kustomize or the schema of the file
  does not know, a note says so and [names the one that was probably meant](docs/changing-values.md#a-new-key-with-a-typing-mistake). It is
  only a note: the change, the output and the exit code are the same as without it. `--format json` has it in the field
  [`notes`](docs/programs.md#json), the modules for Python and JavaScript have it in `doc.notes`, and `confq FILE` shows it too.
- One command gives an AI agent such as Claude Code, Codex or GitHub Copilot [the instructions for confq](skills/confq/SKILL.md):
  `gh skill install mekkyz/confq confq` ([more](docs/scripts-and-agents.md#tell-an-agent-about-it)).
- [Rules for agents](docs/scripts-and-agents.md#commands-that-only-read) that allow all commands which only read, and each `--dry-run`.
- `confq mcp` lets an agent in an [app without a terminal](docs/mcp.md), such as Claude Desktop, find, check and compare values in one folder,
  and change them with `--write`. It shows a value of a `.env` file only if the agent asks for exactly this one.
- A comment such as `never less than 3` is no longer missed by a script or an AI agent that does not read the file. `get` and `paths` show
  the comments at a value [with `--comments`](docs/scripts-and-agents.md#comments-at-a-value), and `--format json` has them in the field
  [`comments`](docs/programs.md#json).
- A comment that could be an old value or a password, such as `# port: 80`, is not shown there. In `.env` and INI files, no comment is shown
  without `--comments`.
- If `set`, `delete`, `rename`, `move`, `sort` or `patch` changes something and a comment there looks like a warning, such as `do not edit`
  or `keep in sync`, a note shows it with its line. With `--format json`, each change has its comments too.

### Changed

- A new text that starts with `---`, such as a Markdown page, keeps its lines like every other text. Before, they were joined with blanks
  ([more](docs/stability.md)).
- `set` writes a text from a Windows file with normal line breaks, because bash can fail on the ones of Windows. A note says so, and `--text`
  keeps them.
- In a Terraform file, a new value for a whole list keeps one line for each item if the old one had it, and the items that stay keep their
  comments. Before, all of it was written on one line.
- The instructions for agents say when not to use confq, how to delete an item by its value, and that `git diff` shows the passwords of a
  `.env` file.
- In [Python](docs/python.md) and [JavaScript](docs/javascript.md), `confq.Config("compose.yml")` is an error that names `confq.open`. Before,
  it read the name itself as a YAML text. The error for a date says how to write one.

### Fixed

- After a line such as `A=it's` in a `.env` file, bash reads the lines below as a part of this value. If you change one of them, a note says
  so and names the line with the quote.
- If a new value has lines with `#` beside a text in quotes or after `|`, a note says that they become comments.
- A text after `|` or `>` with the rare characters U+2028, U+2029 or U+0085 can stand in a map or a list in brackets. Before, `set` stopped
  there and called it a mistake in confq.
- In Terraform files, `set` finds a key such as `(var.k)` also in the form that JSON has, `"${(var.k)}"`. Before, it wrote the key a second
  time, and `get --format json` could not read the file any more.
- `lint` finds a quote in a `.env` file that is closed only by the quote of another value, so that the names between them are lost.
- The note about a deleted package that `[features]` still names has the number that the item has after the change, as in `features.x[0]`.
- `merge` no longer asks for a look at a right result, with exit code 1, if comments stand at the top, one side deletes the first entry and
  the other side sorts the keys.
- The types of the [module for JavaScript](docs/javascript.md) promised four things that do not work. Now an editor marks them: `open` with
  an object that is no `URL`, `names.map(confq.open)`, `set` with `{ parse: true }` and a value that is no string, and `new ConfqError(text,
  { cause })`. The module itself works as before.
- `confq merge` stopped with "the result cannot be used" if a `.json` file was no real JSON before either, such as a pattern with
  `"id": @integer@`. Now it takes what git joined and says in one line that it did not check it, as in a YAML file with a mistake.
- A message about a name such as `pipeline`, which has the word "line" in it, names its line too, as in `pipeline is a number (line 4)`.
- `set` could lose the new text without a message, in all versions before. This happened if the old value had an anchor, as in `a: &x 1`,
  and the new one was a comment, then `---`, and then a text that starts with `---` or `...` itself. Only the comment was written.
- In Terraform files, `--text` and `--stdin` write a text also in place of a long one such as `<<EOT`. Before, `${HOME}` in a new script was
  left as it is, so Terraform calculated it. It is `$${HOME}` in the file now, which Terraform reads as `${HOME}`.
- A line with only blanks in a long text of Terraform stays as it is given. Before, it got the margin of the lines beside it.
- A new text with the line `EOT` in it can take the place of a long text that ends with `EOT`. It is written in quotes. Before, it was
  refused.
- An empty value in a `.env` file is written as `A=''` if a comment stands behind it. Before, it was `A= # comment`, and Docker Compose and
  Python read the comment as the value.

## 1.6.0, not published

Nobody could install this version. 1.7.0 has everything from it.

confq now also changes Terraform, `.env` and INI files, and a new text over several lines keeps them.

### Added

- `get`, `paths`, `set`, `delete`, `lint`, `diff` and `log` also work in the files of [Terraform and OpenTofu](docs/terraform.md), and in others
  with the same language, HCL (`.tf`, `.tfvars`, `.hcl` and `.nomad`). `set` also adds names and blocks there, and gives a block new contents.
- `get`, `paths`, `set`, `delete`, `rename`, `lint`, `diff` and `log` also work in [`.env` files](docs/env.md) such as `.env.local`. Only the
  value that you name changes. As such a file is full of passwords, only `get` shows a value: `paths` lists the names, and no message, no
  `--dry-run` and no JSON of a change has a value in it.
- A pattern such as `'**/.env*'` changes many `.env` files together. It leaves out files such as `.env.example`, and a note says so.
- The same commands work in [INI files](docs/ini.md) such as `app.ini`, `setup.cfg` and `.npmrc`, with paths such as `server.port`, and in
  `.conf`, `.cfg` and `.cnf` files that are INI. `set` stops where programs would read the new line in different ways. Of `.npmrc`, `.pypirc`
  and others that often have a token in them, only `get` shows a value.
- They work in `.gitconfig`, `.git/config` and [`.gitmodules`](docs/ini.md#files-of-git) too, with the names that `git config` has, such as
  `remote.origin.url`.
- The modules for Python and JavaScript read and change `.env`, INI and Terraform files too.
- In a TOML file, `set` also takes a map or a list as JSON or YAML, such as `'{"version": "1.0", "features": ["derive"]}'`, and writes it in
  the form that most files have. It gives a [whole table new contents](docs/toml.md#give-a-table-new-contents) too. What stays the same
  keeps its lines and comments, so the `data` from `get --format json` can go straight back in. A dict from
  [Python](docs/python.md#a-toml-file) and an object from [JavaScript](docs/javascript.md#a-toml-file) do the same for a whole table.
- `confq lint FILE --repair=2` writes the second possible repair, and the message has the command for each one.
- If you delete a service that is still in the `depends_on` of another one, a note says where. The same goes for jobs, networks and volumes.
- With `--format json`, each change of a Kubernetes object has its kind and name in the field [`object`](docs/programs.md), such as
  `Deployment/mail`.
- `set FILE PATH --stdin` takes the new value from a pipe or a file, so that a password is
  [not in your command](docs/env.md#a-password-that-is-not-in-your-command). It works in all kinds of files, and no message shows the value.
- `--language toml` says what comes through a pipe, as in `confq get - package.version --language toml < Cargo.toml`. It knows all formats, also
  for `<(command)` in a shell. Without it, a note names the ones that fit ([more](docs/formats.md#standard-input)).
- [One table](docs/formats.md) shows which command works in which format.
- A note says so if a script or a page becomes a map or a list only because of a line such as `echo: x` or `- one`, and that `--text` keeps
  it a text.
- `set`, `delete` and all other changes have a note if the comment at the top of a file says that it is generated or must not be edited.
- If you type `--json` or `-o json`, as for many other programs, the tip has the command with `--format json`.
- If a patch in one line has a real line break in a text, a note says that YAML makes a blank of it. `echo` does this in some shells.

### Changed

- A new text over several lines keeps them: `confq set ci.yml 'jobs.test.steps[0].run' $'npm ci\nnpm test'` writes them after `|`. Before,
  they were joined to `npm ci npm test`, and lines with `#` at the top were gone from the text. The same goes for a new text in place of a
  number, and for JSON ([more](docs/stability.md)).
- A line such as `PORT=80` that gets another value is counted as changed and no longer as one line added and one removed.
- An empty `.env` file, or one with only comments, gets `PORT=80` from `set`. Before, it was `PORT: 80`, as in YAML
  ([more](docs/stability.md)).
- A list of JSON in place of a list in TOML keeps the lines of the items that stay. Before, all of it was written on one line, and its
  comments were gone.
- [Python](docs/python.md#a-toml-file) and [JavaScript](docs/javascript.md#a-toml-file) write a list, a dict or an object into a TOML file
  as `set` writes JSON: the items that stay keep their lines, and a new table is `[tool.black]`. Before, a list lost its lines and comments,
  and the table was `black = { ... }` below `[tool]`.
- `combine -o settings.toml` has a note that the file becomes YAML, and so for each name that stands for another language. `--extend` says
  what the file is if nothing can be added to it.
- For TOML files, `set` names a new key as in YAML, and `lint` names the pattern that finds them in a folder.
- For a mistyped file name, the tip now also knows TOML files, and `tsconfig.jsn` leads to `tsconfig.json` and not to `tsconfig.yml`.

### Fixed

- `set` leaves a space between an anchor and new brackets, as in `{k: &w {x: 1}}`. Without it, PyYAML refuses the file.

## 1.5.0, 2026-12-25

**ymlio is now called confq.** The command `ymlio` stays in every 1.x and gives the same answers, and each package brings both commands.
[Coming from ymlio](docs/coming-from-ymlio.md) says what stays, what is new and how to update.

**Change one line in a workflow for GitHub**: `uses: mekkyz/ymlio@v1.3.0` does not work any more, because GitHub does not lead an action to a
new name. Write `mekkyz/confq` in place of `mekkyz/ymlio`, and the older versions work there too.

Version 1.4.0 was not published, so its part below is new too: [`confq validate`](docs/commands/confq-validate.md) finds keys that a program
does not know, [`confq lsp`](docs/editors.md) shows mistakes in your editor, and confq changes
[the YAML at the top of a Markdown file](docs/markdown.md).

The most important changes:

- `confq merge` solves git conflicts in JSON files such as `package.json`, `tsconfig.json` and the settings of VS Code. It joins the entries,
  puts the commas where they belong and keeps the comments. `confq merge --install --json` lets git do it in every merge
  ([more](docs/merge.md#json-files)).
- `get`, `paths`, `set`, `delete`, `rename`, `sort`, `lint`, `diff` and `log` also work in [TOML files](docs/toml.md) such as `Cargo.toml`,
  with the same paths. The other commands, such as `split` and `merge`, [do not know TOML yet](docs/toml.md#what-does-not-work-yet).
- In an editor, `confq lsp` offers the keys and values that fit at the cursor, in objects of Kubernetes and in the files of Compose, GitHub,
  GitLab, Helm and Kustomize, also while the file has a mistake. If you ask about a key, it says what the key is for
  ([more](docs/editors.md#keys-and-values-while-you-type)). Names from the file itself are offered too, such as the other jobs behind
  `needs`.
- `import confq` changes a YAML file [from a Python script](docs/python.md) and keeps everything else, also the comments. The module comes
  with `pip install confq-cli` and needs Python 3.8 or newer. It is new, so [it can still change with every update](docs/stability.md).
- `require("@confq/cli")` or `import` does the same [from JavaScript](docs/javascript.md). The module comes with `npm install @confq/cli`,
  has types for TypeScript and needs Node 18 or newer. It is new too.
- Both also read and change [TOML files](docs/toml.md) such as `pyproject.toml`, and JSON with comments such as `tsconfig.json`, with the
  same calls. In a Markdown file, only the YAML at the top is read and changed.

A script for 1.0 works with 1.5 too, with the exceptions of the versions before and [two more](docs/stability.md): a file with a
name that ends with `.toml` is read as TOML, and `lint` can end with 0 if a comment allows a finding in a text over several lines.

### Added

- In the modules for Python and JavaScript, an error has the line and a `code` such as `missing` or `other-type`, which stays also when a
  message changes.
- There, a path can also be a list of keys, such as `["services", name, "image"]`, for a key in a variable or with a dot.
- `doc.update(path, {...})` in Python and `doc.assign(path, {...})` in JavaScript give several keys of a map their values at once. What is
  the same stays as it is written.
- `diff` compares [TOML files](docs/toml.md#compare-two-versions) by meaning, also in `git diff`, and `log` shows
  [who changed a value](docs/toml.md#who-changed-a-version) in one, also if the file was YAML before.
- `sort` puts the keys of a table in a TOML file in order, as in `confq sort Cargo.toml dependencies`, with their comments. A blank line ends
  a part, and each part is sorted on its own.
- `rename` changes a key in TOML files, and a table in all its headers. `set --tag`, `paths --depth` and `--format json` work there too.
- For TOML, `get` and `paths` print JSON too, `set` writes a version for Cargo or Python as a text, and a path can have the quotes of the
  file, as in `target.'cfg(unix)'.dependencies.libc`.
- In a `pyproject.toml`, `'project.dependencies[name=click]'` is the item about this package, such as `"click>=8.1"`. The first feature of a
  package in a `Cargo.toml` makes a table of its version, and a new package goes to its place if the others are in order
  ([more](docs/toml.md#packages-of-rust-and-python)). One command can raise the versions of a whole workspace, and a `=` stays in front.
- In an editor, `confq lsp` also shows the findings of `lint` in TOML files and renames keys there.
- `confq merge` also takes both changes if one side only [sorted or moved the keys of a map](docs/merge.md#if-one-side-sorted-the-keys), in
  YAML and JSON. The result has the order of this side, and the line says so.
- The same goes for a side that changed all line breaks, the last one or the byte order mark.
- In the middle of a git conflict, `confq merge FILE` takes both changes, or names the places that both sides changed in different ways.
  `--ours PATH` and `--theirs PATH` choose a side for each of them [in one call](docs/merge.md#in-the-middle-of-a-conflict), and all other
  changes stay. `--format json` gives the places [to a script or an AI agent](docs/programs.md#open-places-of-a-merge).
- If a YAML or JSON file still has the marks of a conflict, the message names this command.
- The interactive view opens the YAML at the top of a Markdown file. In other files, `d` deletes a whole document too, and `p` takes a JSON
  file apart into `.json` files, with its comments.
- `check`, `diff` and `log` have the flag `--no-values`. It shows only the paths of the differences, for the public log of a build server,
  because a value could be a password. In JSON, only the values are missing.
- `confq validate` finds a name that is nowhere in the file, where the program refuses it (`unknown-name`): a job in `needs`, a service,
  network, volume or secret of Compose, a volume of a pod, and a selector that does not fit the labels.
- `confq validate` and `confq lsp` also know the pipelines of GitLab (`.gitlab-ci.yml`, `*.gitlab-ci.yml` and the files in `.gitlab/ci`), the
  `Chart.yaml` of Helm, the `kustomization.yaml` of Kustomize and the `.github/dependabot.yml` of GitHub. In a `.gitlab-ci.yml` without
  `include`, they also find a stage or a job that is nowhere in the file.
- If a finding of `validate` asks "Did you mean replicas?", your editor offers to write it, also for names such as the ones in `needs` and
  `depends_on`. It also offers a comment that allows the finding, as for the ones of `lint`.
- Your editor offers to add a key that is missing, such as `runs-on`, with the default that a schema names for it. It also offers to move a
  key with too many or too few spaces to the map that it belongs to.
- With `--format json`, each finding of `lint` and `validate` has its path, the name that was probably meant, the keys that are missing, and
  the command that repairs it with what it changes: `document`, `path`, `meant`, `missing`, `changes` and `command`
  ([more](docs/programs.md#json)).
- A comment such as `# confq: ignore invisible-character` beside `|` or above a text over several lines counts for the whole text. Your editor
  offers it there, and `// confq: ignore lost-zero` in JSON with comments.
- If you add a folder to a window of your editor, a schema in it is read at once, and no longer after the next start.
- `confq validate` finds an object of Kubernetes without a name, which the schemas of Kubernetes do not say. A Pod or a Job that is alone in
  its file can have none, because programs such as Jenkins start one from a file.
- From Neovim 0.12 on, two lines in `init.lua` are enough for `confq lsp`, because the settings are in this repository now
  ([more](docs/editors.md#neovim)).

### Changed

- `confq merge` leaves `package-lock.json`, `npm-shrinkwrap.json` and `packages.lock.json` to git, because npm and NuGet write them.
- `confq merge --uninstall` also takes back what `--json` has set.
- `set` and `delete` change many entries of a list in brackets quickly, such as in JSON through a pipe. With 4,000 entries, a path with `[*]`
  takes less than a second, and it took more than a minute.
- No message about a broken file shows a value any more, because it could be a password. This is so in all commands, in the reports of `lint`
  for GitHub, GitLab and other programs, and in the editor. You see the line, the key and the change, as in `password: "...`.
- `lint` no longer repeats a number such as `0123`, a color or the name of an alias with a digit or a sign in it. A word such as `no`, a version
  such as `3.10` and a time or a port such as `22:22` are still in the message.

### Fixed

- After many changes at once in a large file, such as a macro, your editor gets the findings sooner, because `confq lsp` only reads the
  newest text then. With 100 changes in a file of 5 MB, it takes 0.7 seconds in place of 2.6.
- If a file is empty, `get` and the other commands say so. Before, it was "there is no document 1", with a tip that did not help.
- `merge` leaves a file with more than 100 levels to git at once. On Windows, a file with some thousand levels stopped the program.
- In a large file with an unfinished line, your editor gets the findings sooner. `lint` ends sooner too: at 5 MB after 0.2 seconds in place
  of 0.6.
- If git joined the lines of a JSON file with comments, `confq merge` looks at every entry. Before, it called some right results wrong, and it
  did not always see that a deleted entry came back.

## 1.4.0, not published

Nobody could install this version. 1.5.0 has everything from it.

The most important changes:

- `confq validate` finds keys and values that a program does not know, such as `replcias` in a Deployment. It has the schemas of Kubernetes,
  Compose and GitHub inside and never goes online. `--schema` takes a JSON Schema or a CustomResourceDefinition for other files
  ([more](docs/commands/confq-validate.md)).
- `confq lsp` shows the findings of `lint` and `validate` [in your editor](docs/editors.md) while you type, and offers the possible repairs
  there.
- `get`, `paths`, `why`, `set`, `delete`, `rename`, `move`, `sort`, `patch`, `edit`, `lint` and `diff` work with
  [the YAML at the top of a Markdown file](docs/markdown.md), such as a page of Hugo or a `SKILL.md`. A change there leaves every byte below
  it as it is.
- `lint` has notes about [templates of Helm and Jinja](docs/lint.md#templates). They name the first line that is probably a mistake, such as a
  missing colon, a tab or one space too few, values that programs read differently, such as `no` or `1.10` without quotes, and a key that is
  twice in one map. The exit code stays 0, and no note shows a value.
- `lint` and `validate` write the Code Quality report of GitLab with `--format gitlab`, so a merge request shows what is new.
  [A new page](docs/gitlab.md) has jobs that check, change an image version and merge.

A script for 1.0 works with 1.4 too, with the exceptions of 1.1, 1.2 and 1.3 and [three more](docs/stability.md): what `paths` shows for some
names in a template, the exit code of `lint` for most Markdown files, and the comment `# ymlio: ignore unknown-key`.

### Added

- If you ask your editor about a value, `confq lsp` shows what `confq why` says. With the cursor on a key, the editor can rename it. The page
  has the settings for six editors.
- A pattern such as `'content/**/*.md'` finds Markdown files for all commands that take a folder, but not for `validate`. A file without YAML
  at the top is left out, and a note names it. With `--format json` it is in `skipped`, with `no-yaml` as the reason.
- If all of a Markdown file can be read as YAML, a call that worked before does the same as before. A note says if it changes the text of the
  page.
- With `--format github`, the notes about templates are shown at the lines of a pull request. JSON and SARIF have the same output as before.
- A second container image, `ghcr.io/mekkyz/confq:alpine`, has a shell, because a job of GitLab runs inside of its image.
- For [pre-commit](docs/github-actions.md#before-a-commit), there is the hook `confq-check` too.
- Every package and both container images have the file `THIRD-PARTY-LICENSES`, with the owners and licences of the crates inside the program.

### Changed

- `lint` checks only the YAML at the top of a Markdown file, and `--repair` never changes the text below. Before, it ended with 1 for most
  pages, because their text is no YAML. A page that can be read as a whole is checked as before.
- For a Markdown file, `split`, `check`, `combine --into`, `log` and the interactive view say that they cannot read only the YAML at the
  top. Before, they showed a mistake in the text of the page.
- A comment such as `# ymlio: ignore unknown-key`, with a rule of `validate`, no longer stops `lint`.
- The hook `confq-lint` for pre-commit installs confq itself. Before, it took the one on the computer, and `language: system` still does that.
- A note of `confq get` says if the printed text is not quite the one in the file: `get FILE ''` leaves out the comments at the top and at the
  end, and the value of an alias is written out.
- If a folder also has JSON files, a note of `get` and `paths` counts them and shows the pattern that finds them. It says nothing about
  `package.json`, `package-lock.json` and files in folders such as `node_modules` and `.vscode`.
- If a pattern such as `'*.yaml'` finds no file, the tip has the pattern that also looks into the folders below.
- More errors say what to do next, such as a wrong operation in a patch, a key that is there already, `sort --by` with a key that some items
  do not have, and a line that is not in the document of `--document`.

### Fixed

- `set` says so if it leaves out the `---` in front of a value such as `'--- x'`. YAML reads it as the start of a document, and `--text`
  keeps it.
- The possible repair for a text such as `msg: Error: not found` only changes the lines that are wrong. It also put quotes around correct maps
  such as `{cpu: 1}`, and so turned them into texts, and it changed lines in a script below a `|`.
- If the colon is missing in the first line of a file, as in `apiVersion v2`, the first possible repair writes it. Before, it removed the line.
- If a file is broken, the message shows no line that could be a password: one with a word such as `password`, `token` or `secret` in it, in the
  line above or in a key around it. Before, the possible repair showed the whole line.
- After `rename`, the note about the old name only names keys, and places where a name belongs, such as `depends_on`. Before, it also named
  any value with the same text, and so it could tell what a password is.
- `lint` writes a file name with a line break in it on one line in its messages. Before, such a name could start a command in GitHub Actions.
- A name such as `{{ block_size }}` or `{{ end_date }}` is no longer taken for the start or the end of a block in a template. `paths` shows it
  as the value now, and no longer an empty one.
- In a template, the message about too many spaces names the right line of the value above if it is in an `else`.
- `sort` and `set` say their notes with `--format json` too if nothing changes, such as that a comment parts a map and each part is sorted on
  its own.

## 1.3.0, 2026-12-25

The most important changes:

- [JSON files](docs/json.md) work like YAML files, also with `//`, `/* */` and a comma behind the last entry, as in `tsconfig.json`. A
  comment stays, or goes with its entry. In a `.jsonl` or `.ndjson` file, each line is a document.
- `ymlio rename` gives [a key another name](docs/changing-values.md#rename-a-key), `ymlio move` moves an entry to another map, and
  `ymlio sort` sorts the keys of a map or the items of a list. Each entry keeps its lines and its comments.
- `set`, `delete`, `patch` and the three new commands can print [what they changed](docs/programs.md#json) as JSON with `--format json`, with
  the path, the change and the lines. After an error, these and `get` and `paths` print the message, the tips and, if ymlio knows it, your
  command corrected. [One page](docs/scripts-and-agents.md) shows what a script or an AI agent needs most.
- `set --tag` gives [many images the same new tag](docs/image-versions.md#a-release-with-many-images), and each keeps its name:
  `ymlio set k8s '[**].image' 'ghcr.io/shop/*:2.1' --tag`.

A script for 1.0 works with 1.3 too, with the exceptions of 1.1 and 1.2 and [some more](docs/stability.md), nearly all of them for JSON files.

### Added

- [SKILL.md](skills/confq/SKILL.md) has the usual commands for AI agents, in the open form that many of them read.
  [How to use it](docs/scripts-and-agents.md#tell-an-agent-about-it)
- `delete` with `--document` and `--whole` removes [a whole document](docs/documents.md#delete-an-object) and the comments in it, as in
  `ymlio delete k8s.yml --document Service/web --whole`.
- `ymlio delete FILE:LINE` also takes one of two equal keys, which every command refused before. A note says so if it is the last one, which
  most programs read. The message about two equal keys names the command.
- `rename`, `move` and `sort` take a folder, `[*]`, `--where` and `--without` as `set` does. For `move`, a `[*]` in the new path is the same
  entry as in the old one: `ymlio move compose.yml 'services[*].labels' 'services[*].deploy.labels'`. `rename` names other places with the
  old name in a note, such as in `depends_on`. `sort --by KEY` sorts a list of maps, and `--values` a list of single values.
- `split`, `check` and `combine --into` have the flag `--json`. The parts of a JSON file are `.json` files then, with the comments of their
  entries. [One file for each key](docs/json.md#one-file-for-each-key) shows the way there and back.
- `lint` has the new rule [list-in-text](docs/lint.md#list-in-text). It finds an item with a dash that is too far to the right, because
  programs read it as a part of the text above it.
- `lint` knows JSON: a missing comma, quote or bracket with a repair, text without quotes, and the new rules `extra-comma` and
  `comment-in-json`, the second one only for files such as `package.json`.
- `ymlio lint FILE --repair` writes the possible repair of a broken file that `lint` shows. Look at it then, because it is a guess. In a file
  with a merge conflict, it changes nothing.
- A pattern such as `'packages/**/package.json'` finds JSON files, for all commands that take a folder. A folder still means its `.yml` and
  `.yaml` files.
- Simple JSON5 is read. If something in a `.json5` file cannot be read for certain, ymlio stops before it writes.
- `paths --depth 2` is [an outline of a large file](docs/scripts-and-agents.md): it opens two steps and shows how many entries are below.
- If a value is not the one of `--where` or of a `test` in a patch, the error as JSON has the code `other-value`, and the message says it too.

### Changed

- If one `set` gives an anchor such as `&app` and its alias `*app` the same new value, the alias stays. Before, the value was written there
  too.
- `set` and `delete` with a star are quick in long lists and in JSON files with many entries. In a `package-lock.json` with 49,669 lines,
  `set '[**].version'` takes less than a second, and took more than two minutes before.
- `ymlio merge` no longer stops at two new mounts, parameters or tolerations with the same name if a `mountPath`, `devicePath`, `in`, `effect`
  or `operator` tells them apart.
- If `set` looks for the old value and the new one is there already, as in `ymlio set k8s spec.replicas 3 --where spec.replicas=1` the second
  time, the error says so. The exit code is still 2.
- The interactive view marks YAML in a `.json` file as `lint` does, and names a number that JSON does not have, such as `007`. A comma behind
  a new entry is no part of its value there.
- In a file with a mistake, the view no longer reports equal keys below it, because they can be in two maps. It offers quotes only where
  they help.
- `ymlio --help` says how to change a folder, one of several documents, or a new item, and `ymlio FILE --help` shows this page too.
- If only the key of a line is different, the messages and the preview count it as one changed line, and not as one removed and one added.
- If `delete` or `combine` takes away a line that is switched off, such as `# password: x`, the note shows only `# password: ...`.

### Fixed

- `set` for the first key in a `.json` file with `{}` wrote `a: 1`, and values such as `0x1F` and `&x 1` as they are. No JSON program can
  read that.
- In a template of JSON such as `a.json.j2`, `set` writes a new entry as JSON, so `"d": "y"` and not `d: y`. A change that would hit a comment
  with `//` there stops.
- `delete` in JSON with comments that has a name such as `x.yml` could switch on an entry that was in a comment. Now it stops.
- An alias as a key, such as `*x : 1`, has the name behind it. Before, `set` did not find this key and added a second one.
- `edit` in a JSON file took entries that were pasted without their brackets, such as `"a": 1,` and `"b": 2` on two lines, as YAML and wrote
  the text `"1,"`. Now it says what is missing. If only a comment is left of the first of several documents, it says that too.
- The interactive view could show a command that deletes other items, such as `ymlio delete l.yml 'l[0]' 'l[0]'` for the first two of a
  list. Now there is one command for each if a single one would not write the same file.
- In the view, a wide letter such as a Chinese one at the edge hid the `…` of a line that does not fit.
- In a file with several documents, the command that the view shows for an entry names the document. Before, `ymlio get` refused it.
- `delete` left a line with only spaces between the brackets if it took the last entry of a map or a list in a JSON file.
- `set` and `patch` refused to add an entry in `{ }` with a comment behind it if the closing bracket was on the line of the last value.
  `delete` refused an entry whose comma stood below a comment. Both work now, in YAML too.
- `lint` no longer reports numbers such as `1e5` in JSON, which only programs with YAML 1.1 read differently.
- If a change of a file of another user in a folder such as `/tmp` is refused, no copy of the file is left behind.
- If git stops without a word, the message has its exit code.
- After more than about 500 changes in one file, the messages count only the lines that changed. Before, they could count nearly every line,
  and `-n` showed the other ones as removed and added.
- If a path is in none of several documents, the message is about the document that comes closest, and the tip has a whole command.
- `get compose.yml` without a path has a tip with `ymlio paths compose.yml`, and `blame`, `history` and `insert` name the command that does it.
- The corrected command in a tip never has another name of the command or another value, as after `ymlio delete a.yml delete`. If the wrong
  word is there twice, the tip shows only the right word.
- There is a tip for `services[image=postgres:17]` if `services` is a map, for `[-1]`, and for a key in brackets with a `/`. The one for a
  path of jq with a question mark, such as `.. | .image?`, has the right path.
- Without `--tag`, `set` says in a note that the `*` of `ghcr.io/shop/*:2.0` is written into the image as it is.
- After a `set` with several pairs, the note about aliases names only those that are still there. No note says any more that a document
  without one of the values stays as it is, because another pair can change it.
- The corrected command in a tip has the correction in all paths of a `set` or `delete`, and there is one for a new item such as `prots[+]`.
- For `--document` with a folder, and for a patch that is written in place of its file, there is a tip with the whole command.

## 1.2.0, 2026-12-25

The most important changes:

- `ymlio merge` joins two changed versions of a file by their entries where git has a conflict, and `ymlio merge --install` lets git use it
  ([more](docs/merge.md)).
- `get` and `paths` can print [JSON](docs/programs.md#json) with `--format json`: a list with the file, the document, the path, the line, the
  type, the text and the data of each value.
- `lint` finds two merge keys (`<<`) in one map, with the rule `duplicate-key`, and shows how to write them as one. Docker Compose refuses
  such a file, and PyYAML 6.0.5 loses the keys of the first one without a word.

A script for 1.0 works with 1.2 too, with the [exceptions](docs/stability.md) of 1.1 and three small new ones.

### Added

- `delete` and `patch` say in a note if a key is still there because a merge key such as `<<: *base` brings it from another map.
- Three new pages show how to do [what `kustomize edit set image` does](docs/kustomize-edit.md) in all overlays at once, how to
  [get lost comments back](docs/lost-comments.md) from git, and what [ymlio, yamllint and ryl](docs/yamllint-and-ryl.md) are for.

### Changed

- In [KYAML](docs/changing-values.md#in-kyaml), `set` and `patch` write a new text in double quotes and each entry of a new map or list on
  its own line, as `kubectl` does, and so does `combine --into` for a new part. Before, a new `tier: "front",` became `tier: front,`. A word
  such as `no` or `1.10` stays as you type it.
- For a file with the marks of a git conflict, `get`, `set` and the others name the command that can take both changes, and `lint` no longer
  advises to keep only one version.
- `paths` is quick for a large file on one line too, as JSON often is. Before, 40,000 values took several seconds.

### Fixed

- If you type a value with quotes for a JSON file, `set` writes it as JSON, also for single quotes, as in `ymlio set a.json port "'8080'"`,
  and for an escape that only YAML has, such as `"\x41"`. Before, the file was no JSON any more.
- `why` says that some programs do not know the merge key `<<`. For a value that comes through `<<: *base`, it said "every program", but
  js-yaml 5 and the npm package `yaml` only know it with an option. If a map has two `<<`, `why` says that programs disagree.
- `set` and `patch` name each map that loses a key because a new one hides it. After `<<: [*a, *b]`, a new `d` in `a` hides the `d` of `b`.
  If a map with an anchor takes in the changed one, as in `a: &a {<<: *x}`, the note names the lines with `*a` too.
- With several changes in one call, the lines in notes and errors of `set`, `delete` and `patch` are the ones of the file before the call,
  and the list after `set` has the lines of the new file. Before, they could be lines of a text between two changes, or after the first half
  of a `move` in a patch.
- With a pattern such as `f/**/*.yml`, the files in a folder with a name such as `x.yml` are found once. Before, `get` and `paths` showed them
  twice, and `set` and `delete` stopped.
- `paths` with a folder shows both values of a key that is there twice in one map. Before, only the first one was there.
- `set` and `patch` name the comments that go with an old map or list if another value takes its place. `patch` also says if a key `<<`
  inside of a new value gets quotes and takes in nothing.
- The tips of `set` and `delete` also correct a wrong key in `--where`, such as `services.wbe.restart=always`, also if the path has a `[*]`.
  The one for a new item in the middle of a list names the document that `--where` chooses.
- The hook for pre-commit on [the page about GitHub Actions](docs/github-actions.md#before-a-commit) also stops a commit that only deletes
  a part of a split file. pre-commit gets ymlio from PyPI now, so nobody has to install it first.

## 1.1.2, 2026-12-24

### Fixed

- In JSON with comments, such as a `tsconfig.json`, `set`, `patch`, `delete` and `combine --into` stop before a change that would damage the
  file. Before, a new value could end up in a comment with `//`, or beside the old one, and the exit code was 0.

## 1.1.1, 2026-12-24

### Fixed

- A comment below a deleted value such as `restart: always` goes with it if it stands further to the right. `delete`, `patch` and
  `combine --into --delete` now say so in a note.
- Without `--yaml` or `--text`, `set` says in a note if `{{ name }}` or `null` takes the place of a whole map or list. With another single
  value, it stops as before.
- If the path ends with a new key `<<`, `set` and `patch` say in a note that it gets quotes and takes in nothing, and how to write a merge
  key.
- `patch` and `set` name a map or list that contains itself after the change, such as `d: &d {b: *d}`, because many programs cannot read that.

## 1.1.0, 2026-12-24

The most important changes:

- One path can lead to many values. `ymlio get k8s '[**].image'` lists every image in a folder, however deep, and `services[*].image` is the
  image of every service. `get`, `paths`, `set` and `delete` take such a path, for a file, a folder or a pattern in quotes.
- `--where` and `--without` choose by a key or a value. `ymlio set compose.yml 'services[*].restart' always --without 'services[*].restart'`
  changes only the services without `restart`, and `ymlio get --path compose.yml 'services[*]' --without 'services[*].restart'` names them.
- `set` keeps the form of a text over several lines, such as `>`, `|` or quotes, and every line in it that stays the same, unless most of
  the text is new.
- Three mistakes are repaired that could lead you to the wrong place: in a tip, in `lint` and in the interactive view. They are the first
  ones below "Fixed".

A script for 1.0 works with 1.1 too, with [five small exceptions](docs/stability.md).

### Added

- `set` and `delete` list every place that a path with `[*]` or `[**]` changes. Either all of them change or none. With such a
  path, `delete` ends with 0 if nothing is left to delete, so a script can run it again, unless a key that is left looks like the deleted
  one, such as `https_proxy` for `http_proxy`, or comes from a merge key.
- `paths` with a folder names the file and the line of each value.
- For `--where` and `--without`, a key with `null` or nothing behind it counts as there. A note says how many of these a `--without` leaves
  out. With `get` and `paths`, another note counts the entries that fit, but do not have the path.
- The tab key completes the keys behind `[*]` and `[**]`.
- A path that is written for yq, jq or JSONPath, such as `.services[].image` or `$..image`, gets a tip with the right command.

### Changed

- `set` tells you if a new key looks like the one beside it, such as `replica` next to `replicas`, or if a new key at the top level is
  inside of another key already. It also does so if a `# comment` becomes a part of the text, if `\n` stays two characters in place of a
  text with line breaks, and if an old version such as `# v6` stays behind the new value.
- With `--where` or `--all-documents`, `set` and `delete` list what changed in a file with several documents too, and for `FILE:LINE` they
  say which value it was. After a change, the list has the line and the path and no value any more, because that could be a password in a
  public log. `-n` still shows it.
- If a `--where` or an item such as `users[role=x]` finds nothing, the message shows values of the file only for the keys `kind`, `name` and
  `id`, because any other could be a password. For another key in a `--where`, it usually names the command that shows them. A template
  action is shown without the texts in it, such as the one of `default "..."`. For a line with too many spaces, `lint` names the line of the
  value above and not the value.
- If several documents have a path, the list of them has the line of each value. Before, it was the line where the document starts, as it
  still is in `patch`.
- More tips name the whole next command, so you can copy it. For a new item in the middle of a list, it has your value and your
  `--document`. For a value from a merge key such as `<<: *base`, it opens the right place in your editor. If the same typo is in the path
  and in `--where`, the tip corrects both. The same note about several lines comes only once.

### Fixed

- The tip for a path that several documents have names one of these documents. Before, it could name another one, and a copied command
  changed the wrong place.
- `lint` reports a merge conflict in a template of Helm or Jinja too. In a file with `{{ }}`, it reports a missing quote above the first
  line that only becomes YAML when the template runs, such as `{{- if }}`. Before, it could take such a file for a template, skip it and end
  with 0. A line that Helm joins to the one above with `-}}` is no finding any more.
- In the interactive view, `d` only deletes what the tree on the left shows. Before, it could be a hidden entry after `i` and Esc. If the
  last key at the top level of a file is deleted, the key above it is chosen now.
- `set` with a folder leaves out a template that it cannot read, and changes the other files. Before, one such file stopped everything.
- `set` puts a value such as `{{ name }}` for Ansible in quotes. Before, it did so only in place of a text, and many programs could not read
  the file. `--yaml` leaves the quotes out. A value for Helm, such as `{{ .Values.image }}`, still gets them only in place of a text.
- `set` stops if a merge key such as `<<: *base` would get something else than a map, because other programs cannot read such a file.
- `--where` is about the file before the call, also if `set` gets several pairs. Before, `set` stopped if the first pair changed the value
  that `--where` asks for, or it left out a document without a word. A new `appVersion` is no typo of `apiVersion` any more.
- `FILE:LINE` takes a value such as `{{ name }}` without quotes as one value. Before, the message was that the line has two.
- In a file that starts with a byte order mark, as some Windows editors write it, a place with a column on line 1 leads to the value that
  `get --path` printed it for. Before, it could be the one next to it.
- `combine --into --delete` names a comment at the top of the file, such as a copyright line, and one at the end of a document, if they go
  with it. It also names the right line of a removed folder.
- The lists of `set` and `delete` in a folder and of `paths` name some places in another way, see
  [the exceptions](docs/stability.md).
- `delete` and `patch` keep a comment below the deleted entry if it has fewer spaces in front, also if this entry is a text behind `|` or
  `>`. Before, such a comment could be lost without a word, at the end of the file or above a blank line. A comment directly below in the
  same column still goes with the entry, and a note says so.
- `delete` with several paths also works if one of them has an anchor that another one uses. Before, it could stop with an error.
- `set` and `delete` with `-` always read standard input, also next to a folder with this name.
- If the first entry of a list has no dash, as often with `trigger:` in Home Assistant, the suggested repair adds it.
- If a template writes a value, such as `{{ toYaml .Values.resources }}`, the message for a path below it names this action.
- `log` no longer stops with an error in a copy made with `git clone --filter=blob:none` if git is older, such as the one of Ubuntu 24.04.
  It shows the versions that are in this copy, and a note says if older ones are missing.
- `log --since` says which time git understood if the text is no clear time, such as `3 monhts ago`. For a tag or a commit, the note has the
  command with its date.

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
- The documentation is a [website](https://confq.dev/docs/) with a search, and the install script is at `https://confq.dev/install.sh`.
- The [page to try ymlio in the browser](https://confq.dev/playground/) shows a file and one of its parts side by side. A copied link can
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
- A [page to try ymlio in the browser](https://confq.dev/playground/).

### Removed

- `go install` does not work for the new version, because ymlio is no longer a Go program.
