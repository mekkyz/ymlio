# ymlio check

Check that a file and its parts say the same.

```text
ymlio check FILE [DIR] [OPTIONS]
```

## Description

```text
Looks whether the parts in a folder are the ones that 'ymlio split' would write.
Nothing is changed.

YAML parts are compared by meaning, so comments and layout do not count. Other
texts have to be the same. Without DIR it is this folder. Use the same --at,
--by and --name as for the split.

  ~ the value in FILE -> the value in the part
  + only in the part    - only in FILE    > at another place

The exit code is 1 if a part is missing or different, or if a file in DIR has no
entry in FILE. 'ymlio combine DIR --into FILE' brings FILE to the state of DIR,
'ymlio split FILE -o DIR --force' does the opposite.
```

## Examples

```sh
ymlio check all.yml parts
ymlio check compose.yml services --at services
```

## Flags

```text
      --at <PATH>           Take apart the map or the list at this path,
                            such as services
      --by <key|document>   What becomes a file, by itself it is documents if
                            there are several, and keys if there is one
      --name <PATTERN>      The names of the files, such as
                            '{namespace}/{kind}-{name}.yml'
      --allow-outside       Let __IMPORT read files outside the folder of FILE
      --format <text|json>  How to show the answer
  -h, --help                Show this help
```
