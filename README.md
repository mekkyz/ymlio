# ymlio

ymlio takes big YAML files apart and puts them together again without changing anything you did not touch.

[Documentation](https://ymlio.com/docs/), or [try it in your browser](https://ymlio.com/playground/)

![A recording of ymlio in a terminal: compose.yml is open, an image is changed from nginx:1.27 to nginx:1.29, the changed line is shown, the file is saved.](docs/pictures/view.gif)

## Install

| System | Command |
|---|---|
| Linux, macOS | `curl -fsSL https://ymlio.com/install.sh \| sh` |
| Homebrew | `brew install mekkyz/tap/ymlio` |
| Windows, with [Scoop](https://scoop.sh) | `scoop bucket add mekkyz https://github.com/mekkyz/homebrew-tap`, then `scoop install mekkyz/ymlio` |
| npm | `npm install --global @ymlio/cli` |
| Cargo | `cargo install --locked ymlio` |

[Other ways to install it](docs/installation.md), such as `.deb`, `.rpm` and `.zip` files.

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

`split` writes one file for each service and prints the command for the way back:

```console
$ ymlio split compose.yml --at services -o services
created services/web.yml
created services/db.yml
the way back: ymlio combine services --into compose.yml --at services
$ cat services/db.yml
# the nightly backup needs this name
image: 'postgres:17'
```

Change a part and put it back. Only the line that you changed is different:

```console
$ ymlio set services/web.yml image nginx:1.29
changed services/web.yml (1 line changed, 1 stays exactly as it is)
$ ymlio combine services --into compose.yml --at services
replaced: services.web (line 4) with services/web.yml
changed compose.yml (1 line changed, 8 stay exactly as they are)
$ ymlio check compose.yml services --at services
compose.yml fits, 2 parts checked
```

The parts win. If somebody else changed `compose.yml` after your split, `combine` brings the older text back, so look at it with `--dry-run`
first ([what to do then](docs/way-back.md#the-parts-win)).

## What else it does

- `ymlio split k8s.yml -o k8s` writes [one file for each object](docs/documents.md) of a Kubernetes manifest.
- `ymlio set k8s 'spec.template.spec.containers[name=web].image' shop/web:1.10.0` changes
  [an image version in a whole folder](docs/image-versions.md) of manifests.
- `ymlio log compose.yml services.web.image` shows [who changed a value](docs/log.md) in git, even if somebody formatted the file later.
- `ymlio lint .` finds [broken files](docs/problems.md) and [values such as `no` and `3.10`](docs/surprising-values.md), also
  [in GitHub Actions](docs/github-actions.md).
- `ymlio compose.yml` opens the file as in the recording ([all keys](docs/view.md)).

For queries, and for JSON, XML or TOML, [yq](https://github.com/mikefarah/yq) is the better tool.

## Is it safe?

ymlio changes only the characters it has to and does not write the whole file again. Before it saves, two independent parsers read the
new text, in a template only one. If anything else changed, nothing is written. ymlio never connects to the internet.
[How ymlio keeps your file as it is](docs/how-it-works.md) has the details and the limits.

[Changelog](CHANGELOG.md), [contributing](CONTRIBUTING.md), [report a vulnerability](SECURITY.md), licence: [MIT](LICENSE)
