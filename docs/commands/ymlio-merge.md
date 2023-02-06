# ymlio merge

Bring two changed versions of a file together, entry by entry.

```text
ymlio merge BASE OURS THEIRS [OPTIONS]
ymlio merge --install | --uninstall [--global] [--dry-run]
```

## Description

```text
BASE is the version that both others come from. Changes at different paths are
both taken. A different change at the same path is a conflict, with the usual
marks (<<<<<<<) around this entry only. The order and the comments of OURS stay.

Nothing is written without a proof that the result is BASE with exactly the
changes of both files. Templates and broken files are merged line by line.

The result goes to standard output, the list of what came from where to standard
error. The exit code is 1 if a conflict is left.

This also brings a new version of somebody else's file into your own one: BASE is
the old version that you started from, THEIRS the new one.

--install tells git to use it for *.yml and *.yaml in this repository, with
--global in all of yours. Every line that this changes is shown, and --uninstall
takes it back. Rules about merging in .gitattributes and your own ones still
count. In one repository they are copied, so run --install again when they
change.

git does not tell a merge program about -X ours, -X theirs and the setting
merge.conflictStyle, so they do nothing for the files that ymlio merges.
```

## Examples

```sh
ymlio merge old.yml mine.yml theirs.yml -o mine.yml --dry-run
git show main:compose.yml | ymlio merge - compose.yml other.yml
ymlio merge --install

helm show values CHART --version OLD > old.yaml
helm show values CHART --version NEW > new.yaml
ymlio merge old.yaml my-values.yaml new.yaml -o my-values.yaml
```

## Flags

```text
  -o, --output <FILE>  Where the result goes, also OURS itself
  -n, --dry-run        Show only the list, write nothing
  -f, --force          Overwrite a FILE that is none of the three
      --install        Let git merge YAML files with ymlio
      --uninstall      Let git merge them as before
      --global         In all repositories of yours
  -h, --help           Show this help
```
