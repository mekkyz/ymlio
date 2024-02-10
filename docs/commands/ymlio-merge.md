# ymlio merge

Merge two changed versions of a file.

```text
ymlio merge BASE OURS THEIRS [-o FILE]
ymlio merge --install | --uninstall [--global] [--dry-run]
```

## Description

```text
BASE is the version that OURS and THEIRS come from. git merges the lines first.
If two changes stand beside each other, git has a conflict. ymlio then looks at
the entries, and takes both changes if it can prove that they do not touch each
other. Otherwise the result is the one of git, with its marks (<<<<<<<).

It also looks at files that git merged without a conflict, and names a place that
neither side wrote, such as a key that is there twice.

The result goes to standard output. The exit code is 1 if a conflict is left, or
if there is such a place.

--install lets git merge *.yml and *.yaml with ymlio in this repository, with
--global in all of yours. Your own rules in .gitattributes still count. Every
line that changes is shown, and --uninstall takes it back.
```

## Examples

```sh
ymlio merge base.yml ours.yml theirs.yml
ymlio merge old.yml my.yml new.yml -o my.yml
git show main:compose.yml | ymlio merge - compose.yml other.yml
ymlio merge --install
ymlio merge --install --global --dry-run
```

## Flags

```text
  -o, --output <FILE>  Write the result into a new file, or into OURS
      --install        Let git merge YAML files with ymlio
      --uninstall      Let git merge them alone again
      --global         In all repositories of yours
  -n, --dry-run        Show the lines that --install or --uninstall would change
  -h, --help           Show this help
```
