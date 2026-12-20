# ymlio

ymlio takes big YAML files apart and puts them together again without changing anything you did not touch.

![ymlio in a terminal: on the left the tree of a compose file, on the right its text, and a warning about the word no](docs/pictures/view.png)

That is `ymlio compose.yml`: look around, search, change values, and see the changed lines before they are saved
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

One file for each service, with its comments:

```console
$ ymlio split compose.yml --at services -o services
created services/web.yml
created services/db.yml
the way back: ymlio combine services --into compose.yml --at services
$ cat services/db.yml
# the nightly backup needs this name
image: 'postgres:17'
```

Change a part, with any editor or with ymlio. `check` finds what does not fit any more:

```console
$ ymlio set services/web.yml image nginx:1.29
changed services/web.yml (1 line changed, 1 stays exactly as it is)
$ ymlio check compose.yml services --at services
services/web.yml: ~ image: nginx:1.27 -> nginx:1.29
compose.yml: 1 of 2 parts is missing or different
```

Put the parts back. Only the changed line is different, the spaces, quotes and blank lines are the old ones:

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
this is only a trial, nothing was written (1 line changed, 8 stay exactly as they are)
$ ymlio combine services --into compose.yml --at services
replaced: services.web (line 4) with services/web.yml
changed compose.yml (1 line changed, 8 stay exactly as they are)
$ ymlio check compose.yml services --at services
compose.yml fits, 2 parts checked
```

This works for Kubernetes files with `---` in them too, and for files that are not YAML. More:
[split and put back](docs/way-back.md), [files with several documents](docs/documents.md).

## Install

Version 1.0 is not released yet, and these commands only work after that.

| System | Command |
|---|---|
| Linux, macOS | `curl -fsSL https://raw.githubusercontent.com/mekkyz/ymlio/main/install.sh \| sh` |
| Windows | `winget install mekkyz.ymlio` |
| Only try it | `uvx ymlio` or `npx ymlio` |

<details>
<summary>All other ways</summary>

**Debian and Ubuntu**, with updates through `apt upgrade`

<!-- not run: changes the settings of the system, packaging/apt/test.sh tries it in a folder of its own -->
```sh
sudo curl -fsSLo /etc/apt/sources.list.d/mekkyz.sources https://mekkyz.github.io/apt/mekkyz.sources
sudo apt update && sudo apt install ymlio
```

| With | Command |
|---|---|
| Fedora, openSUSE, Alpine | the `.rpm` and `.apk` files of the [latest release](https://github.com/mekkyz/ymlio/releases/latest) |
| Homebrew | `brew install mekkyz/tap/ymlio` |
| Scoop | `scoop bucket add mekkyz https://github.com/mekkyz/homebrew-tap` and `scoop install ymlio` |
| pip, pipx, uv | `pip install ymlio`, `pipx install ymlio`, `uv tool install ymlio` |
| npm | `npm install --global ymlio` |
| mise | `mise use --global github:mekkyz/ymlio` |
| Cargo | `cargo binstall ymlio`, or `cargo install ymlio` to compile it |
| Container | `docker run --rm -v "$PWD:/work" ghcr.io/mekkyz/ymlio lint compose.yml` |

[pre-commit and GitHub Actions](docs/programs.md#pre-commit-and-github-actions),
[more about each way](docs/installation.md), [how to check a download](docs/check-a-download.md)

</details>

## What else it does

**Who changed this value, when and why?** `log` follows one value through git. Commits that only sorted or formatted the
file are left out, and it goes on after a new name or a split ([more](docs/log.md)).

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

**Change many files at once**, all of them or none:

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

**Merge by entries and not by lines.** Two people changed the lines next to each other, so git alone stops with a
conflict. `ymlio merge` takes both, and it can be the merge of git ([more](docs/merge.md)):

<!-- run
printf 'web:\n  image: nginx:1.27\n  replicas: 1\n' > base.yml
printf 'web:\n  image: nginx:1.27\n  replicas: 3 # for the sale\n' > mine.yml
printf 'web:\n  image: nginx:1.29\n  replicas: 1\n' > theirs.yml
-->
```console
$ ymlio merge base.yml mine.yml theirs.yml
new from theirs.yml
  web.image: nginx:1.27 -> nginx:1.29
kept from mine.yml
  web.replicas: 1 -> 3
web:
  image: nginx:1.29
  replicas: 3 # for the sale
```

**Find traps.** Some programs read `no` as false, and `3.10` is the number 3.1 ([all rules](docs/lint.md)):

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

**Broken files.** Every command names the cause and shows a possible repair. It was tried, but it is never written by
itself:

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

**Lines are paths.** Wherever a path works, `FILE:LINE` works too, as in the messages of other programs:

```console
$ ymlio get --path compose.yml:9
services.db.image
$ ymlio set compose.yml:9 postgres:18
changed compose.yml (1 line changed, 8 stay exactly as they are)
```

Helm and Jinja templates can be read and changed too ([what works](docs/templates.md)). `ymlio patch` applies a JSON Patch,
`diff` shows differences in meaning, and `paths` lists every value for grep. [All commands](docs/commands/ymlio.md).

## Why you can trust it with your files

- The text is never decoded and written anew. Changes are cut into it.
- Before ymlio writes, it reads the new text, also with a second parser from other people, and compares it with what it should
  be. If anything else is different, nothing is written.
- All files of one command are written, or none. Existing files with other content stay, unless you say `--force`.
- ymlio itself never connects to the internet.

## Other tools

| Tool | What it does better | What is different |
|---|---|---|
| [yq](https://github.com/mikefarah/yq) | A whole language for queries and changes, also for JSON, XML, TOML and more | It writes the file anew, so blank lines and indentation can change. It has no way back after a split, and its split overwrites files that are there |
| [yqr](https://github.com/zoosky/yqr) | Queries like jq | It keeps every other byte when it changes a value, as ymlio does. It does not take files apart |
| [kubectl-slice](https://github.com/patrickdappollonio/kubectl-slice) | Made for Kubernetes: chooses objects by kind and name, and reads whole folders | It has no way back, and ymlio also takes apart files that are not from Kubernetes |
| [dyff](https://github.com/homeport/dyff) | Differences with more detail and several forms of output | `ymlio diff` is the simple one |
| [yamllint](https://github.com/adrienverge/yamllint) | Style: line length, indentation, spaces, with settings | `ymlio lint` does not care about style, only about values that are read in another way than meant |
| [mergiraf](https://mergiraf.org) | Merges dozens of programming languages and formats | ymlio knows only YAML, and lists what came from where |

If you want to ask questions about data, take yq. If you have to change files that people read, with comments and their own
order, take ymlio.

## More

[All pages](docs/README.md), [coming from version 0.1](docs/coming-from-0.1.md), [what stays stable](docs/stability.md),
[changes](CHANGELOG.md), [help to build it](CONTRIBUTING.md), [report a security hole](SECURITY.md).

Licence: [MIT](LICENSE)
