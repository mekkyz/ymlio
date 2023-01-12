# ymlio delete

Remove keys or items, every other line stays the same.

```text
ymlio delete FILE PATH... [OPTIONS]
ymlio delete FILE:LINE [OPTIONS]
```

## Description

```text
All entries are removed or none. Comments directly above, beside and below an
entry go with it, comments behind a blank line stay. If nothing is left in a map
or a list, it becomes {} or [].

All paths are the ones of the file as it is now, so 'a[0]' 'a[1]' are the first
two items. FILE can be a folder or a pattern in quotes, then the entries are
removed in all files that have them, or in none. --where chooses documents.

With - as FILE, the changed text is printed. FILE:LINE is the value in this line.
```

## Examples

```sh
ymlio delete compose.yml services.db
ymlio delete compose.yml 'services.web.ports[0]' services.web.environment --dry-run
ymlio delete 'k8s/*.yml' spec.replicas --where kind=Deployment
kubectl get service web -o yaml | ymlio delete - status metadata.uid
```

## Flags

```text
  -n, --dry-run                 Show the changed lines, write nothing
      --document <NUMBER|NAME>  One of several documents: a number, or a
                                name such as Deployment/web
      --where <PATH=VALUE>      All documents with this value, such as
                                kind=Deployment; can be given again
      --all-documents           Every document that has the path
  -h, --help                    Show this help
```
