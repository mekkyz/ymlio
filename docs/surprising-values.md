# Why YAML reads no as false and 3.10 as 3.1

A YAML value without quotes gets its type from how it looks, and quotes make it a text.

`3.10` looks like a number, so it becomes 3.1. `no` is false for some programs and a text for others, because they follow different versions
of YAML.

<!-- file: settings.yml -->
```yaml
country: no
python-version: 3.10
zip: 01234
ports: ["80:80", 22:22]
```

`ymlio why` shows what programs make of a value:

```console
$ ymlio why settings.yml country
country: no
  line 1, column 10
  YAML 1.1 (PyYAML, Ansible, Ruby): false
  YAML 1.2 (npm yaml): the text "no"
  Write "no" in quotes if it is a text, or false if it is a switch.
$ ymlio why settings.yml python-version
python-version: 3.10
  line 2, column 17
  every program: the number 3.1
  Write "3.10" in quotes if it is a version or a name.
```

## Which program reads what

| Written | YAML 1.1 | YAML 1.2 |
|---|---|---|
| `no`, `off` | false | a text |
| `yes`, `on` | true | a text |
| `3.10` | the number 3.1 | the number 3.1 |
| `01234` | the number 668 | the number 1234 |
| `22:22` | the number 1342 | a text |
| `1e3` | a text | the number 1000 |
| `1_000` | the number 1000 | a text |
| `0o17` | a text | the number 15 |
| `2026-12-22` | a date | a text |
| `y` | true for some programs, a text for others | a text |

PyYAML, Ansible and Ruby read YAML 1.1. The package `yaml` of npm reads YAML 1.2, which is from 2009. Some programs are in between:
[go-yaml](https://github.com/yaml/go-yaml/tree/v3#compatibility), which many programs in Go use, reads `no` as false only where the program
expects a switch. A line `%YAML 1.2` at the top of the file does not help: PyYAML ignores it, and Docker Compose refuses the file.

## Find and repair it

`ymlio lint` finds such values in a file or in a whole folder:

```console
$ ymlio lint settings.yml
settings.yml:1:10: Programs with YAML 1.1 read no as false, others read it as text. Write "no" in quotes if it is a text, or false if it is a switch. (boolean-word)
settings.yml:2:17: This is read as a number, so 3.10 becomes 3.1. Write "3.10" in quotes if it is a version or a name. (lost-zero)
settings.yml:3:6: Programs with YAML 1.1 read 01234 as the octal number 668, others as 1234. Write "01234" in quotes if it is a text, or without the zero if it is a number. (leading-zero)
settings.yml:4:18: Programs with YAML 1.1 read 22:22 as the number 1342. Write "22:22" in quotes. (base-60)
4 findings in 1 file
```

Write a text in quotes, and a switch as `true` or `false`. Then all programs read the same. `--text` writes the quotes for you:

```console
$ ymlio set settings.yml country no python-version 3.10 zip 01234 'ports[1]' 22:22 --text
changed settings.yml (4 lines changed)
$ cat settings.yml
country: "no"
python-version: "3.10"
zip: "01234"
ports: ["80:80", "22:22"]
$ ymlio lint settings.yml
no findings in 1 file
```

If a value was a text before, `ymlio set` [keeps it a text](changing-values.md#a-text-stays-a-text) without `--text`. To find new ones in
each pull request, let [GitHub Actions](github-actions.md) run `lint`.

## What lint does not report

Some values are read differently, but nearly always on purpose, so `lint` leaves them out: dates, `y` and `n`, and numbers such as `0x1F`.
Ask `ymlio why` if you are not sure. The key `on` of a GitHub workflow is not reported either, because GitHub reads it as a text.

If a value such as `become: yes` is what you want, [allow it with a comment](lint.md#exceptions). There are more traps than the ones on this
page, for example large numbers and a `#` in a colour, and [the rules of lint](lint.md) has all of them.

[yamllint](https://yamllint.readthedocs.io) finds `no` and `01234` too, and it also checks the style of your files.
