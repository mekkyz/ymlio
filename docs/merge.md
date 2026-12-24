# Merge two changed versions of a file

git merges lines. If two people change lines next to each other, it has a conflict. `ymlio merge` then looks at the entries.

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

The first file is the version that the other two come from:

```console
$ ymlio merge base.yml ours.yml theirs.yml
ours.yml: solved a conflict of git, all changes are in the file: services.web.image (theirs), services.web.replicas (ours), services.cache (theirs)
services:
  web:
    image: nginx:1.29
    replicas: 3 # for the sale
  cache:
    image: redis:7
```

The merged file goes to standard output and the line about it to standard error. `-o ours.yml` writes the result into your file.

ymlio takes both changes only if it can prove that every line and every value of the result comes from one of the two files and stands
at its own place. If one place in the file does not pass, you get what `git merge-file` gives, with its marks and the exit code 1:

<!-- file: other.yml -->
```yaml
services:
  web:
    image: nginx:1.28
    replicas: 1
```

```console
$ ymlio merge base.yml other.yml theirs.yml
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

## As the merge of git

<!-- not run: changes the settings of git -->
```sh
ymlio merge --install
```

From then on, git calls ymlio for `*.yml` and `*.yaml` in this repository, also in a rebase, a cherry-pick or a stash:

<!-- run
git init -q && git config user.name Ada && git config user.email ada@example.org
ymlio merge --install > /dev/null 2>&1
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

- `--global` does it for all of your repositories, `--dry-run` only shows the lines that would change, and `--uninstall` takes them out.
- It has to be set up on each computer. The merge button on a website such as GitHub does not use it.
- The lines `*.yml merge=ymlio` and `*.yaml merge=ymlio` go into your own attributes file, mostly `~/.config/git/attributes`. A rule
  about `merge` in the `.gitattributes` of a project counts more. In repositories without `--install`, the two lines do nothing.
- If ymlio is missing later, git merges these files alone. A git before 2.44 then has a conflict in each file that both sides changed.
- `-X ours`, `-X ignore-all-space` and `git checkout --conflict=diff3` do nothing for these files, because git does not tell ymlio about
  them. The setting `merge.conflictStyle` works.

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
$ ymlio merge base.yml always.yml never.yml
always.yml: git joined the lines, but the key restart is there twice (lines 3 and 6)
services:
  web:
    restart: always
    image: nginx:1.27
    replicas: 1
    restart: "no"
```

ymlio changes nothing in such a file. The exit code is 1, and in a repository git shows the file as a conflict, without marks in
it. Repair the place and `git add` the file. It stops like this if

- a key, an anchor, an item or a document is there twice, or a comment twice at one place, and neither side wrote it twice,
- the file cannot be read any more, or no entry is left in it,
- a change stands at another entry than the one where it was written, or an entry is lost or there again,
- one side took an entry out, and the other one changed something in it.

If both sides changed the same place and the result can still be right, the exit code is 0, and one line says where to look:

- One side gave an entry another name or made two out of it, and the other one changed something in it. The line says where this change
  is now. A new first entry, such as `- image: nginx:1.29`, is only told if the list also grew.
- One side changed what stands behind an anchor, and the other one uses it at a new place, such as with `<<: *common`.

This is a check and no proof. A change can still stand at the wrong place, as with git alone. ymlio cannot see it if

- nothing tells two items or documents apart, neither a name nor their first entry, or only the order of single words is wrong,
- it is a comment in brackets, at the end of a block, or at an item without a `name` that changed too,
- it is inside of a text over several lines,
- the two branches merged each other before. git then makes the common version itself, sometimes with marks of a conflict in it.

Sometimes ymlio stops although the result can be right:

- One side moved an entry below another key, made a map out of a list, or gave an entry a new name beside another one that looks just
  like it, and the other one changed something in it.
- Both sides added the same item to a list, but at different places. It is then there twice.
- Both sides changed the same item, and nothing tells it apart from a new one that looks like it.

## What is left to git

- Entries or items that both sides changed, and entries that one side moved, renamed or sorted.
- New entries, if the other side replaced the entry beside them, or the comment above their part of the block.
- Lists that both sides changed, unless every item has its own `name`. Everything in brackets counts as one value.
- Lists with names too, if both sides added or removed items and git has a conflict anywhere in the file.
- Templates, files over 5 MB, with more than 200,000 values or with two kinds of line ends, and files with a key that is there twice or
  with other mistakes. In these files, ymlio does not check what git joined either, and says so in one line. If only a key was there
  twice before, it leaves out the map with this key and checks the others.
- Merges of more than two branches at once, and those with `git merge -s resolve`. git does not ask ymlio there.

ymlio cannot know whether two changes fit together. If one side changes the name of an image and the other one its tag, both are in the
result. It does not know what a comment means either.

---

Next: [check your files on every push](github-actions.md)
