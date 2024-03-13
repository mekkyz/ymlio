# ymlio

ymlio takes big YAML files apart and puts them back together, changes values and repairs mistakes.
Everything you did not touch stays as it is.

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

## Take a file apart and put it back

<!-- file: compose.yml -->
```yaml
# The shop
services:
  web:
    image: nginx:1.27   # the page
    environment: {APP_VERSION: 1.10}

  # the nightly backup needs this name
  db:
    image: 'postgres:17'
```

`split` writes one file for each service. Change one and put it back, and only this line is different in `compose.yml`:

```console
$ ymlio split compose.yml --at services -o services
created services/web.yml
created services/db.yml
the way back: ymlio combine services --into compose.yml --at services
$ ymlio set services/db.yml image postgres:18
changed services/db.yml (1 line changed, 1 stays exactly as it is)
$ ymlio combine services --into compose.yml --at services
replaced: services.db (line 9) with services/db.yml
changed compose.yml (1 line changed, 8 stay exactly as they are)
```

If somebody else changes `compose.yml` in between, `combine` brings the older text back ([what to do then](docs/way-back.md#the-parts-win)).
A Kubernetes manifest becomes [one file for each object](docs/documents.md).

## Change a value

```console
$ ymlio set compose.yml services.web.image nginx:1.29
changed compose.yml (1 line changed, 8 stay exactly as they are)
$ grep nginx compose.yml
    image: nginx:1.29   # the page
```

[`set`](docs/changing-values.md) also works [for a whole folder](docs/image-versions.md) and in [Helm templates](docs/templates.md), and
`ymlio log` shows [who changed a value](docs/log.md). For queries and for JSON, XML or TOML, take [yq](https://github.com/mikefarah/yq).

## Find and repair mistakes

```console
$ ymlio lint compose.yml
compose.yml:5:32: This is read as a number, so 1.10 becomes 1.1. Write "1.10" in quotes if it is a version or a name. (lost-zero)
1 finding in 1 file
$ ymlio set compose.yml services.web.environment.APP_VERSION 1.10 --text
changed compose.yml (1 line changed, 8 stay exactly as they are)
```

`lint` knows [more such values](docs/surprising-values.md) and also runs [in GitHub Actions](docs/github-actions.md). For a broken file, it
shows [a possible repair](docs/problems.md). Open the file with `ymlio compose.yml`, and `r` makes this repair ([all keys](docs/view.md)).

## Is it safe?

ymlio changes only the characters it has to and does not write the whole file again. Before it saves, two independent parsers read the
new text, in a template only one. If anything else changed, nothing is written. ymlio never connects to the internet.
[How ymlio keeps your file as it is](docs/how-it-works.md) has the details and the limits.

[Changelog](CHANGELOG.md), [contributing](CONTRIBUTING.md), [report a vulnerability](SECURITY.md), licence: [MIT](LICENSE)
