# ymlio combine

Put files together into one YAML file.

```text
ymlio combine DIR --into FILE [OPTIONS]
ymlio combine FILE... -o OUTPUT [OPTIONS]
```

## Description

```text
The new file has one key for each file, and the key is its name. Comments stay.

Files that do not end with .yml or .yaml are kept as a text below __RAW, and
'ymlio split' gives them back byte for byte. A folder means all files in
it, sorted by name, and its own name is not part of the keys. Patterns such as
'conf/*.yml' work too, also in quotes.

--into puts the parts of 'ymlio split' back into the file they come from, with
the same --at, --by and --name. The order, the keys and every line that is the
same in a part stay as they are. New files in DIR are added at the end. What is
in DIR counts, also if FILE was changed since the split. Every replaced part is
named, and --dry-run shows the lines.

Without -o, --stdout and --into the last of three or more names is the file to
write. An older result is overwritten. If something in it would be lost, such as
an entry without a file, or if it is not from ymlio, this needs --force.
--dry-run shows the changed lines, also with -o.
```

## Examples

```sh
ymlio combine parts --into all.yml               the way back after a split
ymlio combine services --into compose.yml --at services --dry-run
ymlio combine app.yml database.yml notes.txt -o all.yml
ymlio combine app.yml database.yml all.yml       the last name is the output
ymlio combine conf -o all.yml                    everything in the folder conf
ymlio combine conf -o all.yml --short-keys       the keys are app and database
ymlio combine new.yml -o all.yml --extend        add one more file at the end
ymlio combine k8s --documents -o stream.yml      one stream with --- in it
ymlio combine k8s --documents --stdout | kubectl apply -f -
```

## Flags

```text
      --into <FILE>        Put the parts in DIR back into this file
  -o, --output <FILE>      The file to write, - is standard output
      --stdout             Print the result, write nothing
  -e, --extend             Add the files at the end of the output
      --documents          Write a stream with --- between the files,
                           without their names
      --short-keys         Leave .yml out of the keys
  -f, --force              Overwrite the file, whatever is in it
      --delete             With --into: remove the entries whose file is gone
  -n, --dry-run            Show the changed lines, write nothing
      --at <PATH>          Take apart the map or the list at this path,
                           such as services
      --by <key|document>  What becomes a file, default: document if there
                           are several, key if there is one
      --name <PATTERN>     The names of the files, such as
                           '{namespace}/{kind}-{name}.yml'
      --allow-outside      Let __IMPORT read files outside the folder of FILE
  -h, --help               Show this help
```
