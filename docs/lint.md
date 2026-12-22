# Traps that ymlio lint finds

`ymlio lint` looks for values that programs read differently than people. Each finding says what happens, how to fix it and which rule
found it. A finding can be [allowed](#exceptions), and [templates](#templates) are not checked.

## boolean-word

`yes`, `no`, `on` and `off` without quotes. Programs with YAML 1.1, such as Ansible and PyYAML, read them as true or false. The country
code of Norway is the best known case.

<!-- file: boolean-word.yml -->
```yaml
country: no
```

```console
$ ymlio lint boolean-word.yml
boolean-word.yml:1:10: Programs with YAML 1.1 read no as false, others read it as text. Write "no" in quotes if it is a text, or false if it is a switch. (boolean-word)
1 finding in 1 file
```

The key `on` of a GitHub workflow is fine and not reported.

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

ymlio looks at the key and at the other items of a list to tell a version from an amount, so `price: 2.50` is not reported.

## leading-zero

A number that starts with a zero. The zero is lost, and some programs even read an octal number.

<!-- file: leading-zero.yml -->
```yaml
zip: 01234
```

```console
$ ymlio lint leading-zero.yml
leading-zero.yml:1:6: Programs with YAML 1.1 read 01234 as the octal number 668, others as 1234. Write "01234" in quotes if it is a text, or without the zero if it is a number. (leading-zero)
1 finding in 1 file
```

File modes such as `mode: 0644` are not reported.

## base-60

Numbers with colons, such as ports and times. YAML 1.1 reads them as numbers with base 60.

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

## number-or-text

YAML 1.1 and 1.2 write numbers differently, so some programs read a number and others a text.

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

## rounded-number

JavaScript and some other programs only keep about 15 digits of a whole number and round the rest.

<!-- file: rounded-number.yml -->
```yaml
account: 12345678901234567890
```

```console
$ ymlio lint rounded-number.yml
rounded-number.yml:1:10: JavaScript and other programs that round large numbers read 12345678901234567890 as 12345678901234567000. Write "12345678901234567890" in quotes if it is an id. (rounded-number)
1 finding in 1 file
```

A number that looks the same after rounding is not reported.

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

## duplicate-key

The same key twice in one map. Many programs silently take the last value, others refuse the file.

<!-- file: duplicate-key.yml -->
```yaml
port: 80
name: web
port: 8080
```

```console
$ ymlio lint duplicate-key.yml
duplicate-key.yml:3:1: The key port is already on line 1, so one of the two values is lost or the file is refused. Remove one of them or rename it. (duplicate-key)
1 finding in 1 file
```

## unknown-alias

A `*` at the start of a value is an alias: it points to an anchor (`&`) further up in the same document. Without the anchor, the file
cannot be read.

<!-- file: unknown-alias.yml -->
```yaml
host: *.example.com
```

```console
$ ymlio lint unknown-alias.yml
unknown-alias.yml:1:7: There is no anchor &.example.com above *.example.com in this document, so the file cannot be read. Put &.example.com in front of the value to repeat, or write '*.example.com' in quotes if it is a text. (unknown-alias)
1 finding in 1 file
```

## template-braces

`{{ name }}` without quotes, a common mistake in Ansible files. YAML reads it as a map in a map.

<!-- file: template-braces.yml -->
```yaml
image: {{ image }}
```

```console
$ ymlio lint template-braces.yml
template-braces.yml:1:8: {{ image }} without quotes is a map in a map, and many programs refuse the file. Write "{{ image }}" in quotes. (template-braces)
1 finding in 1 file
```

With an action of Helm in this place, such as `{{ .Values.image }}`, the file is a [template](#templates).

## invisible-character

Characters that you cannot see, often copied from a web page or a chat. Here is one between `ad` and `min`:

<!-- file: invisible-character.yml -->
```yaml
user: ad​min
```

```console
$ ymlio lint invisible-character.yml
invisible-character.yml:1:9: The invisible character U+200B (zero width space) is part of this value, so it is not the text that you see. Delete it. (invisible-character)
1 finding in 1 file
```

Some languages and emoji need such characters. These are not reported.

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
  Another possible repair, line 1, two keys cannot be on the same line: start the second key on the next line

1 finding in 1 file
```

The repair is a guess, so ymlio never writes it on its own. With broken files from real questions on the web, it was at the right place
in about 8 of 10 cases and exactly what was meant in about 6 of 10. In the [interactive view](view.md), `r` puts it in and `u` takes it
back.

There is no repair for templates, for files above 8 MB and for a text that is not YAML at all, such as a log.

## Exceptions

Sometimes the value is fine, such as `become: yes` in Ansible. A comment on the same line or above it turns a rule off there:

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

- `# ymlio: ignore file boolean-word` anywhere in the file turns the rule off for the whole file.
- You can add a reason after a second `#`: `# ymlio: ignore boolean-word # Ansible wants it`
- Inside a block of text (`|` or `>`) there are no comments, so turn the rule off for the whole file.

`--ignore` turns a rule off for all files:

```console
$ ymlio lint --ignore boolean-word playbook.yml
no findings in 1 file
```

`--exclude` skips files and folders by name, by pattern or by path:

<!-- run
mkdir -p conf/vendor && printf 'port: 80\n' > conf/app.yml && printf 'a: no\n' > conf/vendor/other.yml
-->
```console
$ ymlio lint --exclude vendor,'*.tmpl.yml' conf
no findings in 1 file
```

In a path, `**` stands for any number of folders, also none, such as `'k8s/**/test/*.yml'`. What is left out is never opened.

If a file or a folder cannot be read, `lint` names it, checks the others and ends with exit code 2.

## Templates

A template of Helm, Jinja or Ruby on Rails (`<% %>`) only becomes YAML when it runs, so ymlio does not check it:

<!-- file: deployment.yaml -->
```yaml
{{- if .Values.enabled }}
kind: Deployment
{{- end }}
```

```console
$ ymlio lint deployment.yaml
note: deployment.yaml: template, not checked (line 1 only becomes YAML when the template runs)
no findings in 0 files
```

Check what it produces instead: `helm template . | ymlio lint -`.

If you see this note for a normal file, such as an Ansible playbook, a value that starts with `{{` needs quotes.
