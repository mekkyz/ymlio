# ymlio paths

List every value with its path, made for grep and fzf.

```text
ymlio paths FILE [PATH] [OPTIONS]
```

## Description

```text
Each line has the path, a tab and the value. A line break in a value is shown as
\n. With several documents (---), a third column names the document for
--document. With PATH, only the values below it are listed.

In a terminal, the number of the line stands in front. 'ymlio FILE' does the same
in a pipe.
```

## Examples

```sh
ymlio paths compose.yml | grep image
ymlio paths compose.yml services.web
ymlio paths compose.yml | cut -f 1
```

## Flags

```text
      --document <NUMBER|NAME>  One of several documents: a number, or a
                                name such as Deployment/web
  -h, --help                    Show this help
```
