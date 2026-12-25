# confq why

Explain how programs read a value, and where it comes from.

```text
confq why FILE PATH [OPTIONS]
confq why FILE:LINE[:COLUMN] [OPTIONS]
```

Some programs read no as false, and others as the text "no". This shows what each kind of program makes of a value, and which anchor, alias or merge key (`<<`) brings it to its place. For a value that comes through `<<`, it also says that some programs do not find it, such as js-yaml 5. Nothing is changed.

## Examples

<!-- file: compose.yml -->
```yaml
services:
  web:
    image: nginx:1.27   # the page
    ports: ["80:80"]
    environment: {DEBUG: no}
  db:
    image: postgres:17
```

```console
$ confq why compose.yml services.web.environment.DEBUG
services.web.environment.DEBUG: no
  line 5, column 26
  YAML 1.1 (PyYAML, Ansible, Ruby): false
  YAML 1.2 (npm yaml): the text "no"
  Write "no" in quotes if it is a text, or false if it is a switch.
$ confq why compose.yml:4
services.web.ports[0]: "80:80"
  line 4, column 13
  every program: the text "80:80"
```

[Why YAML reads no as false and 3.10 as 3.1](../surprising-values.md) has the other values that programs read in two ways.

## Flags

### `--language`

`--language <NAME>`

What standard input is, such as toml or env.

### `--document`

`--document <NUMBER|NAME>`

One of several documents: a number, or a name such as `Deployment/web`.
