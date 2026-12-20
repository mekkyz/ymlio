# ymlio why

Explain how programs read a value, and where it comes from.

```text
ymlio why FILE PATH [OPTIONS]
ymlio why FILE:LINE[:COLUMN] [OPTIONS]
```

## Description

```text
Some programs read no as false, and others as the text "no". This shows what each
kind of program makes of a value, and which anchor, alias or merge key (<<)
brings it to its place. Nothing is changed.
```

## Examples

```sh
ymlio why compose.yml services.web.environment.DEBUG
ymlio why compose.yml:8
```

## Flags

```text
      --document <NUMBER|NAME>  One of several documents: a number, or a
                                name such as Deployment/web
  -h, --help                    Show this help
```
