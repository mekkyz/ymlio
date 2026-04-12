# confq merge

Merge two changed versions of a file.

```text
confq merge BASE OURS THEIRS [-o FILE]
confq merge --install | --uninstall [--global] [--dry-run]
```

`BASE` is the version that `OURS` and `THEIRS` come from. git merges the lines first. If two changes stand beside each other, git has a conflict. confq then looks at the entries, and takes both changes if it can prove that they do not touch each other. Otherwise the result is the one of git, with its marks (`<<<<<<<`).

It also looks at files that git merged without a conflict, and names a place that neither side wrote, such as a key that is there twice.

The result goes to standard output. The exit code is 1 if a conflict is left, or if there is such a place.

`--install` lets git merge `*.yml` and `*.yaml` with confq in this repository, with `--global` in all of yours. Your own rules in `.gitattributes` still count. Every line that changes is shown, and `--uninstall` takes the settings back.

If a merge has stopped already, `git checkout -m FILE` merges the file once more. What you have repaired in it by hand is gone then.

## Examples

<!-- file: base.yml -->
```yaml
web:
  image: nginx:1.27
  replicas: 1
```

One side changes the number, and the other one the image in the line above it:

<!-- file: ours.yml -->
```yaml
web:
  image: nginx:1.27
  replicas: 3   # for the sale
```

<!-- file: theirs.yml -->
```yaml
web:
  image: nginx:1.29
  replicas: 1
```

```console
$ confq merge base.yml ours.yml theirs.yml
ours.yml: solved a conflict of git, all changes are in the file: web.image (theirs), web.replicas (ours)
web:
  image: nginx:1.29
  replicas: 3   # for the sale
```

The result can go into your file, the common version of two branches can come from git, and git can do all of this by itself:

<!-- not run: changes your files and the settings of git -->
```sh
confq merge old.yml my.yml new.yml -o my.yml
git show $(git merge-base main cache):a.yml | confq merge - my.yml new.yml
confq merge --install && git checkout -m compose.yml
confq merge --install --global --dry-run
```

What to do in the middle of a conflict, and when confq stops, is in [Solve a git conflict in a YAML file](../merge.md).

## Flags

### `--output`

`-o`, `--output <FILE>`

Write the result into a new file, or into `OURS`.

### `--install`

Let git merge YAML files with confq.

### `--uninstall`

Let git merge them alone again.

### `--global`

In all repositories of yours.

### `--dry-run`

`-n`, `--dry-run`

Show the lines that `--install` or `--uninstall` would change.
