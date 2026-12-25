# Solve a git conflict in a YAML file

git merges lines. If two people change lines next to each other, it has a conflict, also if the changes are in different entries.
`confq merge` looks at the entries and takes both changes.

## In the middle of a conflict

git has stopped, and `compose.yml` has lines with `<<<<<<<` in it. Type this:

<!-- not run: changes the settings of git -->
```sh
confq merge --install
git checkout -m compose.yml
```

The first line lets git use confq in this repository, now and later. The second one merges this file once more. If you have already
repaired something in it by hand, that is gone then.

- If you read `solved a conflict of git`, look at the file and go on as always: `git add compose.yml`, then `git commit`, or
  `git rebase --continue` in a rebase. Until `git add`, git still calls the file a conflict.
- If the marks are still there, both sides changed the same place, and you have to choose.

To see the reason, or to leave the settings of git alone, take the three versions out of git:

<!-- not run: needs a repository with a conflict -->
```sh
git show :1:./compose.yml > base.yml
git show :2:./compose.yml > ours.yml
git show :3:./compose.yml > theirs.yml
confq merge base.yml ours.yml theirs.yml > compose.yml
```

In a merge, ours is your branch. In a rebase it is the other way round: git calls the branch below ours, and your own commit theirs.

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
git init -q && git config user.name Ada && git config user.email ada@example.org
confq merge --install > /dev/null 2>&1
cp base.yml compose.yml && git add compose.yml && git commit -q -m "start the shop"
git switch -q -c cache && cp theirs.yml compose.yml && git commit -q -a -m "add a cache"
git switch -q main && cp ours.yml compose.yml && git commit -q -a -m "three for the sale"
-->
```console
$ git merge cache
compose.yml: solved a conflict of git, all changes are in the file: services.web.image (theirs), services.web.replicas (ours), services.cache (theirs)
Auto-merging compose.yml
Merge made by the 'ort' strategy.
 compose.yml | 4 +++-
 1 file changed, 3 insertions(+), 1 deletion(-)
```

If a conflict is left, only git says so, and the file has the usual marks.

- `--global` does it for all of your repositories, and `--dry-run` only shows the lines that would change.
- It has to be set up on each computer. Nothing changes for others who work in the same repository, and the merge button on a website such
  as GitHub does not use it.
- `--uninstall` takes the settings out of this repository. The lines `*.yml merge=confq` and `*.yaml merge=confq` stay in your own
  attributes file, mostly `~/.config/git/attributes`, because other repositories can need them. Without the settings they do nothing,
  except in a repository with its own `merge.default`. `--uninstall --global` takes them out too.
- `merge=ymlio` and the settings `merge.ymlio` from [before version 1.4](coming-from-ymlio.md) keep working. `--uninstall` takes them out too.
- A rule about `merge` in the `.gitattributes` of a project counts more than these two lines.
- If confq is missing later, git merges these files alone and a line says so. A git before 2.44 then has a conflict in each file that both
  sides changed, without marks in it. Some graphical programs have another `PATH` than your terminal.
- Options about the content, such as `-X ours`, `-X patience` or `git rebase --ignore-whitespace`, do nothing for these files, because git
  does not tell confq about them. The settings `merge.conflictStyle` and `diff.algorithm` count. `git checkout --conflict=diff3` merges the
  file again, but without the lines of the base.
- With a git before 2.44, the marks say `ours` and `theirs` and not the names of the branches, and they can stand at other lines.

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

- Both sides changed the same entry, or the same list whose items do not all have their own `name`, such as `ports`. Everything in brackets
  counts as one value.
- One side moved, renamed or sorted entries, and the other one changed something there.
- One side replaced the entry beside a new one, or changed the comment above this part of the block.
- Both sides wrote the same comment above different new entries.
- Both sides added or took out items of one list, and git has a conflict anywhere in the file.
- A file has several documents and gets one more, or ends with a `---` that has nothing below it.
- One side changed all line ends, or took the last line break out.
- The file is one of those that confq does not check.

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
