# Why YAML reads no as false and 3.10 as 3.1

Without quotes, a YAML value gets its type from how it looks: `3.10` becomes a number and `no` becomes false. Quotes make it a string.

As a number, 3.10 is the same as 3.1. `no` is false for some programs and a string for others, because they follow different versions of
YAML. That is how the country code of Norway turns into false, which people call the Norway problem. ymlio says "text" for a string, as in
the flag `--text`.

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
| `3.10` | 3.1 | 3.1 |
| `01234` | 668 | 1234 |
| `22:22` | 1342, in Ruby 80520 | a text |
| `1e3` | a text | 1000 |
| `1_000` | 1000 | a text |
| `0o17` | a text | 15 |
| `2026-12-22` | a date | a text |
| `y` | true for some programs, a text for others | a text |

PyYAML, Ansible and Ruby read YAML 1.1. The package `yaml` of npm reads YAML 1.2, which is from 2009. Other programs mix the two:

- kubectl and Helm read `no`, `off` and `n` as false everywhere, and `yes`, `on` and `y` as true. For a label with `country: no`, kubectl
  stops with `cannot unmarshal bool into Go struct field`.
- Docker Compose keeps `no` as a text in `environment` and `labels`, but `3.10` becomes 3.1 there.

A line `%YAML 1.2` at the top of the file does not help: PyYAML ignores it, and Docker Compose refuses the file.

## Find and repair it

`ymlio lint` finds such values in a file or in a whole folder:

```console
$ ymlio lint settings.yml
settings.yml:1:10: Programs with YAML 1.1 read no as false, others read it as text. Write "no" in quotes if it is a text, or false if it is a switch. (boolean-word)
settings.yml:2:17: This is read as a number, so 3.10 becomes 3.1. Write "3.10" in quotes if it is a version or a name. (lost-zero)
settings.yml:3:6: Programs with YAML 1.1 read 01234 as the octal number 668, others as 1234. Write "01234" in quotes if it is a text, or without the zero if it is a number. (leading-zero)
settings.yml:4:18: Programs with YAML 1.1 read 22:22 as a number, such as 1342. Write "22:22" in quotes. (base-60)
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

If a value was a text before, `ymlio set` [keeps it a text](changing-values.md#a-text-stays-a-text) without `--text`.

There are more traps than the ones on this page, for example large numbers and a `#` in a colour. [The rules of lint](lint.md) has all of
them, and says what is not reported. If a value such as `become: yes` is what you want, [allow it with a comment](lint.md#exceptions).

[yamllint](https://yamllint.readthedocs.io) finds `no` too, and `01234` if you turn on its rule `octal-values`. It also checks the style of
your files. [What ymlio, yamllint and ryl are for](yamllint-and-ryl.md) has the differences.

## When a text needs quotes

Most texts need none, not even `nginx:1.27`, `https://example.org` or `a-b`. Write quotes if the text

- looks like something else, such as `no`, `3.10`, `01234`, `null`, `~` or a date
- has a colon with a space after it, or a colon at its end
- has a `#` with a space in front of it, because a comment would start there
- starts with one of ``[ ] { } , & * ! | > % @ ` # ' "``, or with `-`, `?` or `:` and a space
- is empty, or has a space at its start or end
- stands between `[ ]` or `{ }` and has a comma or a bracket in it

In single quotes every character stands for itself, and only `'` is written twice, as in `'it''s'`. In double quotes a backslash has a
meaning: `"\n"` is a line break. So a Windows path belongs in single quotes.

## cannot unmarshal number into Go struct field

kubectl, Helm and Kustomize say this, or the same with `bool`, if they want a text and find a number or `true`. The end of the message names
the place: `Kustomization.images.0.newTag of type string`, or `Image.images.newTag` in older versions, is the `newTag` in a
`kustomization.yaml`. It often happens with labels, with the values of a ConfigMap, with `value` below `env`, and with an image tag such as
`1.10`.

Write the value in quotes. In a Helm template, `quote` does it:

```yaml
data:
  DEBUG: {{ .Values.debug | quote }}
```

`true` and `8080` are correct YAML, and only Kubernetes wants a text there, so `ymlio lint` does not report them.
[kubeconform](https://github.com/yannh/kubeconform) finds them before the cluster does.

## Merge keys

`<<: *base` takes over the keys of another map. That is from YAML 1.1, so some programs do not know it:

<!-- file: shop.yml -->
```yaml
base: &base {restart: always}
web:
  <<: *base
  image: nginx
```

```console
$ ymlio why shop.yml web.restart
web.restart: always
  line 1, column 23
  most programs: the text "always"
  js-yaml 5 and npm yaml without an option: no such key, because << is a normal key there
  comes from &base on line 1, through << on line 3
```

| Program | `<<: *base` | two `<<` in one map |
|---|---|---|
| Docker Compose | the keys of `base` | refuses the file |
| PyYAML 6.0.5, and Ansible with it | the keys of `base` | reads only the last one, the keys of the first are lost |
| Ruby, Helm, and PyYAML up to 6.0.4 | the keys of `base` | reads both, the last one counts |
| js-yaml 3 and 4 | the keys of `base` | reads both, the first one counts |
| js-yaml 5, the npm package `yaml`, serde_yaml 0.9 (Rust) | a key with the name `<<` | refuses the file |

With the option `YAML11_SCHEMA` in js-yaml 5 and `merge: true` in `yaml`, these two read `<<` like js-yaml 4. But `YAML11_SCHEMA` also reads
`no` as false, and a key `y` as true.

- For several maps, write one `<<` with a list, such as `<<: [*a, *b]`. If both have the same key, the first one counts in most programs.
  PyYAML 6.0.4, goccy/go-yaml 1.19.2, and yq 4.55.1 without `--yaml-fix-merge-anchor-to-spec` take the last one.
- `ymlio lint` [finds two `<<`](lint.md#duplicate-key), and `ymlio get` reads them like js-yaml 4.
- Write `<<` above the other keys of the map. In Ruby and Helm, it wins over a key above it.

---

Next: [let GitHub find such values in each pull request](github-actions.md)
