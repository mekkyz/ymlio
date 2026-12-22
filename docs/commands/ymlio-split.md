# ymlio split

Take a YAML file apart into one file for each key or document.

```text
ymlio split FILE [OPTIONS]
```

## Description

```text
Every value and every comment ends up in one of the new files. A note names each
comment that has no place there, so keep FILE in this case.

One document gives one file for each key. The key is the name of the file, with
.yml if it does not end like this. A key with / at its end is a folder with the
keys below it as files. Several documents (---) give one file for each of them,
and Kubernetes objects are called kind-name.yml.

  key: {__RAW: text}     writes the text as it is
  key: {__IMPORT: name}  copies this file, which has to be below the folder
                         of FILE

Files with other content are only overwritten with --force. Files are never
deleted, and with -o the old parts without an entry are named. Everything is
checked before the first file is written. With one name after --only, the part
is also printed.

'ymlio combine DIR --into FILE' puts changed parts back, and
'ymlio check FILE DIR' tells whether both still fit.
```

## Examples

```sh
ymlio split all.yml                            one file for each key
ymlio split all.yml -o parts --dry-run         show what would be written
ymlio split all.yml --only app.yml notes.txt   only these two
ymlio split compose.yml --at services -o services
ymlio split k8s.yml -o k8s --name '{namespace}/{kind}-{name}.yml'
kubectl get deployments -o yaml | ymlio split - --at items --name '{name}.yml'
```

## Flags

```text
  -o, --output <DIR>        The folder for the new files, default: this one
      --only <NAME...>      Take only the parts with these names
      --at <PATH>           Take apart the map or the list at this path,
                            such as services
      --by <key|document>   What becomes a file, default: document if there
                            are several, key if there is one
      --name <PATTERN>      The names of the files, such as
                            '{namespace}/{kind}-{name}.yml'
      --allow-outside       Let __IMPORT read files outside the folder of FILE
  -n, --dry-run             Show what would be written, write nothing
  -f, --force               Overwrite files that have other content
      --stdout              Print the parts, write nothing
      --format <text|json>  How --dry-run shows its answer
  -h, --help                Show this help
```
