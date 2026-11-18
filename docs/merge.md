# Solve a git conflict in a YAML or JSON file

git merges lines. If two people change lines next to each other, it has a conflict, also if the changes are in different entries.
`confq merge` looks at the entries and takes both changes. The examples are in YAML, and [JSON files](#json-files) such as `package.json` work
in the same way.

## In the middle of a conflict

git has stopped, and `compose.yml` has lines with `<<<<<<<` in it. Your branch has three replicas and `nginx:1.28`, and the other one has
`nginx:1.29` and a cache. Name the file, and confq takes the three versions out of git:

<!-- run
git init -q && git config user.name Ada && git config user.email ada@example.org
shop() { printf 'services:\n  web:\n    image: nginx:%s\n    replicas: %s\n' "$1" "$2" > compose.yml; }
shop 1.27 1 && git add compose.yml && git commit -q -m "start the shop"
git switch -q -c update && shop 1.29 1 && printf '  cache:\n    image: redis:7\n' >> compose.yml && git commit -q -a -m "a new nginx and a cache"
git switch -q - && shop 1.28 3 && git commit -q -a -m "three for the sale"
git merge update > /dev/null || true
-->
```console
$ confq merge compose.yml --dry-run
compose.yml: both sides changed 1 place in different ways, choose with --ours PATH and --theirs PATH in one call
services.web.image: line 3 of ours, line 3 of theirs
  ours      3 |     image: nginx:1.28
  theirs    3 |     image: nginx:1.29
$ confq merge compose.yml --theirs services.web.image
compose.yml: solved with your choice: services.web.image (theirs), and all other changes are in the file: services.web.replicas (ours), services.cache (theirs)
changed compose.yml
  tip: look at it, then: git add compose.yml
$ cat compose.yml
services:
  web:
    image: nginx:1.29
    replicas: 3
  cache:
    image: redis:7
$ git add compose.yml && git commit -q -m "update nginx"
```

Only what both sides changed in different ways needs a choice. Everything else is taken from both, which `git checkout --theirs` does not do. If
nothing is open, `confq merge compose.yml` writes the file right away.

- `--ours` is your branch. In a rebase it is the other way round: git calls the branch below ours, and your own commit theirs.
- A choice counts for all open places below its path, and the nearest one wins. `--ours services --theirs services.web.image` is ours for
  all services, except for this image. `--ours ''` is ours for the whole file.
- Without a side for each place, nothing is written. So give all of them in one call.
- If neither side is right, take one and change it then: `confq set compose.yml services.web.image nginx:1.30`.
- If somebody has repaired something in the file already, confq does not write over it. `git checkout -m compose.yml` brings back what git
  left, and `-o new.yml` writes the result into a new file.
- Sometimes a side for each place is not enough, for example if both sides put another new entry in place of the same old one. Then the first
  line says so, and you repair the marks in the file by hand.

A script or an AI agent gets the places [as JSON](programs.md#open-places-of-a-merge).

## Three versions of a file

The first file is the version that the other two come from:

<!-- file: base.yml -->
```yaml
services:
  web:
    image: nginx:1.27
    replicas: 1
```

<!-- file: ours.yml -->
```yaml
services:
  web:
    image: nginx:1.27
    replicas: 3 # for the sale
```

<!-- file: theirs.yml -->
```yaml
services:
  web:
    image: nginx:1.29
    replicas: 1
  cache:
    image: redis:7
```

```console
$ confq merge base.yml ours.yml theirs.yml
ours.yml: solved a conflict of git, all changes are in the file: services.web.image (theirs), services.web.replicas (ours), services.cache (theirs)
services:
  web:
    image: nginx:1.29
    replicas: 3 # for the sale
  cache:
    image: redis:7
```

The merged file goes to standard output and the line about it to standard error. It says which change comes from where. `-o ours.yml`
writes the result into your file.

The base has to be the version before both changes, and not the newest one of a branch. With another file, a change can be lost, because
confq takes it for one that somebody took back. For two branches, `git merge-base main cache` names the right commit.

confq takes both changes only if it can prove that every line and every value of the result comes from one of the two files and stands
at its own place. If one place in the file does not pass, you get what `git merge-file` gives, with its marks and the exit code 1:

<!-- file: other.yml -->
```yaml
services:
  web:
    image: nginx:1.28
    replicas: 1
```

```console
$ confq merge base.yml other.yml theirs.yml
other.yml: a conflict is left: both sides changed services.web.image (line 3 of the base)
  tip: take ours there: confq merge base.yml other.yml theirs.yml --ours services.web.image
services:
  web:
<<<<<<< other.yml
    image: nginx:1.28
=======
    image: nginx:1.29
>>>>>>> theirs.yml
    replicas: 1
  cache:
    image: redis:7
```

## In every merge

<!-- not run: changes the settings of git -->
```sh
confq merge --install
```

From then on, git calls confq for `*.yml` and `*.yaml` in this repository, also in a rebase, a cherry-pick or a stash:

<!-- run
git switch -q -c shop
confq merge --install > /dev/null 2>&1
cp base.yml compose.yml && git add compose.yml && git commit -q -m "start the shop"
git switch -q -c cache && cp theirs.yml compose.yml && git commit -q -a -m "add a cache"
git switch -q shop && cp ours.yml compose.yml && git commit -q -a -m "three for the sale"
-->
```console
$ git merge cache
compose.yml: solved a conflict of git, all changes are in the file: services.web.image (theirs), services.web.replicas (ours), services.cache (theirs)
Auto-merging compose.yml
Merge made by the 'ort' strategy.
 compose.yml | 4 +++-
 1 file changed, 3 insertions(+), 1 deletion(-)
```

If a conflict is left, the file has the usual marks. If you can solve it with a side for each place, a line names
[the command for it](#in-the-middle-of-a-conflict).

- `--global` does it for all of your repositories, and `--dry-run` only shows the lines that would change.
- It has to be set up on each computer. Nothing changes for others who work in the same repository, and the merge button on a website such
  as GitHub does not use it.
- `--uninstall` takes the settings out of this repository. The lines `*.yml merge=confq` and `*.yaml merge=confq`, and
  those for JSON, stay in your own attributes file, mostly `~/.config/git/attributes`, because other repositories can need them. Without
  the settings they do nothing, except in a repository with its own `merge.default`. `--uninstall --global` takes them out too.
- `merge=ymlio` and the settings `merge.ymlio` from [before version 1.4](coming-from-ymlio.md) keep working. `--uninstall` takes them out too.
- A rule about `merge` in the `.gitattributes` of a project counts more than these lines.
- If confq is missing later, git merges these files alone and a line says so. A git before 2.44 then has a conflict in each file that both
  sides changed, without marks in it. Some graphical programs have another `PATH` than your terminal.
- Options about the content, such as `-X ours`, `-X patience` or `git rebase --ignore-whitespace`, do nothing for these files, because git
  does not tell confq about them. The settings `merge.conflictStyle` and `diff.algorithm` count. `git checkout --conflict=diff3` merges the
  file again, but without the lines of the base.
- With a git before 2.44, the marks say `ours` and `theirs` and not the names of the branches, and they can stand at other lines.

## If one side sorted the keys

Hardly any program looks at the order of the keys in a map. If one side sorted or moved them, the result has the order of this side, with
the changes of the other one. The line says so:

<!-- file: before.yml -->
```yaml
web:
  replicas: 1
  image: nginx:1.27
```

<!-- file: sorted.yml -->
```yaml
web:
  image: nginx:1.27
  replicas: 1
```

<!-- file: scaled.yml -->
```yaml
web:
  replicas: 3
  image: nginx:1.27
```

```console
$ confq merge before.yml sorted.yml scaled.yml
sorted.yml: solved a conflict of git, all changes are in the file: the order in web (ours), web.replicas (theirs)
web:
  image: nginx:1.27
  replicas: 3
```

A new key of the other side stays below the one that it was written under. If both sides chose another order, the marks stay. The same goes
for the items of a list, because their order means something.

## JSON files

In a `package.json` or `tsconfig.json`, git has a conflict even more often: a new last entry also changes the line above it, because that one
gets a comma. confq joins the entries, puts the commas where they belong and keeps `//` and `/* */`:

<!-- file: base.json -->
```json
{
  "scripts": {
    "build": "tsc" // for the page
  }
}
```

<!-- file: ours.json -->
```json
{
  "scripts": {
    "build": "tsc", // for the page
    "test": "jest"
  }
}
```

<!-- file: theirs.json -->
```json
{
  "scripts": {
    "build": "tsc -b" // for the page
  },
  "private": true
}
```

```console
$ confq merge base.json ours.json theirs.json
ours.json: solved a conflict of git, all changes are in the file: scripts.build (theirs), scripts.test (ours), private (theirs)
{
  "scripts": {
    "build": "tsc -b", // for the page
    "test": "jest"
  },
  "private": true
}
```

In the middle of a conflict, `confq merge package.json` does the same. git does it in every merge only if you ask for it with a flag of its
own:

<!-- not run: changes the settings of git -->
```sh
confq merge --install --json
```

- It is for `*.json` and `*.jsonc`, and for YAML as before. Another repository that has only `--install` still leaves its JSON to git.
- Each entry has to be on a line of its own, as npm and most editors write it, and both sides need the same indentation. Otherwise the marks
  stay.
- In JSON, the order of the keys means nothing. So a new key can also stand beside another entry than before, but not below a comment.
- git still merges `package-lock.json`, `npm-shrinkwrap.json` and `packages.lock.json` alone, because npm and NuGet write them. If one of them
  has a conflict, finish `package.json` first. Then `npm install` writes the other file again.

## Files that git joined

Sometimes git has no conflict, but the result is something that nobody wrote. Here both sides added the same key at different places:

<!-- file: always.yml -->
```yaml
services:
  web:
    restart: always
    image: nginx:1.27
    replicas: 1
```

<!-- file: never.yml -->
```yaml
services:
  web:
    image: nginx:1.27
    replicas: 1
    restart: "no"
```

```console
$ confq merge base.yml always.yml never.yml
always.yml: git joined the lines, but the key restart is there twice (lines 3 and 6)
services:
  web:
    restart: always
    image: nginx:1.27
    replicas: 1
    restart: "no"
```

confq changes nothing in such a file. The exit code is 1, and in a repository git shows the file as a conflict, without marks in
it. Repair the place and `git add` the file. It stops like this if

- a key, an anchor, an item or a document is there twice, or a comment twice at one place, and neither side wrote it twice,
- the file cannot be read any more, or no entry is left in it,
- a change stands at another entry than the one where it was written, or an entry is lost or there again,
- one side took an entry out, and the other one changed something in it.

If both sides changed the same place and the result can still be right, the exit code is 0, and one line says where to look:

- One side gave an entry another name or made two out of it, and the other one changed something in it. The line says where this change
  is now. In a list without names, confq knows an item by its first entry. If this one changed, there is only a line if the list also has
  more items now.
- One side changed what stands behind an anchor, and the other one uses it at a new place, such as with `<<: *common`.

These lines go into the log of a build server too, so they show places and no values. With `--autostash`, git hides them. Then
`git checkout -m compose.yml` shows them once more, before you repair anything.

Sometimes confq stops although the result can be right:

- One side moved an entry below another key, made a map out of a list, or gave an entry a new name beside another one that looks just
  like it, and the other one changed something in it.
- Both sides added an item with the same name, or the same item at different places of a list. It is then there twice. Two new items with
  the same name are fine if a `mountPath`, `devicePath`, `in`, `effect` or `operator` tells them apart.
- Both sides changed the same item, and nothing tells it apart from a new one that looks like it.
- One side changed the comment above the first entry, and the other one wrote a new first entry below this comment.

## When the marks stay

- Both sides changed the same entry, or the same list whose items do not all have their own `name`, such as `ports`. In YAML,
  everything in brackets counts as one value.
- One side renamed an entry or moved it to another map, or sorted a list, and the other one changed something there.
- One side replaced the entry beside a new one, or changed the comment above this part of the block.
- Both sides wrote the same comment above different new entries.
- Both sides added or took out items of one list, and git has a conflict anywhere in the file.
- A file has several documents and gets one more, or ends with a `---` that has nothing below it.
- The file is one of those that confq does not check.

## confq or Mergiraf?

[Mergiraf](https://mergiraf.org) merges more than 40 languages and formats in this way, also program code, TOML, HCL and INI, and it solves
about twice as many conflicts in YAML as confq. confq merges only YAML and JSON, and leaves the marks more often: it writes a result only if
it can prove that no change is lost.

git, confq and Mergiraf got the same conflicts from real projects:

<!-- numbers: yaml, written by comparison/merge.py -->
| 746 YAML files with a conflict | git alone | confq | Mergiraf |
| --- | --- | --- | --- |
| Solved, nothing is lost | 0 | 110 | 233 |
| Solved, but a change is lost, or something is there that nobody wrote | 0 | 0 | 54 |
| Solved, the script cannot tell | 0 | 2 | 18 |
| The conflict is left | 746 | 634 | 441 |
| Time for one file, the middle one | 2.6 ms | 12 ms | 26 ms |
| The longest time | 31 ms | 1.3 s | 11 s |
<!-- end of numbers -->

<!-- numbers: json, written by comparison/merge.py -->
| 333 JSON files with a conflict | git alone | confq | Mergiraf |
| --- | --- | --- | --- |
| Solved, nothing is lost | 0 | 72 | 92 |
| Solved, but a change is lost, or something is there that nobody wrote | 0 | 0 | 8 |
| Solved, the script cannot tell | 0 | 0 | 3 |
| The conflict is left | 333 | 261 | 230 |
| Time for one file, the middle one | 2.6 ms | 13 ms | 42 ms |
| The longest time | 91 ms | 3.0 s | 12 s |
<!-- end of numbers -->

<!-- numbers: about, written by comparison/merge.py -->
2026-12-25, a computer with 4 processors: git version 2.52.1, confq version 1.5.0, mergiraf 0.20.0. 30 of the JSON files are lock files such as `package-lock.json`, which confq always leaves to git. 5 of the 8 wrong JSON files are among them.
<!-- end of numbers -->

- **Take Mergiraf** for program code and for all formats that confq does not merge. It is also good for YAML and JSON if you look at each
  file that it solved: `mergiraf review` shows what it did.
- **Take confq** for YAML and JSON if nobody looks at a merge without marks, such as in a rebase with many commits. In `package.json` it
  also solves more than Mergiraf.

With Mergiraf, look above all at the scripts in a workflow. Here, one side made `npm test -- --all` out of `npm test`, and the other one
`npm run check`. Mergiraf 0.20.0 says that the conflict is solved, but only one of the two is in the file:

```yaml
steps:
  - name: test
    run: |
      npm ci
      npm test -- --all
```

confq leaves the marks there. Half of the wrong files have such a text over several lines. In a third of them, one side took an entry out
and the other one changed it, and the file has only one of the two. In most of the others, something is there twice, or the file cannot be
read any more.

confq leaves the marks in many files that Mergiraf solves well: if one side has all changes of the other one and some more, or if both sides
added a map with the same name.

### Both together

git can call confq for YAML and JSON, and Mergiraf for everything else:

<!-- not run: changes the settings of git -->
```sh
confq merge --install --global --json
git config --global merge.mergiraf.name mergiraf
git config --global merge.mergiraf.driver 'mergiraf merge --git %O %A %B -s %S -x %X -y %Y -p %P -l %L'
```

Then write one line at the top of your attributes file, mostly `~/.config/git/attributes`. If two lines fit a file, the lower one counts, so
it has to stand above those of confq:

```text
* merge=mergiraf
*.yml merge=confq
*.yaml merge=confq
*.json merge=confq-json
```

### How it was measured

This comparison is made by the project of confq. If something in it is not fair, please [tell us](https://github.com/mekkyz/confq/issues).

- **Conflicts**: files in the history of public projects on GitHub that both sides of a merge changed and where git alone leaves marks. A
  checksum picks at most 25 YAML and 25 JSON files from each project. [The list](../comparison/merges.json) has every file with its commit
  and its three versions. It was made once, and this is not a part of the script.
- **Lost**: a script reads the three versions and the result, and counts how often each value and each entry is at its place. If only one
  side changed that, the result needs what this side has. The script shares no code with confq, and every file that it calls wrong was
  looked at one by one. An entry that one side took out has to be gone, also if the other side changed it.
- **Cannot tell**: a version could not be read before, such as a template, or a change stands at another entry than the one where it was
  written. That can be right if the other side renamed or moved the entry.
- **Times**: from the start of the program to its end, one file after another. After ten seconds, Mergiraf gives up and leaves what git
  gives. So a slower computer can have other numbers for large files.

To run it again, you need the same as for [the other comparison](comparison.md#run-it-again), git 2.44 or newer, and
[cargo](https://rustup.rs), which builds Mergiraf:

<!-- not run: downloads the files and builds Mergiraf -->
```sh
python3.12 comparison/merge.py
```

## What confq does not check

- Templates, files over 5 MB, with more than 200,000 values or with two kinds of line ends, and files with a key that was there twice or
  with other mistakes. confq takes what git joined and says in one line that it did not check it. If only a key was there twice before, it
  leaves out the map with this key and checks the others. The same goes for a list with hundreds of items that both sides changed.
- Merges of more than two branches at once, and those with `git merge -s resolve`. git does not ask confq there. The same goes for patches
  that fit, as in `git am` and `git rebase --apply`.

For the others, this is a check and no proof. A change can still stand at the wrong place, as with git alone. confq cannot see it if

- nothing tells two items or documents apart, neither a name nor their first entry, or only the order of single words is wrong,
- it is a comment inside of brackets, or at an item without a `name` that changed as well,
- it is inside of a text over several lines,
- both sides moved the same entry to different places and changed it, or it is a single value,
- a list has the same variable with two values, such as `- DEBUG=1` and `- DEBUG=0`,
- the two branches merged each other before. git then makes the common version itself, sometimes with marks of a conflict in it.

confq cannot know whether two changes fit together. If one side changes the name of an image and the other one its tag, both are in the
result. It does not know what a comment means either.

---

Next: [check your files on every push](github-actions.md)
