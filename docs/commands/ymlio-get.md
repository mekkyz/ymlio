# ymlio get

Print one value.

```text
ymlio get FILE PATH [OPTIONS]
ymlio get FILE:LINE[:COLUMN] [OPTIONS]
```

## Description

```text
A single value is printed without its quotes, a map or a list as it is in the
file. Values that come from aliases and merge keys (<<) are found too.

Keys are separated by dots, and items of a list are counted from [0]: ports[0] or
ports.0, or containers[name=web] for the item with this name. Keys with dots need
double quotes. A path that starts with / is a JSON Pointer.

FILE:LINE is the value on this line, and --path prints the path that leads there.
If several documents (---) have the path, --document chooses one. In a template
(Helm, Jinja), only values without a template action can be printed.
```

## Examples

```sh
ymlio get compose.yml services.web.image
ymlio get compose.yml 'services.web.ports[0]'
ymlio get all.yml '"database.yml".production'
ymlio get --path compose.yml:4
ymlio get k8s.yml metadata.name --document 2
kubectl get service web -o yaml | ymlio get - spec.clusterIP
```

## Flags

```text
      --path                    Print the path and not the value
      --document <NUMBER|NAME>  One of several documents: a number, or a
                                name such as Deployment/web
  -h, --help                    Show this help
```
