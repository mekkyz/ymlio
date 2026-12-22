# ymlio set

Change or add values, every other line stays the same.

```text
ymlio set FILE PATH VALUE [PATH VALUE]... [OPTIONS]
ymlio set FILE:LINE VALUE [OPTIONS]
```

## Description

```text
All changes are made or none. Comments and blank lines stay as they are.

A text stays a text and keeps its quotes: "3.9" becomes "3.10" and not the
number 3.1. In place of anything else, and for a new key, VALUE is read as YAML:
8080 is a number, '[a, b]' is a list. --text and --yaml choose one of the two
ways for all values.

If only the last key of PATH is missing, it is added at the end of its map. A new
key that looks like a typo needs --create. [+] adds an item at the end of a list,
and [name=web] is the item with this name.

FILE can be a folder or a pattern in quotes. Then all values at PATH are changed
in all files, or none, and the list of them is shown. --where chooses documents,
and --create needs it for several files.

With - as FILE, the changed text is printed. FILE:LINE is the value on this line.
```

## Examples

```sh
ymlio set compose.yml services.web.image nginx:1.29
ymlio set compose.yml services.web.image nginx:1.29 services.db.image postgres:18
ymlio set compose.yml 'services.web.ports[+]' 8443:443 --dry-run
ymlio set compose.yml services.web.deploy.replicas 2 --create
ymlio set 'k8s/*.yml' spec.replicas 3 --where kind=Deployment
ymlio set compose.yml:4 nginx:1.29
ymlio set - metadata.name test < deployment.yml | kubectl apply -f -
```

## Flags

```text
  -n, --dry-run                 Show the changed lines, write nothing
      --text                    Write every VALUE as a text, exactly as given
      --yaml                    Read every VALUE as YAML, also in place of a text
      --create                  Add all maps and lists that are missing, and keys
                                that look like a typo
      --document <NUMBER|NAME>  One of several documents: a number, or a
                                name such as Deployment/web
      --where <PATH=VALUE>      All documents with this value, such as
                                kind=Deployment; can be given again
      --all-documents           Every document that has the path
  -h, --help                    Show this help
```
