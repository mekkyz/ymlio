# ymlio diff

Show what is different in meaning between two files.

```text
ymlio diff OLD NEW [OPTIONS]
```

## Description

```text
Comments, quotes, the order of keys and other layout do not count.

  ~ a changed value    + only in NEW    - only in OLD    > at another place

The exit code is 1 if there is a difference.

Git can use it for YAML files. Put the line '*.yml diff=ymlio' into the file
.gitattributes and run this once: git config diff.ymlio.command 'ymlio diff --'
```

## Examples

```sh
ymlio diff compose.yml compose.new.yml
git show main:compose.yml | ymlio diff - compose.yml
ymlio diff <(helm template old) <(helm template new)
```

## Flags

```text
      --format <text|json>  How to show the differences
  -h, --help                Show this help
```
