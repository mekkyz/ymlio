# Traps that ymlio lint finds

`ymlio lint` looks for values that programs read in another way than people. It changes nothing. Each finding has its line and
column, says what happens and how to fix it, and ends with the name of its rule.

- [boolean-word](#boolean-word)
- [lost-zero](#lost-zero)
- [leading-zero](#leading-zero)
- [base-60](#base-60)
- [number-or-text](#number-or-text)
- [rounded-number](#rounded-number)
- [lost-color](#lost-color)
- [duplicate-key](#duplicate-key)
- [unknown-alias](#unknown-alias)
- [template-braces](#template-braces)
- [invisible-character](#invisible-character)
- [syntax](#syntax)
- [Exceptions](#exceptions)
- [Templates](#templates)

## boolean-word

`yes`, `no`, `on` and `off` without quotes. Programs with YAML 1.1 read them as true or false, for example Ansible and PyYAML. The
country code of Norway is the best known case.

<!-- file: boolean-word.yml -->
```yaml
country: no
```

```console
$ ymlio lint boolean-word.yml
boolean-word.yml:1:10: Programs with YAML 1.1 read no as false, others read it as text. Write "no" in quotes if it is a text, or false if it is a switch. (boolean-word)
1 finding in 1 file
```

Write `country: "no"`. The key `on` of a GitHub workflow is fine without quotes and is not reported.

## lost-zero

A version such as `3.10` without quotes is a number, and the number 3.10 is the same as 3.1.

<!-- file: lost-zero.yml -->
```yaml
python-version: 3.10
```

```console
$ ymlio lint lost-zero.yml
lost-zero.yml:1:17: This is read as a number, so 3.10 becomes 3.1. Write "3.10" in quotes if it is a version or a name. (lost-zero)
1 finding in 1 file
```

Write `python-version: "3.10"`. ymlio looks at the key to tell a version from an amount, so `price: 2.50` is not reported.

## leading-zero

A number with a zero in front. The zero is lost, and some programs even take the rest as an octal number.

<!-- file: leading-zero.yml -->
```yaml
zip: 01234
```

```console
$ ymlio lint leading-zero.yml
leading-zero.yml:1:6: Programs with YAML 1.1 read 01234 as the octal number 668, others as 1234. Write "01234" in quotes if it is a text, or without the zero if it is a number. (leading-zero)
1 finding in 1 file
```

Write `zip: "01234"`. File modes such as `mode: 0644` are not reported.

## base-60

Numbers with colons. YAML 1.1 has numbers with base 60, so ports and times can become something else.

<!-- file: base-60.yml -->
```yaml
ports:
  - 22:22
start: 12:30:00
```

```console
$ ymlio lint base-60.yml
base-60.yml:2:5: Programs with YAML 1.1 read 22:22 as the number 1342. Write "22:22" in quotes. (base-60)
base-60.yml:3:8: Programs with YAML 1.1 read 12:30:00 as the number 45000. Write "12:30:00" in quotes. (base-60)
2 findings in 1 file
```

Write `"22:22"` and `"12:30:00"`.

## number-or-text

YAML 1.1 and YAML 1.2 have different forms of numbers, so the same letters are a number for some programs and a text for others.

<!-- file: number-or-text.yml -->
```yaml
rows: 1_000
limit: 1e3
```

```console
$ ymlio lint number-or-text.yml
number-or-text.yml:1:7: Programs with YAML 1.1 read 1_000 as the number 1000, others read it as text. Write "1_000" in quotes if it is a text, or 1000 if it is a number. (number-or-text)
number-or-text.yml:2:8: Programs with YAML 1.2 read 1e3 as the number 1000, others read it as text. Write "1e3" in quotes if it is a text, or 1.0e+3 if it is a number. (number-or-text)
2 findings in 1 file
```

Write a number in a form that both know, such as `1000`, and a text in quotes.

## rounded-number

JavaScript and some other programs can hold only about 15 digits of a whole number. The rest is rounded.

<!-- file: rounded-number.yml -->
```yaml
account: 12345678901234567890
```

```console
$ ymlio lint rounded-number.yml
rounded-number.yml:1:10: JavaScript and other programs that round large numbers read 12345678901234567890 as 12345678901234567000. Write "12345678901234567890" in quotes if it is an id. (rounded-number)
1 finding in 1 file
```

Write `account: "12345678901234567890"` if it is an id. A number that looks the same after rounding is not reported.

## lost-color

A `#` after a space starts a comment, so the color is lost and the value is empty.

<!-- file: lost-color.yml -->
```yaml
background: #ff8800
```

```console
$ ymlio lint lost-color.yml
lost-color.yml:1:13: The # starts a comment, so this value is empty and #ff8800 is lost. Write "#ff8800" in quotes. (lost-color)
1 finding in 1 file
```

Write `background: "#ff8800"`.

## duplicate-key

The same key twice in one map. Many programs take the last value without a word, others refuse the file.

<!-- file: duplicate-key.yml -->
```yaml
port: 80
name: web
port: 8080
```

```console
$ ymlio lint duplicate-key.yml
duplicate-key.yml:3:1: The key port is already in line 1, so one of the two values is lost or the file is refused. Remove one of them or rename it. (duplicate-key)
1 finding in 1 file
```

Remove one of the two lines.

## unknown-alias

A `*` at the start of a value is an alias, a reference to an anchor (`&`) further up in the same document. Without the anchor the
file cannot be read.

<!-- file: unknown-alias.yml -->
```yaml
host: *.example.com
```

```console
$ ymlio lint unknown-alias.yml
unknown-alias.yml:1:7: There is no anchor &.example.com above *.example.com in this document, so the file cannot be read. Put &.example.com in front of the value to repeat, or write '*.example.com' in quotes if it is a text. (unknown-alias)
1 finding in 1 file
```

Write `host: "*.example.com"`.

## template-braces

`{{ name }}` without quotes, the best known mistake in Ansible files. YAML reads it as a map whose key is a map.

<!-- file: template-braces.yml -->
```yaml
image: {{ image }}
```

```console
$ ymlio lint template-braces.yml
template-braces.yml:1:8: {{ image }} without quotes is a map in a map, and many programs refuse the file. Write "{{ image }}" in quotes. (template-braces)
1 finding in 1 file
```

Write `image: "{{ image }}"`. A file with an action of Helm in this place, such as `{{ .Values.image }}`, is a
[template](#templates).

## invisible-character

Characters that nobody sees, often copied from a web page or a chat. In this file there is one between `ad` and `min`.

<!-- file: invisible-character.yml -->
```yaml
user: ad​min
```

```console
$ ymlio lint invisible-character.yml
invisible-character.yml:1:9: The invisible character U+200B (zero width space) is part of this value, so it is not the text that you see. Delete it. (invisible-character)
1 finding in 1 file
```

Delete the character. Places where a language or an emoji needs such a character are not reported. If the same one is several times
in a value, there is one finding with the number.

## syntax

The file is not valid YAML.

<!-- file: syntax.yml -->
```yaml
title: Note: read this
```

```console
$ ymlio lint syntax.yml
syntax.yml:1:12: This is not valid YAML: "Note: read this" has a colon with a space, so it looks like a second key. Put the whole value in quotes: "Note: read this". (syntax)
syntax.yml:1: possible repair: write "Note: read this"
  - 1 | title: Note: read this
  + 1 | title: "Note: read this"

  With this change the file can be read. Nothing was written.
  Another possible repair, line 1, two keys cannot stand on the same line: start the second key on the next line

1 finding in 1 file
```

Write `title: "Note: read this"`.

ymlio tries repairs and shows the best one. It is called possible because nobody but you knows what was meant: in real
questions from the web it was at the right place in about 8 of 10 cases, and exactly what was meant in about 6 of 10. So it is never
written by itself, and a template gets none. In the [interactive view](view.md), `r` takes it over and `u` takes it back.

A text that is no YAML at all, such as a log, gets a sentence that says so and no repair. Above 8 MB no repair is looked for.

## Exceptions

Sometimes a finding is right and the value is too. `become: yes` is normal in Ansible. A comment beside the line or above it allows
a rule there:

<!-- file: playbook.yml -->
```yaml
- hosts: all
  become: yes # ymlio: ignore boolean-word
  vars:
    # ymlio: ignore lost-zero, leading-zero
    codes: [1.10, 007]
    debug: no
```

```console
$ ymlio lint playbook.yml
playbook.yml:6:12: Programs with YAML 1.1 read no as false, others read it as text. Write "no" in quotes if it is a text, or false if it is a switch. (boolean-word)
1 finding in 1 file
```

- `# ymlio: ignore file boolean-word` counts for the whole file. It can stand anywhere in it.
- Several rules are separated by commas or spaces. A name is always needed, and a wrong name is an error.
- A reason goes behind a second `#`: `# ymlio: ignore boolean-word # Ansible wants it`
- There are no comments inside a block of text (`|` or `>`), so an exception there does not count. Use the one for the whole file.
- If the file is not valid YAML, no exception counts until that is fixed.

`--ignore` leaves a rule out for all files:

```console
$ ymlio lint --ignore boolean-word playbook.yml
no findings in 1 file
```

`--exclude` leaves out files and folders by their name, by a pattern or by a path with a `/`:

<!-- run
mkdir -p conf/vendor && printf 'port: 80\n' > conf/app.yml && printf 'a: no\n' > conf/vendor/other.yml
-->
```console
$ ymlio lint --exclude vendor,'*.tmpl.yml' conf
no findings in 1 file
```

## Templates

A template of Helm, Jinja or Ruby on Rails (`<% %>`) is not YAML before the template has run. ymlio names such files and does not
check them:

<!-- file: deployment.yaml -->
```yaml
{{- if .Values.enabled }}
kind: Deployment
{{- end }}
```

```console
$ ymlio lint deployment.yaml
note: deployment.yaml: template, not checked (line 1 is no YAML before the template has run)
no findings in 0 files
```

Check what the template produces: `helm template . | ymlio lint -`. With more than three templates there is one line for all.

In a file that is no template, for example an Ansible playbook, this note means that quotes are missing around a value that starts
with `{{` and goes on behind the `}}`.
