# Merge two changed versions of a file

Git merges lines. If two people change lines next to each other, it stops, and if both add the same key at different
places, the file has the key twice. `ymlio merge` looks at the entries instead.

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

The first file is the version that both others come from. The list of what came from where goes to standard error, the
merged file to standard output:

```console
$ ymlio merge base.yml ours.yml theirs.yml
new from theirs.yml
  services.web.image: nginx:1.27 -> nginx:1.29
  services.cache: {image: redis:7}
kept from ours.yml
  services.web.replicas: 1 -> 3
services:
  web:
    image: nginx:1.29
    replicas: 3 # for the sale
  cache:
    image: redis:7
```

The order, the comments and the quotes of the second file stay. `-o ours.yml` writes the result into it, and with
`--dry-run` only the list is shown.

## Conflicts

If both changed the same value in a different way, nobody but you can decide. The marks stand around this entry only, and
the exit code is 1:

<!-- file: other.yml -->
```yaml
services:
  web:
    image: nginx:1.28
    replicas: 1
```

```console
$ ymlio merge base.yml other.yml theirs.yml
new from theirs.yml
  services.cache: {image: redis:7}
changed in both, you decide
  services.web.image: nginx:1.28 in other.yml, nginx:1.29 in theirs.yml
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
1 conflict is left, look for <<<<<<< in the result
```

## As the merge of git

<!-- not run: needs a repository, the tests of the program try it with a real git -->
```sh
ymlio merge --install
```

From then on git uses ymlio for `*.yml` and `*.yaml` in this repository, also for rebase and cherry-pick. `--global` does it
for all of your repositories, `--dry-run` only shows the lines that would be added to the settings of git, and `--uninstall`
takes them out again. Everybody who works with the repository has to do it on their own computer.

- Rules about merging in `.gitattributes` and in your own settings still count. In one repository they are copied, so run
  `--install` again when one of them changes.
- git does not tell ymlio about `-X ours`, `-X theirs` and `merge.conflictStyle`. So a conflict stays a conflict with them, and
  the base is not shown between the marks.
- Binary data is never merged. It is a conflict, and your own version stays in the folder.
- If ymlio cannot read a file or is stopped in the middle, git merges this file line by line, as without ymlio.
- git starts the `ymlio` that it finds in `PATH`. If there is none or another one, `--install` says so and changes nothing.

## A new version of somebody else's file

The same command helps if you changed a file that comes from others, for example the values of a Helm chart. Take the old
version that you started from as the base:

<!-- not run: needs helm and a chart from the internet -->
```sh
helm show values CHART --version OLD > old.yaml
helm show values CHART --version NEW > new.yaml
ymlio merge old.yaml my-values.yaml new.yaml -o my-values.yaml
```

## What it does not do

- Before anything is written, ymlio checks that the result is the base with exactly the changes of both files. If that
  cannot be shown, the place is a conflict.
- Templates and files that are not valid YAML are merged line by line, as git does it, and a note says so.
- Items of a list are known by their name or id if they have one. Other lists, such as ports, are compared item by item.
- An alias or a merge key on one side can give an entry another value when the other side changed what it leads to. If that would
  change a value that all three files have, the place is a conflict. Anything else of this kind is named in a note.
