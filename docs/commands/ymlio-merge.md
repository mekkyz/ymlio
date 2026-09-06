# ymlio merge

Merge two changed versions of a file.

```text
ymlio merge FILE [--ours PATH]... [--theirs PATH]...
ymlio merge BASE OURS THEIRS [-o FILE]
ymlio merge --install [--json] | --uninstall [--global]
```

In the middle of a git conflict, give it only the file. ymlio looks at the entries and takes the changes of both sides, if it can prove that they do not touch each other. Otherwise it names the places where both sides changed the same, and writes nothing until `--ours` `PATH` or `--theirs` `PATH` says what to take for each of them. In a rebase, theirs is your own commit.

With three files, `BASE` is the version that `OURS` and `THEIRS` come from. The result goes to standard output, with the marks of git (`<<<<<<<`) if a conflict is left. ymlio also names a place that neither side wrote, such as a key that is there twice. The exit code is 1 then, and if a conflict is left.

In JSON, each entry has to be on a line of its own. The comments stay.

`--install` lets git merge `*.yml` and `*.yaml` with ymlio in this repository, with `--json` also `*.json` and `*.jsonc`, with `--global` in all of yours. Your own rules in `.gitattributes` still count. Every line that changes is shown, and `--uninstall` takes the settings back.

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
$ ymlio merge base.yml ours.yml theirs.yml
ours.yml: solved a conflict of git, all changes are in the file: web.image (theirs), web.replicas (ours)
web:
  image: nginx:1.29
  replicas: 3   # for the sale
```

The result can go into your file, the common version of two branches can come from git, and git can do all of this by itself:

<!-- not run: changes your files and the settings of git -->
```sh
ymlio merge base.yml ours.yml theirs.yml -o ours.yml
git show $(git merge-base main cache):a.yml | ymlio merge - my.yml new.yml
ymlio merge --install --global --dry-run
```

In the middle of a conflict, git knows the three versions already. The first call names the places that need a side, and the second one
writes the file:

<!-- not run: needs a repository with a conflict -->
```sh
ymlio merge compose.yml
ymlio merge compose.yml --theirs services.web.image --ours services.db
```

An example with its output, and when ymlio stops, is in [Solve a git conflict in a YAML file](../merge.md).

## Flags

### `--output`

`-o`, `--output <FILE>`

Write the result into a new file, or into `OURS`.

### `--ours`

`--ours <PATH>`

Take ours where both sides changed `PATH`.

### `--theirs`

`--theirs <PATH>`

Take theirs there.

### `--format`

`--format <text|json>`

How to show the open places.

### `--language`

`--language <NAME>`

What standard input is, such as toml or env.

### `--install`

Let git merge YAML files with ymlio.

### `--uninstall`

Let git merge them alone again.

### `--json`

With `--install`, JSON files too.

### `--global`

In all repositories of yours.

### `--dry-run`

`-n`, `--dry-run`

Write nothing, only show what is open or would change.
