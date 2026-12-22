# ymlio

ymlio takes big YAML files apart and puts them together again without changing anything you did not touch.
[Try it in your browser](https://mekkyz.github.io/ymlio/), nothing is sent.

![A recording of ymlio in a terminal, 17 seconds long. It opens compose.yml, with the tree of the file on the left and its text on the right. The value of services.web.image is changed from nginx:1.27 to nginx:1.29. Before saving, ymlio shows the old and the new line and says: 1 line changed, 16 stay exactly as they are. Then the file is saved and ymlio is closed.](docs/pictures/view.gif)

That is `ymlio compose.yml`: look around, search, change values, and see the changed lines before you save
([all keys](docs/view.md)).

## Split, edit, combine, check

<!-- file: compose.yml -->
```yaml
# The shop
services:
  web:
    image: nginx:1.27   # the page
    ports: ["80:80"]

  # the nightly backup needs this name
  db:
    image: 'postgres:17'
```

One file per service, comments included:

```console
$ ymlio split compose.yml --at services -o services
created services/web.yml
created services/db.yml
the way back: ymlio combine services --into compose.yml --at services
$ cat services/db.yml
# the nightly backup needs this name
image: 'postgres:17'
```

Change a part in your editor or with ymlio. `check` shows what no longer matches:

```console
$ ymlio set services/web.yml image nginx:1.29
changed services/web.yml (1 line changed, 1 stays exactly as it is)
$ ymlio check compose.yml services --at services
services/web.yml: ~ image: nginx:1.27 -> nginx:1.29
compose.yml: 1 of 2 parts is missing or different
  tip: ymlio combine services --into compose.yml --at services puts the parts into compose.yml
  tip: ymlio split compose.yml -o services --force --at services writes the parts again
```

Put the parts back. Only the line you changed is different:

```console
$ ymlio combine services --into compose.yml --at services --dry-run
replaced: services.web (line 4) with services/web.yml
--- compose.yml
+++ compose.yml (changed)
@@ -1,7 +1,7 @@
 # The shop
 services:
   web:
-    image: nginx:1.27   # the page
+    image: nginx:1.29   # the page
     ports: ["80:80"]
 
   # the nightly backup needs this name
dry run, nothing was written (1 line changed, 8 stay exactly as they are)
$ ymlio combine services --into compose.yml --at services
replaced: services.web (line 4) with services/web.yml
changed compose.yml (1 line changed, 8 stay exactly as they are)
$ ymlio check compose.yml services --at services
compose.yml fits, 2 parts checked
```

The parts win: if somebody changed `compose.yml` after the split, `combine` brings the older text back. Split again first and remove
the old parts that it names, or look with `--dry-run`.

More: [split and put back](docs/way-back.md), [files with several documents](docs/documents.md), such as Kubernetes files.

## Install

| System | How |
|---|---|
| Linux, macOS | `curl --proto '=https' -fsSL https://raw.githubusercontent.com/mekkyz/ymlio/main/install.sh \| sh` |
| Windows | unpack the `.zip` file of the [latest release](https://github.com/mekkyz/ymlio/releases/latest) |
| Debian, Ubuntu, Fedora, openSUSE, Alpine | the `.deb`, `.rpm` or `.apk` file of the [latest release](https://github.com/mekkyz/ymlio/releases/latest) |
| mise | `mise use --global github:mekkyz/ymlio` |
| Cargo | `cargo install --locked --git https://github.com/mekkyz/ymlio ymlio` |

More: [notes on each way](docs/installation.md), [check a download](docs/installation.md#check-a-download),
[pre-commit and GitHub Actions](docs/programs.md#pre-commit-and-github-actions)

## What else it does

**Who changed this value, when and why?** `log` follows one value through git. It skips commits that only sorted or formatted the
file, and it keeps going after a rename or a split ([more](docs/log.md)).

<!-- run
commit() { GIT_AUTHOR_NAME=$1 GIT_COMMITTER_NAME=$1 GIT_AUTHOR_EMAIL=$1@example.org GIT_COMMITTER_EMAIL=$1@example.org GIT_AUTHOR_DATE="$2 10:00:00 +0000" GIT_COMMITTER_DATE="$2 10:00:00 +0000" git commit -q -m "$3"; }
git init -q
printf 'db:\n  image: postgres:16\nweb:\n  image: nginx:1.25\n' > shop.yml
git add shop.yml && commit Ada 2026-01-12 "start the shop"
printf 'db:\n  image: postgres:16\nweb:\n  image: nginx:1.27\n' > shop.yml
git add shop.yml && commit Sam 2026-02-03 "fix the security hole in nginx"
printf 'web:\n  image: "nginx:1.27"\n\ndb:\n  image: "postgres:16"\n' > shop.yml
git add shop.yml && commit Sam 2026-03-20 "sort and format"
-->
```console
$ git log --oneline -- shop.yml
901d17f sort and format
4057446 fix the security hole in nginx
5d60504 start the shop
$ ymlio log shop.yml web.image
2026-02-03  4057446e  Sam  changed  nginx:1.25 -> nginx:1.27  fix the security hole in nginx
2026-01-12  5d605046  Ada  added    nginx:1.25                start the shop
```

**Change many files at once**, all or none:

<!-- run
mkdir -p k8s
printf 'kind: Deployment\nspec:\n  replicas: 1 # enough for now\n' > k8s/web.yml
printf 'kind: Deployment\nspec:\n  replicas: 1\n---\nkind: Job\nspec: {replicas: 1}\n' > k8s/worker.yml
-->
```console
$ ymlio set 'k8s/*.yml' spec.replicas 3 --where kind=Deployment
k8s/web.yml:3     spec.replicas  1 -> 3
k8s/worker.yml:3  spec.replicas  1 -> 3
2 values in 2 files changed
```

**Find traps.** Some programs read `no` as false, and `3.10` becomes 3.1 ([all rules](docs/lint.md)):

<!-- file: python.yml -->
```yaml
python-version: 3.10
country: no
```

```console
$ ymlio lint python.yml
python.yml:1:17: This is read as a number, so 3.10 becomes 3.1. Write "3.10" in quotes if it is a version or a name. (lost-zero)
python.yml:2:10: Programs with YAML 1.1 read no as false, others read it as text. Write "no" in quotes if it is a text, or false if it is a switch. (boolean-word)
2 findings in 1 file
$ ymlio why python.yml country
country: no
  line 2, column 10
  YAML 1.1 (PyYAML, Ansible, Ruby): false
  YAML 1.2 (npm yaml): the text "no"
  Write "no" in quotes if it is a text, or false if it is a switch.
```

**Broken files.** Every command names the cause and shows a possible repair, but never writes it:

<!-- file: broken.yml -->
```yaml
web:
  image: "nginx:1.29
  ports: [80]
```

```console
$ ymlio get broken.yml web.image
error: broken.yml:2: the quote " that opens here is never closed

  possible repair: write " at the end of the value
  - 2 |   image: "nginx:1.29
  + 2 |   image: "nginx:1.29"

  With this change the file can be read. Nothing was written.
```

**`FILE:LINE` instead of a path**, as in the messages of other programs:

```console
$ ymlio get --path compose.yml:9
services.db.image
$ ymlio set compose.yml:9 postgres:18
changed compose.yml (1 line changed, 8 stay exactly as they are)
```

Values in Helm and Jinja templates can be changed too ([what works](docs/templates.md)). `patch` applies a JSON Patch, `diff`
compares by meaning, and `paths` lists every value for grep. [All commands](docs/commands/ymlio.md).

## Is it safe?

- ymlio edits the text in place. It does not parse the file and write it out again.
- Before it writes, it reads the new text with two independent parsers and checks that nothing else changed. If something did,
  it writes nothing.
- A command writes all of its files or none. Files with other content are only overwritten with `--force`.
  `combine` renews its own result without it, unless an entry or a comment between the entries would be lost.
- ymlio never connects to the internet.

## Other tools

| Tool | What it does better | What is different |
|---|---|---|
| [yq](https://github.com/mikefarah/yq) | A whole language for queries and changes, also for JSON, XML, TOML and more | Writes the whole file again, so blank lines and indentation can change. To put a split file back you write the expression yourself, and its split overwrites existing files |
| [edikt](https://github.com/jhheider/edikt), [yaml-rt](https://github.com/hdevalke/yaml-rt), [yerba](https://github.com/marcoroth/yerba), [yqr](https://github.com/zoosky/yqr) | Queries, conditions or calculating ([what each one can do](docs/comparison.md#where-the-other-tools-are-better)) | Change a value without touching the rest, like ymlio. Do not split files |
| [kubectl-slice](https://github.com/patrickdappollonio/kubectl-slice) | Made for Kubernetes: picks objects by kind and name, and reads whole folders | Only for Kubernetes, and cannot put the parts back |
| [dyff](https://github.com/homeport/dyff) | Differences with more detail and several output formats | `ymlio diff` is the simple one |
| [yamllint](https://github.com/adrienverge/yamllint) | Style: line length, indentation, spaces, with settings | `ymlio lint` ignores style and only looks for values that programs read differently than people |

Use yq to query data. Use ymlio to change files that people read, with comments and an order of their own.
[Why not yq?](docs/comparison.md) has numbers for changing and splitting real files.

## More

[All pages](docs/README.md), [coming from version 0.1](docs/coming-from-0.1.md), [what stays stable](docs/stability.md),
[changelog](CHANGELOG.md), [contributing](CONTRIBUTING.md), [report a vulnerability](SECURITY.md).

Licence: [MIT](LICENSE)
